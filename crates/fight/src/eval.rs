//! A probabilistic interpreter over a decompiled function's control-flow
//! graph. Branches fork the path with the probability their condition holds
//! for a [`Situation`]: sensors (distance, angle, HP) are read from it,
//! random rolls become variables whose ranges each branch narrows (so
//! `if roll <= 20 … elseif roll <= 50` gives exactly 20% / 30%), and unknown
//! queries (special effects, interrupts) use the situation's flags.
use crate::expr::{self, Bin, Expr, Stmt};
use crate::{Situation, Step};
use std::collections::{BTreeMap, HashMap};
use veyveytool_luadec::{Block, Exit, Graph};

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Nil,
    Num(f64),
    Bool(bool),
    Str(String),
    Table(BTreeMap<String, Val>),
    Func(String),
    /// A random roll (index into the path's ranges).
    Rand(usize),
    /// What a query returned that the overview cannot know, and the number
    /// it counts as: an attack timer that has run out, no event request.
    Usually(String, f64),
    Unknown(String),
}

impl Val {
    pub fn num(&self) -> Option<f64> {
        match self {
            Val::Num(n) => Some(*n),
            Val::Bool(b) => Some(*b as u8 as f64),
            Val::Usually(_, n) => Some(*n),
            _ => None,
        }
    }

    /// The query behind a value the overview cannot know.
    fn query(&self) -> Option<&str> {
        match self {
            Val::Usually(text, _) => Some(text),
            Val::Unknown(text) if text.contains('(') => Some(text),
            _ => None,
        }
    }

    fn text(&self) -> String {
        match self {
            Val::Nil => "nil".into(),
            Val::Rand(_) => "roll".into(),
            Val::Usually(text, _) | Val::Unknown(text) => text.clone(),
            other => key(other),
        }
    }

    fn truthy(&self) -> bool {
        !matches!(self, Val::Nil | Val::Bool(false))
    }
}

fn key(v: &Val) -> String {
    match v {
        Val::Num(n) => expr::num(*n),
        Val::Str(s) => s.clone(),
        Val::Bool(b) => b.to_string(),
        Val::Func(f) => f.clone(),
        other => format!("{other:?}"),
    }
}

/// Queries the script takes a yes or no from. The rest return a number.
fn is_question(name: &str) -> bool {
    let asks = |prefix: &str| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase()))
    };
    ["Is", "Has", "Check", "Can", "Did"].into_iter().any(asks)
        || matches!(name, "SpaceCheck" | "GetSpecialEffectActivateInterruptId")
}

/// The answer in an ordinary moment of the fight: timers have run out and
/// there is room to move. Everything else is the exception.
fn usually(name: &str) -> bool {
    name == "IsFinishTimer"
        || name == "SpaceCheck"
        || name == "CheckDoesExistPath"
        || name == "IsRideLargeSpaceFlag"
        || name.starts_with("IsExistMesh")
        || name.starts_with("IsOnNearMesh")
}

/// `Common_Battle_Activate`'s arguments: act weights, act functions, the
/// after-act function and default attack parameters.
#[derive(Clone, Debug, Default)]
pub struct Battle {
    pub weights: BTreeMap<u32, f64>,
    pub notes: BTreeMap<u32, Vec<String>>,
    pub funcs: BTreeMap<u32, String>,
    pub after: Option<String>,
    pub defaults: BTreeMap<u32, Vec<Val>>,
}

#[derive(Clone, Debug)]
pub struct Path {
    block: usize,
    pub weight: f64,
    pub env: HashMap<String, Val>,
    ranges: Vec<(f64, f64, bool)>,
    numbers: BTreeMap<i64, f64>,
    named: BTreeMap<String, f64>,
    /// Seconds left on each timer.
    pub timers: BTreeMap<i64, f64>,
    pub steps: Vec<Step>,
    visits: HashMap<usize, u8>,
    pub battle: Option<Battle>,
    /// Scripts that pick acts inline (`if fate <= Act01Per + Act02Per then
    /// <attacks>`): the act this path took, and whether it was only the
    /// final `else`.
    pub inline_act: Option<(u32, bool)>,
    cooldowns: BTreeMap<String, String>,
    pub done: bool,
}

pub struct Run {
    pub paths: Vec<Path>,
    /// The questions it could not know the answer to, and the one it took.
    pub assumptions: BTreeMap<String, bool>,
    pub incomplete: bool,
}

pub struct Interp<'a> {
    sit: &'a Situation,
    assumptions: BTreeMap<String, bool>,
    /// How many more paths the current branch may fork into.
    room: usize,
    /// Whether a branch had no room, and only its likeliest outcome is in.
    cut: bool,
}

const MAX_PATHS: usize = 6000;

/// A function's graph with its lines parsed: the survey runs it thousands
/// of times.
pub struct Program {
    blocks: Vec<Lines>,
    /// Block ids as places in `blocks`.
    index: HashMap<usize, usize>,
}

struct Lines {
    id: usize,
    stmts: Vec<Stmt>,
    exit: Next,
}

enum Next {
    Return,
    Goto(usize),
    Branch {
        cond: Expr,
        /// See [`Interp::inline_act`].
        inline: Option<u32>,
        yes: usize,
        no: usize,
    },
}

impl Program {
    pub fn new(graph: &Graph) -> Self {
        let lines = |block: &Block| Lines {
            id: block.id,
            stmts: block.stmts.iter().map(|s| expr::stmt(&s.text)).collect(),
            exit: match &block.exit {
                Exit::Return => Next::Return,
                Exit::Goto(to) => Next::Goto(*to),
                Exit::Branch { cond, yes, no } => Next::Branch {
                    cond: expr::expr(cond),
                    inline: Interp::inline_act(cond),
                    yes: *yes,
                    no: *no,
                },
            },
        };
        let index = graph.blocks.iter().enumerate().map(|(i, b)| (b.id, i));
        Self {
            index: index.collect(),
            blocks: graph.blocks.iter().map(lines).collect(),
        }
    }
}

/// Seconds since an attack that was never used, which is long enough for any
/// script.
const NEVER: f64 = 9999.0;

/// How far your body reaches around its middle. Read off recorded fights.
pub const PLAYER_RADIUS: f32 = 0.4;

fn dir_center(name: &str) -> Option<f32> {
    Some(match name {
        "AI_DIR_TYPE_F" => 0.0,
        "AI_DIR_TYPE_R" => 90.0,
        "AI_DIR_TYPE_B" => 180.0,
        "AI_DIR_TYPE_L" => 270.0,
        "AI_DIR_TYPE_FR" => 45.0,
        "AI_DIR_TYPE_BR" => 135.0,
        "AI_DIR_TYPE_BL" => 225.0,
        "AI_DIR_TYPE_FL" => 315.0,
        _ => return None,
    })
}

fn is_player(e: &Expr) -> bool {
    matches!(e, Expr::Name(n) if n.starts_with("TARGET_ENE"))
}

fn is_self(e: &Expr) -> bool {
    matches!(e, Expr::Name(n) if n == "TARGET_SELF")
}

impl<'a> Interp<'a> {
    pub fn new(sit: &'a Situation) -> Self {
        Self {
            sit,
            assumptions: BTreeMap::new(),
            room: 0,
            cut: false,
        }
    }

    pub fn run(&mut self, program: &Program, env: HashMap<String, Val>) -> Run {
        let mut stack = vec![Path {
            block: program.blocks.first().map(|b| b.id).unwrap_or(0),
            weight: 1.0,
            env,
            ranges: Vec::new(),
            numbers: self.sit.numbers.clone(),
            named: self.sit.named.clone(),
            timers: (self.sit.clocks.as_ref()).map_or_else(BTreeMap::new, |c| c.timers.clone()),
            steps: Vec::new(),
            visits: HashMap::new(),
            battle: None,
            inline_act: None,
            cooldowns: BTreeMap::new(),
            done: false,
        }];
        let mut finished = Vec::new();
        let mut incomplete = false;
        while let Some(mut path) = stack.pop() {
            if path.weight < 1e-7 {
                continue;
            }
            if finished.len() + stack.len() > MAX_PATHS {
                incomplete = true;
                finished.push(path);
                continue;
            }
            let Some(&bi) = program.index.get(&path.block) else {
                finished.push(path);
                continue;
            };
            let visits = path.visits.entry(bi).or_insert(0);
            *visits += 1;
            if *visits > 3 {
                incomplete = true;
                finished.push(path);
                continue;
            }
            let block = &program.blocks[bi];
            for s in &block.stmts {
                self.exec(s, &mut path);
                if path.done || path.battle.is_some() {
                    break;
                }
            }
            if path.done || path.battle.is_some() {
                finished.push(path);
                continue;
            }
            match &block.exit {
                Next::Return => finished.push(path),
                Next::Goto(b) => {
                    path.block = *b;
                    stack.push(path);
                }
                Next::Branch {
                    cond,
                    inline,
                    yes,
                    no,
                } => {
                    self.room = MAX_PATHS.saturating_sub(finished.len() + stack.len());
                    for (p, mut forked) in self.branch(cond, path) {
                        if let Some(act) = *inline {
                            match (forked.1, forked.0.inline_act) {
                                (true, None | Some((_, false))) => {
                                    forked.0.inline_act = Some((act, true))
                                }
                                (false, None | Some((_, false))) => {
                                    forked.0.inline_act = Some((act.saturating_add(1), false))
                                }
                                _ => {}
                            }
                        }
                        if p > 0.0 {
                            forked.0.block = if forked.1 { *yes } else { *no };
                            forked.0.weight *= p;
                            stack.push(forked.0);
                        }
                    }
                }
            }
        }
        Run {
            paths: finished,
            assumptions: std::mem::take(&mut self.assumptions),
            incomplete: incomplete | std::mem::take(&mut self.cut),
        }
    }

    /// `fate2 <= Act01Per + Act02Per` -> 2: the act an inline pick chain
    /// selects when this condition holds.
    pub(crate) fn inline_act(cond: &str) -> Option<u32> {
        let c = cond.trim().trim_end_matches(')').trim_end();
        if !c.contains("<=") && !c.contains('<') {
            return None;
        }
        let tail = c.strip_suffix("Per")?;
        let digits: String = tail
            .chars()
            .rev()
            .take_while(|ch| ch.is_ascii_digit())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let before = &tail[..tail.len() - digits.len()];
        if digits.is_empty() || !before.ends_with("Act") {
            return None;
        }
        digits.parse().ok()
    }

    /// Fork `path` on `cond`: `(probability, (path, taken))` for each outcome.
    fn branch(&mut self, cond: &Expr, path: Path) -> Vec<(f64, (Path, bool))> {
        if let Expr::Not(cond) = cond {
            let mut forks = self.branch(cond, path);
            for (_, (_, taken)) in &mut forks {
                *taken = !*taken;
            }
            return forks;
        }
        // The second half only sees what the first one left of a roll.
        if let Expr::Bin(op @ (Bin::And | Bin::Or), a, b) = cond {
            let mut out = Vec::new();
            for (chance, (path, taken)) in self.branch(a, path) {
                if chance <= 0.0 {
                    continue;
                }
                if taken == (*op == Bin::Or) {
                    out.push((chance, (path, taken)));
                    continue;
                }
                let second = self.branch(b, path).into_iter();
                out.extend(second.map(|(then, fork)| (chance * then, fork)));
            }
            return out;
        }
        let mut p = path;
        let Expr::Bin(op @ (Bin::Lt | Bin::Le | Bin::Gt | Bin::Ge | Bin::Eq | Bin::Ne), a, b) =
            cond
        else {
            let taken = self.eval(cond, &mut p).truthy();
            return vec![(1.0, (p, taken))];
        };
        let va = self.eval(a, &mut p);
        let vb = self.eval(b, &mut p);
        let (var, c, op) = match (&va, &vb) {
            (Val::Rand(v), x) => (Some(*v), x.num(), *op),
            (x, Val::Rand(v)) => (Some(*v), x.num(), flip(*op)),
            _ => (None, None, *op),
        };
        let (Some(var), Some(c)) = (var, c) else {
            let taken = self.compare(op, &va, &vb);
            return vec![(1.0, (p, taken))];
        };
        // A comparison with a roll narrows what the roll can be.
        let roll = p.ranges[var];
        let mut parts = split(roll, op, c);
        if parts.len() > self.room + 1 {
            self.cut = true;
            parts.sort_by(|a, b| b.chance.total_cmp(&a.chance));
            parts.truncate(1);
            parts[0].chance = 1.0;
        }
        self.room -= parts.len().saturating_sub(1);
        parts
            .into_iter()
            .map(|part| {
                let mut p = p.clone();
                p.ranges[var] = (part.lo, part.hi, roll.2);
                (part.chance, (p, part.taken))
            })
            .collect()
    }

    fn flag(&mut self, key: String, default: bool) -> bool {
        let value = self.sit.flags.get(&key).copied().unwrap_or(default);
        self.assumptions.insert(key, value);
        value
    }

    /// Whether `a op b` holds. Comparing what a query returned that nobody
    /// knows is a question of its own.
    fn compare(&mut self, op: Bin, a: &Val, b: &Val) -> bool {
        let usual = compare(op, a, b);
        let (a, b, op) = match (a.query(), b.query()) {
            (Some(_), _) => (a, b, op),
            (None, Some(_)) => (b, a, flip(op)),
            (None, None) => return usual,
        };
        self.flag(format!("{} {} {}", a.text(), op.text(), b.text()), usual)
    }

    pub fn eval(&mut self, e: &Expr, path: &mut Path) -> Val {
        match e {
            Expr::Nil => Val::Nil,
            Expr::Bool(b) => Val::Bool(*b),
            Expr::Num(n) => Val::Num(*n),
            Expr::Str(s) => Val::Str(s.clone()),
            Expr::Name(n) => path
                .env
                .get(n)
                .cloned()
                .unwrap_or_else(|| Val::Unknown(n.clone())),
            Expr::Index(t, k) => {
                let kv = self.eval(k, path);
                match self.eval(t, path) {
                    Val::Table(map) => map.get(&key(&kv)).cloned().unwrap_or(Val::Nil),
                    _ => Val::Unknown(e.text()),
                }
            }
            Expr::Table(fields) => {
                let mut map = BTreeMap::new();
                let mut n = 1.0;
                for (k, v) in fields {
                    let v = self.eval(v, path);
                    let k = match k {
                        Some(k) => key(&self.eval(k, path)),
                        None => {
                            let k = expr::num(n);
                            n += 1.0;
                            k
                        }
                    };
                    map.insert(k, v);
                }
                Val::Table(map)
            }
            Expr::Not(x) => Val::Bool(!self.eval(x, path).truthy()),
            Expr::Neg(x) => match self.eval(x, path).num() {
                Some(n) => Val::Num(-n),
                None => Val::Unknown(e.text()),
            },
            Expr::Len(_) => Val::Num(0.0),
            Expr::Bin(op, a, b) => {
                let va = self.eval(a, path);
                match op {
                    Bin::And if !va.truthy() => return va,
                    Bin::Or if va.truthy() => return va,
                    _ => {}
                }
                let vb = self.eval(b, path);
                match op {
                    Bin::And | Bin::Or => vb,
                    Bin::Lt | Bin::Le | Bin::Gt | Bin::Ge | Bin::Eq | Bin::Ne => {
                        // A roll compared outside a branch: take its midpoint.
                        let fix = |v: &Val, path: &Path| match v {
                            Val::Rand(i) => Val::Num((path.ranges[*i].0 + path.ranges[*i].1) / 2.0),
                            v => v.clone(),
                        };
                        let (va, vb) = (fix(&va, path), fix(&vb, path));
                        Val::Bool(self.compare(*op, &va, &vb))
                    }
                    Bin::Concat => Val::Str(format!("{}{}", key(&va), key(&vb))),
                    arith => match (va.num(), vb.num()) {
                        (Some(x), Some(y)) => Val::Num(match arith {
                            Bin::Add => x + y,
                            Bin::Sub => x - y,
                            Bin::Mul => x * y,
                            Bin::Div => x / y,
                            Bin::Mod => x.rem_euclid(y),
                            _ => x.powf(y),
                        }),
                        _ => Val::Unknown(format!("{} {} {}", va.text(), op.text(), vb.text())),
                    },
                }
            }
            Expr::Method(_, name, args) => self.method(e, name, args, path),
            Expr::Call(f, args) => self.call(e, f, args, path),
            Expr::Opaque(t) => Val::Unknown(t.clone()),
        }
    }

    /// Seconds since `attack` began, when that is known.
    fn since(&self, attack: i64) -> Option<f64> {
        self.sit.clocks.as_ref()?.since.get(&attack).copied()
    }

    fn num_arg(&mut self, args: &[Expr], i: usize, path: &mut Path) -> Option<f64> {
        let a = args.get(i)?;
        self.eval(a, path).num()
    }

    fn method(&mut self, whole: &Expr, name: &str, args: &[Expr], path: &mut Path) -> Val {
        let sit = self.sit;
        let call_text = || {
            let t = whole.text();
            t.split_once(':').map(|(_, r)| r.to_owned()).unwrap_or(t)
        };
        match name {
            "GetDist" | "GetDistXZ" if args.first().is_some_and(is_player) => {
                Val::Num(sit.distance as f64)
            }
            "GetDistY" | "GetDistYSigned" => Val::Num(0.0),
            "GetRandam_Int" | "GetRandam_Float" => {
                let mut end = |i, or| {
                    let number = self.num_arg(args, i, path);
                    number.filter(|n| n.is_finite()).unwrap_or(or)
                };
                let (lo, hi) = (end(0, 1.0), end(1, 100.0));
                path.ranges
                    .push((lo.min(hi), hi.max(lo), name == "GetRandam_Int"));
                Val::Rand(path.ranges.len() - 1)
            }
            "GetHpRate" if args.first().is_some_and(is_self) => Val::Num(sit.hp as f64),
            "GetHpRate" if args.first().is_some_and(is_player) => Val::Num(sit.player_hp as f64),
            "IsInsideTarget" | "IsInsideTargetEx" | "IsInsideTargetCustom" => {
                // (target, dir, angle[, dist]) or (self, target, dir, angle, …, dist)
                let start = if name == "IsInsideTarget" { 0 } else { 1 };
                let center = match args.get(start + 1) {
                    Some(Expr::Name(dir)) if args.get(start).is_some_and(is_player) => {
                        dir_center(dir)
                    }
                    _ => None,
                };
                let Some(center) = center else {
                    return Val::Bool(self.flag(call_text(), false));
                };
                let width = self.num_arg(args, start + 2, path).unwrap_or(90.0) as f32;
                let dist = match name {
                    "IsInsideTarget" => self.num_arg(args, start + 3, path),
                    _ => self
                        .num_arg(args, args.len() - 1, path)
                        .filter(|_| args.len() > start + 3),
                };
                let mut diff = (sit.angle - center).rem_euclid(360.0);
                if diff > 180.0 {
                    diff = 360.0 - diff;
                }
                // Unlike every other question, this one is from middle to middle.
                let apart = sit.distance + sit.radius.map_or(0.0, |boss| boss + PLAYER_RADIUS);
                let inside = diff <= width / 2.0 && dist.is_none_or(|d| f64::from(apart) <= d);
                Val::Bool(inside)
            }
            "GetNumber" => {
                let i = self.num_arg(args, 0, path).unwrap_or(0.0) as i64;
                Val::Num(path.numbers.get(&i).copied().unwrap_or(0.0))
            }
            "SetNumber" => {
                let i = self.num_arg(args, 0, path).unwrap_or(0.0) as i64;
                let v = self.num_arg(args, 1, path).unwrap_or(0.0);
                path.numbers.insert(i, v);
                path.steps.push(Step::SetFlag { index: i, value: v });
                Val::Nil
            }
            "GetStringIndexedNumber" => match args.first() {
                Some(Expr::Str(s)) => Val::Num(path.named.get(s).copied().unwrap_or(0.0)),
                _ => Val::Num(0.0),
            },
            "SetStringIndexedNumber" => {
                if let Some(Expr::Str(s)) = args.first() {
                    let v = self.num_arg(args, 1, path).unwrap_or(0.0);
                    path.named.insert(s.clone(), v);
                }
                Val::Nil
            }
            "AddObserveSpecialEffectAttribute" if args.first().is_some_and(is_self) => {
                if let Some(n) = self.num_arg(args, 1, path) {
                    path.steps.push(Step::Observe(n as i64));
                }
                Val::Nil
            }
            "SetTimer" => {
                let timer = self.num_arg(args, 0, path).unwrap_or(0.0) as i64;
                let seconds = self.num_arg(args, 1, path).unwrap_or(0.0);
                path.timers.insert(timer, seconds);
                Val::Nil
            }
            "GetTimer" | "IsFinishTimer" if sit.clocks.is_some() => {
                let timer = self.num_arg(args, 0, path).unwrap_or(0.0) as i64;
                let left = path.timers.get(&timer).copied().unwrap_or(0.0);
                match name {
                    "GetTimer" => Val::Num(left),
                    _ => Val::Bool(left <= 0.0),
                }
            }
            "GetAttackPassedTime" if sit.clocks.is_some() => {
                let attack = self.num_arg(args, 0, path).unwrap_or(0.0) as i64;
                Val::Num(self.since(attack).unwrap_or(NEVER))
            }
            "HasSpecialEffectId"
                if sit.player_effects.is_some() && args.first().is_some_and(is_player) =>
            {
                let effect = self.num_arg(args, 1, path).map(|n| n as i64);
                let on = sit.player_effects.iter().flatten();
                Val::Bool(effect.is_some_and(|effect| on.into_iter().any(|on| *on == effect)))
            }
            "GetExcelParam" => Val::Num(0.0),
            "GetEventRequest" | "GetTimer" | "GetIdTimer" | "GetRemainingAttackCoolTime" => {
                Val::Usually(call_text(), 0.0)
            }
            // A follow-up is a reaction to one signal, and nothing else.
            "IsInterupt" if sit.signal.is_some() => {
                let kind = args.first().map(Expr::text).unwrap_or_default();
                Val::Bool(kind == "INTERUPT_ActivateSpecialEffect")
            }
            "GetSpecialEffectActivateInterruptType" if sit.signal.is_some() => {
                Val::Num(sit.signal.unwrap_or_default() as f64)
            }
            "GetSpecialEffectActivateInterruptId" if sit.signal.is_some() => {
                let effect = self.num_arg(args, 0, path).map(|n| n as i64);
                Val::Bool(effect == sit.signal)
            }
            "HasSpecialEffectId"
                if sit.signal.is_some()
                    && args.first().is_some_and(is_self)
                    && self.num_arg(args, 1, path).map(|n| n as i64) == sit.signal =>
            {
                Val::Bool(true)
            }
            "Replaning" | "Replanning" => {
                path.steps.push(Step::Replan);
                Val::Nil
            }
            "GetAttackPassedTime" => Val::Usually(call_text(), NEVER),
            "GetMapHitRadius" if args.first().is_some_and(is_player) => {
                Val::Num(f64::from(PLAYER_RADIUS))
            }
            "GetMapHitRadius" => Val::Num(f64::from(sit.radius.unwrap_or(0.6))),
            "HasSpecialEffectId" if args.first().is_some_and(is_self) => {
                let effect = self.num_arg(args, 1, path).map(|n| n as i64);
                let has = effect.is_some_and(|effect| sit.effects.contains(&effect));
                Val::Bool(self.flag(call_text(), has))
            }
            "IsInsideTargetRegion" => {
                let region = self.num_arg(args, 1, path).map(|n| n as i64);
                let there = region.is_some_and(crate::places::is_usual);
                Val::Bool(self.flag(call_text(), there))
            }
            name if is_question(name) => Val::Bool(self.flag(call_text(), usually(name))),
            "AddSubGoal" | "AddTopGoal" | "AddFrontGoal" => {
                let goal = match args.first() {
                    Some(Expr::Name(g)) => g.clone(),
                    Some(other) => other.text(),
                    None => String::new(),
                };
                let anim = self.num_arg(args, 2, path);
                let rest: Vec<Val> = args.iter().skip(3).map(|a| self.eval(a, path)).collect();
                path.steps.push(Step::from_goal(&goal, anim, &rest));
                Val::Nil
            }
            _ => Val::Unknown(call_text()),
        }
    }

    fn call(&mut self, whole: &Expr, f: &Expr, args: &[Expr], path: &mut Path) -> Val {
        let name = match f {
            Expr::Name(n) => n.clone(),
            other => other.text(),
        };
        let arg = |i: usize, path: &mut Path, me: &mut Self| -> Val {
            args.get(i).map(|a| me.eval(a, path)).unwrap_or(Val::Nil)
        };
        match name.as_str() {
            "REGIST_FUNC" => match args.get(2) {
                Some(Expr::Name(n)) => Val::Func(n.clone()),
                Some(Expr::Index(_, k)) => match &**k {
                    Expr::Str(s) => Val::Func(s.clone()),
                    _ => Val::Func(args[2].text()),
                },
                Some(other) => Val::Func(other.text()),
                None => Val::Nil,
            },
            "SetCoolTime" => {
                let anim = self.num_arg(args, 2, path).unwrap_or(0.0);
                let secs = self.num_arg(args, 3, path).unwrap_or(0.0);
                let weight = arg(4, path, self);
                if let Some(Expr::Index(_, k)) = args.get(4) {
                    let k = key(&self.eval(k, path));
                    path.cooldowns.insert(
                        k,
                        format!("not within {}s after {}", expr::num(secs), expr::num(anim)),
                    );
                }
                // `SetCoolTime(ai, goal, attack, seconds, weight, weight until then)`
                let ready = self.since(anim as i64).is_none_or(|since| since > secs);
                if ready || weight.num().is_some_and(|weight| weight <= 0.0) {
                    weight
                } else {
                    arg(5, path, self)
                }
            }
            n if n.ends_with("Battle_Activate") && args.len() >= 4 => {
                let w = arg(2, path, self);
                let f = arg(3, path, self);
                let after = arg(4, path, self);
                let d = arg(5, path, self);
                let mut battle = Battle::default();
                if let Val::Table(m) = w {
                    for (k, v) in m {
                        if let (Ok(n), Some(x)) = (k.parse::<f64>(), v.num()) {
                            battle.weights.insert(n as u32, x);
                        }
                    }
                }
                if let Val::Table(m) = f {
                    for (k, v) in m {
                        if let (Ok(n), Val::Func(name)) = (k.parse::<f64>(), v) {
                            battle.funcs.insert(n as u32, name);
                        }
                    }
                }
                if let Val::Func(a) = after {
                    battle.after = Some(a);
                }
                if let Val::Table(m) = d {
                    for (k, v) in m {
                        if let (Ok(n), Val::Table(fields)) = (k.parse::<f64>(), v) {
                            battle
                                .defaults
                                .insert(n as u32, fields.into_values().collect());
                        }
                    }
                }
                for (k, note) in &path.cooldowns {
                    if let Ok(n) = k.parse::<f64>() {
                        battle.notes.entry(n as u32).or_default().push(note.clone());
                    }
                }
                path.battle = Some(battle);
                Val::Nil
            }
            // A direct call to an act function: this path picks that act.
            n if crate::act_number(n).is_some() && !n.contains(':') && !n.contains('.') => {
                let act = crate::act_number(n).unwrap_or(0);
                let mut battle = Battle::default();
                battle.weights.insert(act, 1.0);
                battle.funcs.insert(act, n.to_owned());
                path.battle = Some(battle);
                Val::Nil
            }
            "Approach_Act"
            | "BusyApproach_Act"
            | "Approach_and_Attack_Act"
            | "Approach_Act_Flex" => {
                let stop = self.num_arg(args, 2, path);
                let run = match name.as_str() {
                    "Approach_Act_Flex" => self.num_arg(args, 4, path),
                    _ => self.num_arg(args, 3, path),
                };
                let guard = match name.as_str() {
                    "Approach_Act_Flex" => self.num_arg(args, 6, path),
                    _ => self.num_arg(args, 4, path),
                };
                path.steps.push(Step::Approach {
                    stop,
                    run_from: run,
                    guard,
                });
                if name == "Approach_and_Attack_Act"
                    && let Some(anim) = self.num_arg(args, 5, path)
                {
                    path.steps.push(Step::Attack {
                        anim: anim as u32,
                        goal: "Attack".into(),
                    });
                }
                Val::Nil
            }
            "InsideRange" | "InsideDir" => {
                // (ai, goal, center angle (clockwise), width[, min dist, max dist])
                let center = self.num_arg(args, 2, path).unwrap_or(0.0) as f32;
                let width = self.num_arg(args, 3, path).unwrap_or(90.0) as f32;
                let min = self.num_arg(args, 4, path).unwrap_or(-1.0);
                let max = self.num_arg(args, 5, path).unwrap_or(-1.0);
                let mut diff = (self.sit.angle - center).rem_euclid(360.0);
                if diff > 180.0 {
                    diff = 360.0 - diff;
                }
                let d = self.sit.distance as f64;
                Val::Bool(diff <= width / 2.0 && (min < 0.0 || d >= min) && (max < 0.0 || d <= max))
            }
            "Common_Clear_Param" | "Init_Pseudo_Global" => Val::Nil,
            "SpaceCheck" => {
                // (ai, goal, angle, distance)
                let rest: Vec<String> = args.iter().skip(2).map(Expr::text).collect();
                let key = format!("SpaceCheck({})", rest.join(", "));
                Val::Bool(self.flag(key, usually("SpaceCheck")))
            }
            _ => {
                if name.contains("_Act") || name.ends_with("Act") {
                    path.steps.push(Step::Call(name.clone()));
                }
                Val::Unknown(whole.text())
            }
        }
    }

    fn exec(&mut self, s: &Stmt, path: &mut Path) {
        match s {
            Stmt::Assign(targets, values) => {
                let vals: Vec<Val> = values.iter().map(|v| self.eval(v, path)).collect();
                for (i, t) in targets.iter().enumerate() {
                    let v = vals.get(i).cloned().unwrap_or(Val::Nil);
                    match t {
                        Expr::Name(n) => {
                            path.env.insert(n.clone(), v);
                        }
                        Expr::Index(tab, k) => {
                            let kv = key(&self.eval(k, path));
                            if let Expr::Name(tn) = &**tab {
                                let entry = path
                                    .env
                                    .entry(tn.clone())
                                    .or_insert_with(|| Val::Table(BTreeMap::new()));
                                if !matches!(entry, Val::Table(_)) {
                                    *entry = Val::Table(BTreeMap::new());
                                }
                                if let Val::Table(m) = entry {
                                    m.insert(kv, v);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Stmt::Call(e) => {
                self.eval(e, path);
            }
            Stmt::Return(_) => path.done = true,
            Stmt::Other(_) => {}
        }
    }
}

fn flip(op: Bin) -> Bin {
    match op {
        Bin::Lt => Bin::Gt,
        Bin::Le => Bin::Ge,
        Bin::Gt => Bin::Lt,
        Bin::Ge => Bin::Le,
        o => o,
    }
}

/// Part of a roll's range, after a comparison.
struct Part {
    lo: f64,
    hi: f64,
    /// Whether the comparison holds there.
    taken: bool,
    chance: f64,
}

/// Split the range of a roll (from, to, whole numbers only) on `roll op c`.
/// Two parts can have the same outcome, on both sides of a single number.
fn split((lo, hi, int): (f64, f64, bool), op: Bin, c: f64) -> Vec<Part> {
    let step = if int { 1.0 } else { 0.0 };
    let total = hi - lo + step;
    if total <= 0.0 {
        // Only one number to roll.
        return vec![Part {
            lo,
            hi,
            taken: holds(op, lo, c),
            chance: 1.0,
        }];
    }
    let floor = if int { c.floor() } else { c };
    let ceil = if int { c.ceil() } else { c };
    let equal = op == Bin::Eq;
    let parts = match op {
        // Nothing compares to what isn't a number.
        _ if c.is_nan() => vec![(lo, hi, op == Bin::Ne)],
        Bin::Le => vec![(lo, floor, true), (floor + step, hi, false)],
        Bin::Lt => vec![(lo, ceil - step, true), (ceil, hi, false)],
        Bin::Ge => vec![(ceil, hi, true), (lo, ceil - step, false)],
        Bin::Gt => vec![(floor + step, hi, true), (lo, floor, false)],
        // One number of a roll with fractions never comes up.
        _ if int && c.fract() == 0.0 && (lo..=hi).contains(&c) => {
            vec![(c, c, equal), (lo, c - 1.0, !equal), (c + 1.0, hi, !equal)]
        }
        _ => vec![(lo, hi, !equal)],
    };
    parts
        .into_iter()
        .map(|(a, b, taken)| (a.max(lo), b.min(hi), taken))
        .filter(|(a, b, _)| a <= b)
        .map(|(lo, hi, taken)| Part {
            lo,
            hi,
            taken,
            chance: (hi - lo + step) / total,
        })
        .collect()
}

/// How likely `roll op c` is.
pub(crate) fn chance(roll: (f64, f64, bool), op: Bin, c: f64) -> f64 {
    let taken = split(roll, op, c).into_iter().filter(|part| part.taken);
    taken.map(|part| part.chance).sum()
}

/// Whether `x op y` is true.
fn holds(op: Bin, x: f64, y: f64) -> bool {
    match op {
        Bin::Lt => x < y,
        Bin::Le => x <= y,
        Bin::Gt => x > y,
        Bin::Ge => x >= y,
        Bin::Eq => x == y,
        _ => x != y,
    }
}

fn compare(op: Bin, a: &Val, b: &Val) -> bool {
    match (a.num(), b.num()) {
        (Some(x), Some(y)) => holds(op, x, y),
        _ => match op {
            Bin::Eq => {
                a == b || (matches!(a, Val::Unknown(_)) && matches!(b, Val::Nil | Val::Bool(false)))
            }
            Bin::Ne => {
                a != b
                    && !(matches!(a, Val::Unknown(_)) && matches!(b, Val::Nil | Val::Bool(false)))
            }
            _ => false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Clocks;
    use crate::human;
    use veyveytool_luadec::Stmt as Line;

    const ROLL: &str = "roll = ai:GetRandam_Int(1, 100)";

    /// How likely all of `conditions` hold for one [`ROLL`], one after the
    /// other.
    fn all_hold(conditions: &[&str]) -> f64 {
        let block = |id, text: &str, exit| Block {
            id,
            start: id,
            end: id + 1,
            stmts: vec![Line {
                text: text.into(),
                attacks: Vec::new(),
            }],
            exit,
        };
        let (last, fails) = (conditions.len(), conditions.len() + 1);
        let mut blocks: Vec<_> = conditions
            .iter()
            .enumerate()
            .map(|(i, cond)| {
                let exit = Exit::Branch {
                    cond: (*cond).into(),
                    yes: i + 1,
                    no: fails,
                };
                block(i, if i == 0 { ROLL } else { "" }, exit)
            })
            .collect();
        blocks.push(block(last, "ai:SetNumber(0, 1)", Exit::Return));
        blocks.push(block(fails, "", Exit::Return));
        let sit = Situation::default();
        let mut interp = Interp::new(&sit);
        let run = interp.run(&Program::new(&Graph { blocks }), HashMap::new());
        let weight =
            |paths: &mut dyn Iterator<Item = &Path>| -> f64 { paths.map(|path| path.weight).sum() };
        let all = weight(&mut run.paths.iter());
        assert!((all - 1.0).abs() < 1e-9, "{conditions:?}: {all}");
        weight(&mut run.paths.iter().filter(|path| !path.steps.is_empty()))
    }

    #[test]
    fn a_long_condition_does_not_fork_without_end() {
        // Each of these rolls anew, so each could double the paths.
        let rolls = vec!["(ai:GetRandam_Int(1, 100) <= 50 or ai:GetRandam_Int(1, 100) <= 50)"; 24];
        let graph = Graph {
            blocks: vec![
                Block {
                    id: 0,
                    start: 0,
                    end: 1,
                    stmts: Vec::new(),
                    exit: Exit::Branch {
                        cond: rolls.join(" and "),
                        yes: 1,
                        no: 1,
                    },
                },
                Block {
                    id: 1,
                    start: 1,
                    end: 2,
                    stmts: Vec::new(),
                    exit: Exit::Return,
                },
            ],
        };
        let sit = Situation::default();
        let run = Interp::new(&sit).run(&Program::new(&graph), HashMap::new());
        assert!(run.incomplete);
        assert!(run.paths.len() <= MAX_PATHS + 1, "{}", run.paths.len());
        let all: f64 = run.paths.iter().map(|path| path.weight).sum();
        assert!((all - 1.0).abs() < 1e-3, "{all}");
    }

    /// Runs `line` for `sit` and says what it leaves in `x`.
    fn left_in_x(line: &str, sit: &Situation) -> Val {
        let graph = Graph {
            blocks: vec![Block {
                id: 0,
                start: 0,
                end: 1,
                stmts: line
                    .split("; ")
                    .map(|text| Line {
                        text: text.into(),
                        attacks: Vec::new(),
                    })
                    .collect(),
                exit: Exit::Return,
            }],
        };
        let mut run = Interp::new(sit).run(&Program::new(&graph), HashMap::new());
        run.paths[0].env.remove("x").unwrap()
    }

    /// The boss reaches 2.5 m around its middle and you 0.4 m.
    #[test]
    fn a_direction_is_asked_from_middle_to_middle_and_the_rest_from_edge_to_edge() {
        let sit = Situation {
            distance: 2.0,
            radius: Some(2.5),
            ..Situation::default()
        };
        let at = |line: &str| left_in_x(line, &sit);
        assert_eq!(at("x = ai:GetDist(TARGET_ENE_0)"), Val::Num(2.0));
        assert_eq!(at("x = ai:GetMapHitRadius(TARGET_SELF)"), Val::Num(2.5));
        let front = |far: &str| {
            let ask = "TARGET_SELF, TARGET_ENE_0, AI_DIR_TYPE_F, 90, 90";
            at(&format!("x = ai:IsInsideTargetCustom({ask}, {far})"))
        };
        assert_eq!(front("4.8"), Val::Bool(false));
        assert_eq!(front("5"), Val::Bool(true));
    }

    #[test]
    fn a_cooldown_and_a_timer_go_by_the_clocks() {
        let clocks = Clocks {
            since: [(3005, 4.0)].into(),
            timers: [(1, 6.5)].into(),
        };
        let sit = Situation {
            clocks: Some(clocks),
            ..Situation::default()
        };
        let at = |line: &str| left_in_x(line, &sit);
        let weight = |attack, seconds, usual| {
            at(&format!(
                "x = SetCoolTime(ai, goal, {attack}, {seconds}, {usual}, 1)"
            ))
        };
        assert_eq!(weight(3005, 10, 50), Val::Num(1.0), "used 4 s ago");
        assert_eq!(weight(3005, 3, 50), Val::Num(50.0), "ready again");
        assert_eq!(weight(3006, 10, 50), Val::Num(50.0), "never used");
        assert_eq!(weight(3005, 10, 0), Val::Num(0.0), "never picked");
        assert_eq!(at("x = ai:GetTimer(1)"), Val::Num(6.5));
        assert_eq!(at("x = ai:IsFinishTimer(1)"), Val::Bool(false));
        assert_eq!(at("x = ai:IsFinishTimer(2)"), Val::Bool(true));
        let set = "ai:SetTimer(2, 9); x = ai:GetTimer(2)";
        assert_eq!(at(set), Val::Num(9.0));
    }

    #[test]
    fn a_roll_of_one_number_is_as_likely_as_any_other() {
        for (cond, chance, text) in [
            ("roll == 5", 0.01, "1% chance"),
            ("roll ~= 5", 0.99, "99% chance"),
            ("not (roll == 5)", 0.99, "not (1% chance)"),
            ("roll == 500", 0., "0% chance"),
            ("roll <= 20", 0.2, "20% chance"),
            ("roll < 20.5", 0.2, "20% chance"),
            ("20 >= roll", 0.2, "20% chance"),
            ("roll > 100", 0., "0% chance"),
        ] {
            let taken = all_hold(&[cond]);
            assert!((taken - chance).abs() < 1e-9, "{cond}: {taken}");
            let asked = cond.replace("roll", "ai:GetRandam_Int(1, 100)");
            assert_eq!(human::condition(&expr::expr(&asked)), text);
        }
    }

    #[test]
    fn every_comparison_narrows_what_a_roll_still_can_be() {
        for (conditions, chance) in [
            (&["roll ~= 5", "roll <= 5"][..], 0.04),
            (&["roll ~= 5", "roll == 5"], 0.),
            (&["roll == 5", "roll ~= 6"], 0.01),
            (&["roll == 5", "roll == 5"], 0.01),
            (&["not (roll > 10)", "roll ~= 1", "roll ~= 10"], 0.08),
            (&["roll == 1 or roll == 2"], 0.02),
            (&["roll > 10 and roll <= 20"], 0.1),
            (&["roll <= 10 and roll > 20"], 0.),
            (&["roll <= 10 or roll > 90 or roll == 50"], 0.21),
            (&["not (roll <= 10 or roll > 20)", "roll <= 15"], 0.05),
        ] {
            let taken = all_hold(conditions);
            assert!((taken - chance).abs() < 1e-9, "{conditions:?}: {taken}");
        }
    }

    #[test]
    fn a_roll_written_backwards_is_no_problem() {
        let cond = expr::expr("ai:GetRandam_Int(100, 1) <= 20");
        let text = human::condition(&cond);
        assert_eq!(text, "20% chance");
        // Only one number to roll, which a comparison holds for or doesn't.
        use Bin::*;
        for op in [Lt, Le, Gt, Ge, Eq, Ne] {
            for c in [2.0, 3.0, 4.0] {
                for int in [false, true] {
                    let certain = f64::from(holds(op, 3.0, c));
                    assert_eq!(chance((3.0, 3.0, int), op, c), certain, "{op:?} {c}");
                }
            }
        }
        assert_eq!(chance((1.0, 4.0, true), Bin::Lt, f64::NAN), 0.0);
    }
}
