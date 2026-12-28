//! Names for the variables a compiled script has none for anymore. They come
//! from the script itself: from the call that fills a variable, such as
//! `distance` from `ai:GetDist(…)`, or from the argument it is given as.
use super::{Arm, Binary, Block, Call, Expr, Field, Function, Name, Stat, StatKind};
use rustc_hash::{FxHashMap, FxHashSet};
use std::borrow::Cow;
use std::sync::Arc;

/// What the arguments of a goal are, its life first.
fn goal_arguments(goal: &str) -> &'static [&'static str] {
    const ATTACK: &[&str] = &[
        "life",
        "animation",
        "target",
        "successDist",
        "turnTime",
        "frontAngle",
        "upperAngle",
        "lowerAngle",
    ];
    let Some(name) = goal.strip_prefix("GOAL_COMMON_") else {
        return &ATTACK[..1];
    };
    match name {
        "SpinStep" => &[
            "life",
            "animation",
            "target",
            "turnTime",
            "side",
            "checkDist",
        ],
        "StepSafety" => &[
            "life",
            "frontWeight",
            "backWeight",
            "leftWeight",
            "rightWeight",
            "target",
            "checkDist",
            "turnTime",
            "successIfUnsafe",
        ],
        "SidewayMove" => &[
            "life",
            "target",
            "isRight",
            "angle",
            "isWalk",
            "isLifeSuccess",
            "guardAnimation",
        ],
        "ApproachTarget" => &[
            "life",
            "target",
            "stopDist",
            "turnTarget",
            "isWalk",
            "guardAnimation",
        ],
        "LeaveTarget" | "LeaveTargetToPathEnd" => &[
            "life",
            "target",
            "leaveDist",
            "turnTarget",
            "isWalk",
            "guardAnimation",
        ],
        "Turn" => &["life", "target", "angle", "guardAnimation"],
        "Attack" | "AttackTunableSpin" => ATTACK,
        name if name.starts_with("Combo") => ATTACK,
        _ => &ATTACK[..1],
    }
}

/// What argument `index` of `call` is.
fn argument(call: &Call, index: usize) -> Option<&'static str> {
    let names: &[&str] = match (&call.method, &call.callee) {
        (Some(method), _) => {
            let adds = ["AddSubGoal", "AddTopGoal", "AddSubGoal_Front"];
            let (true, Some(Expr::Global(goal))) = (adds.contains(&&**method), call.args.first())
            else {
                return None;
            };
            return goal_arguments(goal).get(index.checked_sub(1)?).copied();
        }
        (None, Expr::Global(function)) => match &**function {
            "Common_Battle_Activate" => &[
                "ai",
                "goal",
                "probabilities",
                "acts",
                "afterAct",
                "paramTbls",
            ],
            "REGIST_FUNC" | "SetCoolTime" => &["ai", "goal"],
            "Common_Clear_Param" => &["probabilities", "acts", "paramTbls"],
            "Approach_Act_Flex" | "NPC_Approach_Act_Flex" => &[
                "ai",
                "goal",
                "stopDist",
                "walkDist",
                "runDist",
                "runOdds",
                "guardOdds",
                "walkLife",
                "runLife",
            ],
            "Approach_Act" | "NPC_Approach_Act" | "BusyApproach_Act" => {
                &["ai", "goal", "stopDist", "runDist", "guardOdds", "life"]
            }
            "Approach_or_Leave_Act" => &[
                "ai",
                "goal",
                "leaveDist",
                "stopDist",
                "runDist",
                "guardOdds",
            ],
            "Approach_and_Attack_Act" => &[
                "ai",
                "goal",
                "stopDist",
                "runDist",
                "guardOdds",
                "animation",
                "successDist",
                "turnTime",
                "frontAngle",
            ],
            "KeepDist_and_Attack_Act" => &[
                "ai",
                "goal",
                "leaveDist",
                "stopDist",
                "runDist",
                "guardOdds",
                "animation",
                "successDist",
            ],
            "Shoot_Act" => &["ai", "goal", "firstShot", "nextShot", "shots"],
            "RebByOpGuard_Step" => &[
                "ai",
                "goal",
                "odds",
                "backWeight",
                "leftWeight",
                "rightWeight",
                "checkDist",
            ],
            "SpaceCheck" => &["ai", "goal", "angle", "checkDist"],
            _ => return None,
        },
        _ => return None,
    };
    names.get(index).copied()
}

/// What `method` is called on: the enemy's AI or the goal it is at.
fn receiver(method: &str) -> Option<&'static str> {
    const AI: [&str; 9] = [
        "GetDist",
        "GetExistMesh",
        "GetHpRate",
        "GetMapHitRadius",
        "GetNpcThinkParamID",
        "GetRandam",
        "HasSpecialEffect",
        "IsFinishTimer",
        "IsInsideTarget",
    ];
    if method.starts_with("AddSubGoal") {
        return Some("goal");
    }
    let of_ai = AI.iter().any(|name| method.starts_with(name));
    of_ai.then_some("ai")
}

/// How much a name says. The most telling one is taken, else the first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Tells {
    /// Only that it is drawn.
    Random,
    /// What it is counted from.
    Near,
    /// What it is given as.
    Use,
    Value,
}

type Suggestion = (Tells, Cow<'static, str>);

/// The name for what `call` gives.
fn result(call: &Call) -> Option<Suggestion> {
    let method = call.method.as_deref()?;
    let first = call.args.first();
    let number = || match call.args.last()? {
        Expr::Number(id) if *id >= 0. && id.fract() == 0. => Some(*id as u64),
        _ => None,
    };
    let name = match method {
        "GetRandam_Int" | "GetRandam_Float" => return Some((Tells::Random, "random".into())),
        "GetDist" => return Some((Tells::Value, "distance".into())),
        "GetExcelParam" => match first? {
            // `AI_EXCEL_THINK_PARAM_TYPE__thinkAttr_doAdmirer`.
            Expr::Global(param) => lower(param.rsplit_once('_')?.1),
            _ => return None,
        },
        "GetStringIndexedNumber" => match first? {
            Expr::String(name) => name.to_string(),
            _ => return None,
        },
        "GetNumber" => format!("number{}", number()?),
        "GetTimer" => format!("timer{}", number()?),
        "HasSpecialEffectId" => format!("hasEffect{}", number()?),
        _ if method.starts_with("Is") || method.starts_with("Has") => lower(method),
        _ => lower(method.strip_prefix("Get")?),
    };
    Some((Tells::Value, name.into()))
}

/// `HpRate` as `hpRate`.
fn lower(name: &str) -> String {
    let mut chars = name.chars();
    let first = chars.next().map(|first| first.to_ascii_lowercase());
    first.into_iter().chain(chars).collect()
}

/// The name for a variable that holds `value`.
fn value(value: &Expr) -> Option<Suggestion> {
    match value {
        Expr::Call(call) => result(call),
        Expr::Global(name) if name.starts_with("TARGET_") => Some((Tells::Near, "target".into())),
        Expr::Global(name) if name.starts_with("AI_DIR_TYPE_") => {
            Some((Tells::Near, "direction".into()))
        }
        Expr::Paren(inner) => self::value(inner),
        // `ai:GetDist(…) - 3` is still a distance.
        Expr::Binary(_, sides) => match (&sides.0, &sides.1) {
            (one, Expr::Number(_)) | (Expr::Number(_), one) => {
                let (tells, name) = self::value(one)?;
                Some((tells.min(Tells::Near), name))
            }
            _ => None,
        },
        _ => None,
    }
}

/// The names found for the variables of a function.
struct Found {
    names: Vec<Option<Suggestion>>,
    referenced: Vec<bool>,
    /// Locals set from a captured value, possibly with a constant offset.
    captures: Vec<(usize, usize)>,
    globals: FxHashSet<Name>,
    /// The functions made in it.
    inner: Vec<usize>,
}

impl Found {
    fn tell(&mut self, local: usize, found: Option<Suggestion>) {
        let Some((tells, name)) = found else {
            return;
        };
        let known = &mut self.names[local];
        if known.as_ref().is_none_or(|(known, _)| tells > *known) && super::names::is_name(&name) {
            *known = Some((tells, name));
        }
    }

    fn given(&mut self, local: usize, expr: &Expr) {
        self.tell(local, value(expr));
        let source = match expr {
            Expr::Binary(Binary::Add | Binary::Subtract, sides)
                if matches!(sides.1, Expr::Number(_)) =>
            {
                &sides.0
            }
            _ => expr,
        };
        if let Expr::Upvalue(index) = source {
            self.captures.push((local, *index));
        }
    }

    fn block(&mut self, block: &Block) {
        block.iter().for_each(|stat| self.stat(stat));
    }

    fn all(&mut self, values: &[Expr]) {
        values.iter().for_each(|value| self.expr(value));
    }

    fn stat(&mut self, stat: &Stat) {
        match &stat.kind {
            StatKind::Local { locals, values } => {
                for (local, given) in locals.iter().zip(values) {
                    self.given(*local, given);
                }
                self.all(values);
            }
            StatKind::Assign { targets, values } => {
                for (target, given) in targets.iter().zip(values) {
                    if let Expr::Local(local) = target {
                        self.given(*local, given);
                    } else if let Expr::Index(index) = target
                        && let Expr::Local(table) = index.0
                        && matches!(&self.names[table], Some((Tells::Use, name)) if name == "probabilities")
                        && let Expr::Binary(Binary::Multiply, factors) = given
                        && let (Expr::Number(_), Expr::Local(scale)) = &**factors
                    {
                        self.tell(*scale, Some((Tells::Near, "weightScale".into())));
                    }
                }
                self.all(targets);
                self.all(values);
            }
            StatKind::Call(call) => self.expr(call),
            StatKind::Function { target, function } => {
                self.expr(target);
                self.inner.push(*function);
            }
            StatKind::LocalFunction { function, .. } => self.inner.push(*function),
            StatKind::If { arms, otherwise } => {
                for Arm {
                    condition, body, ..
                } in arms
                {
                    self.expr(condition);
                    self.block(body);
                }
                otherwise.iter().for_each(|block| self.block(block));
            }
            StatKind::While { condition, body } => {
                self.expr(condition);
                self.block(body);
            }
            StatKind::Repeat { body, until } => {
                self.block(body);
                self.expr(until);
            }
            StatKind::NumericFor {
                start,
                limit,
                step,
                body,
                ..
            } => {
                [Some(start), Some(limit), step.as_ref()]
                    .into_iter()
                    .flatten()
                    .for_each(|value| self.expr(value));
                self.block(body);
            }
            StatKind::GenericFor { values, body, .. } => {
                self.all(values);
                self.block(body);
            }
            StatKind::Do(body) => self.block(body),
            StatKind::Return(values) => self.all(values),
            StatKind::Break | StatKind::Unread(_) => {}
        }
    }

    fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Global(name) => {
                self.globals.insert(name.clone());
            }
            Expr::Function(function) => self.inner.push(*function),
            Expr::Binary(
                Binary::Less | Binary::LessEqual | Binary::Greater | Binary::GreaterEqual,
                both,
            ) => {
                if let (Expr::Local(a), Expr::Local(b)) = &**both {
                    for (draw, limit) in [(*a, *b), (*b, *a)] {
                        if matches!(self.names[draw], Some((Tells::Random, _))) {
                            self.tell(limit, Some((Tells::Near, "threshold".into())));
                        }
                    }
                }
                self.expr(&both.0);
                self.expr(&both.1);
            }
            Expr::Index(both) | Expr::Binary(_, both) => {
                self.expr(&both.0);
                self.expr(&both.1);
            }
            Expr::Call(call) => {
                if let (Expr::Local(local), Some(method)) = (&call.callee, &call.method) {
                    let name = receiver(method).map(|name| (Tells::Value, name.into()));
                    self.tell(*local, name);
                }
                for (index, given) in call.args.iter().enumerate() {
                    if let (Expr::Local(local), Some(name)) = (given, argument(call, index)) {
                        self.tell(*local, Some((Tells::Use, name.into())));
                    }
                }
                self.expr(&call.callee);
                self.all(&call.args);
            }
            Expr::Paren(inner) | Expr::Unary(_, inner) => self.expr(inner),
            Expr::Table(fields) => fields.iter().for_each(|field| match field {
                Field::Item(value) => self.expr(value),
                Field::Keyed(key, value) => {
                    self.expr(key);
                    self.expr(value);
                }
            }),
            Expr::Local(local) => self.referenced[*local] = true,
            Expr::Nil | Expr::Bool(_) | Expr::Number(_) | Expr::String(_) | Expr::Upvalue(_) => {}
        }
    }
}

/// Gives out the names, so that none hides another that can be seen from where
/// it is: only then the text still means the same.
struct Giving<'a> {
    found: Vec<Option<Suggestion>>,
    /// Names that belong to something else in the function.
    taken: &'a FxHashSet<Name>,
    locals: &'a mut [super::Local],
    group_unused: bool,
    /// The variables that can be seen.
    seen: Vec<usize>,
}

impl Giving<'_> {
    fn declare(&mut self, local: usize) {
        if let Some((_, name)) = self.found[local].take() {
            let free = |name: &str| {
                !self.taken.contains(name)
                    && !(self.seen.iter()).any(|other| &*self.locals[*other].name == name)
            };
            let mut numbered =
                (2..).map(
                    |number| match name.ends_with(|c: char| c.is_ascii_digit()) {
                        true => format!("{name}_{number}"),
                        false => format!("{name}{number}"),
                    },
                );
            if free(&name) {
                self.locals[local].name = Arc::from(&*name);
            } else if let Some(name) = numbered.find(|name| free(name)) {
                self.locals[local].name = Arc::from(name);
            }
        }
        self.seen.push(local);
    }

    fn block(&mut self, block: &mut Block, with: &[usize]) {
        let outside = self.seen.len();
        with.iter().for_each(|local| self.declare(*local));
        for stat in &mut *block {
            match &mut stat.kind {
                StatKind::Local { locals, .. } => {
                    locals.iter().for_each(|local| self.declare(*local));
                }
                StatKind::LocalFunction { local, .. } => self.declare(*local),
                StatKind::If { arms, otherwise } => {
                    arms.iter_mut()
                        .for_each(|arm| self.block(&mut arm.body, &[]));
                    otherwise
                        .iter_mut()
                        .for_each(|block| self.block(block, &[]));
                }
                StatKind::While { body, .. } | StatKind::Repeat { body, .. } => {
                    self.block(body, &[]);
                }
                StatKind::Do(body) => self.block(body, &[]),
                StatKind::NumericFor { local, body, .. } => self.block(body, &[*local]),
                StatKind::GenericFor { locals, body, .. } => self.block(body, locals),
                _ => {}
            }
        }
        self.seen.truncate(outside);
        if self.group_unused {
            block.dedup_by(|next, previous| self.group(next, previous));
        }
    }

    /// Keep the registers, but give a run of unused constants one line.
    fn group(&self, next: &mut Stat, previous: &mut Stat) -> bool {
        let StatKind::Local { locals, values } = &mut previous.kind else {
            return false;
        };
        let StatKind::Local {
            locals: more,
            values: given,
        } = &mut next.kind
        else {
            return false;
        };
        let unused = |local: &usize| &*self.locals[*local].name == "_";
        let constant = |value: &Expr| matches!(value, Expr::Number(_) | Expr::Bool(_));
        if locals.len() >= 8
            || locals.len() != values.len()
            || more.len() != 1
            || given.len() != 1
            || !locals.iter().chain(&*more).all(unused)
            || !values.iter().chain(&*given).all(constant)
        {
            return false;
        }
        locals.append(more);
        values.append(given);
        previous.code.end = next.code.end;
        true
    }
}

/// A script often gives each act a distance at the top of the file. The
/// closure and every function it passes that variable to share its name.
fn distances(functions: &mut [Function], found: &[Found]) {
    let Some((main, nested)) = functions.split_first_mut() else {
        return;
    };
    if main.locals.is_empty() {
        return;
    }
    let mut sources = FxHashSet::default();
    for (function, hints) in nested.iter().zip(&found[1..]) {
        for &(local, index) in &hints.captures {
            if let Some((Tells::Use, name)) = &hints.names[local]
                && matches!(
                    &**name,
                    "stopDist" | "runDist" | "successDist" | "leaveDist"
                )
                && let Some(source) = function.upvalues.get(index)
            {
                sources.insert(Arc::as_ptr(source));
            }
        }
    }
    if sources.is_empty() {
        return;
    }
    let taken: FxHashSet<_> = nested
        .iter()
        .chain([&*main])
        .flat_map(|f| f.locals.iter().filter(|l| l.known).map(|l| l.name.clone()))
        .collect();
    let mut names = (1..)
        .map(|n| format!("baseDist{n}"))
        .filter(|name| !taken.contains(name.as_str()) && !found[0].globals.contains(name.as_str()));
    let mut renamed = FxHashMap::default();
    for local in &mut main.locals {
        let key = Arc::as_ptr(&local.name);
        if !local.known
            && sources.contains(&key)
            && let Some(name) = names.next()
        {
            local.name = name.into();
            renamed.insert(key, local.name.clone());
        }
    }
    for up in nested.iter_mut().flat_map(|f| &mut f.upvalues) {
        if let Some(name) = renamed.get(&Arc::as_ptr(up)) {
            *up = name.clone();
        }
    }
}

/// Names the variables of all `functions` that only have a number so far.
pub(super) fn name(functions: &mut [Function]) {
    let read = functions.iter().map(|function| {
        let mut found = Found {
            names: vec![None; function.locals.len()],
            referenced: vec![false; function.locals.len()],
            captures: Vec::new(),
            globals: FxHashSet::default(),
            inner: Vec::new(),
        };
        // The chunk usually only defines functions. With no variables of
        // its own it need not collect every global in the script.
        if function.depth != 0 || !function.locals.is_empty() {
            found.block(&function.body);
        }
        found
    });
    let mut all: Vec<Found> = read.collect();
    // A variable would hide a global from the functions inside too. Those
    // come after the one they are in.
    for index in (0..all.len()).rev() {
        let (outer, nested) = all.split_at_mut(index + 1);
        let found = &mut outer[index];
        for &inner in &found.inner {
            found
                .globals
                .extend(nested[inner - index - 1].globals.iter().cloned());
        }
    }
    distances(functions, &all);
    let discard: Name = "_".into();
    for (index, found) in all.into_iter().enumerate() {
        let function = &functions[index];
        if function.locals.is_empty() {
            continue;
        }
        let Found {
            mut names,
            mut referenced,
            captures: _,
            globals: mut taken,
            inner,
        } = found;
        // The functions inside know a variable they use by its name.
        let used = inner.iter().flat_map(|inner| &functions[*inner].upvalues);
        let used: FxHashSet<&Name> = used.collect();
        for (index, (local, name)) in function.locals.iter().zip(&mut names).enumerate() {
            if local.known || used.contains(&local.name) {
                *name = None;
                referenced[index] = true;
            }
            if name.is_none() {
                taken.insert(local.name.clone());
            }
        }
        taken.extend(function.upvalues.iter().cloned());
        let function = &mut functions[index];
        // An underscore may itself be a global, an upvalue or a real name.
        let mut group_unused = false;
        if !taken.contains("_") {
            for (index, local) in function.locals.iter_mut().enumerate() {
                if !referenced[index] && names[index].is_none() {
                    local.name = discard.clone();
                    group_unused = true;
                }
            }
            if group_unused {
                taken.insert(discard.clone());
            }
        }
        let mut giving = Giving {
            found: names,
            taken: &taken,
            locals: &mut function.locals,
            group_unused,
            seen: Vec::new(),
        };
        let parameters: Vec<usize> = (0..function.params).collect();
        giving.block(&mut function.body, &parameters);
    }
}
