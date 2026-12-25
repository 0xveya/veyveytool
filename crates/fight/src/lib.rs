//! The fight as a player sees it, from a boss's decompiled battle script:
//!
//! - [`Fight::odds`]: which acts the boss picks, and how often, when you
//!   stand at a distance and angle (and its HP), by running its `Activate`
//!   function with probabilities instead of a random roll.
//! - [`Fight::bands`]: the same over distance, as "0–2 m: …, 2–4 m: …".
//! - [`Fight::plan`]: what an act does (approach, attacks, combos with
//!   their odds) and what follows it (the after-act function, AI memory it
//!   sets for the next pick).
//! - [`Fight::flowchart`]: any function's graph rewritten in plain English
//!   for the inspector's flowchart.
//!
//! Works on Dark Souls (Remastered), Dark Souls III and Elden Ring scripts
//! decompiled by `veyveytool-luadec`.
mod eval;
pub mod expr;
pub mod human;
mod places;
mod tree;

pub use tree::{
    ActNode, Cause, Combo, ComboRange, ComboSide, First, Follow, Phase, Place, Plan, Range, Side,
    Special, State, Tree, Zone, same_ranges,
};

use eval::{Interp, Program, Val};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use veyveytool_luadec::{Block, Exit, FunctionView, Graph, Stmt as LuaStmt};

/// Where the player is and what the AI can see.
#[derive(Clone, Debug, PartialEq)]
pub struct Situation {
    /// Meters from the boss.
    pub distance: f32,
    /// Degrees clockwise from the boss's front (180 = behind it).
    pub angle: f32,
    /// Boss HP, 0–1.
    pub hp: f32,
    pub player_hp: f32,
    /// AI memory (`GetNumber`) at the start of the pick.
    pub numbers: BTreeMap<i64, f64>,
    /// Answers to questions the overview cannot know (special effects,
    /// places, timers), keyed as in [`Odds::assumptions`].
    pub flags: BTreeMap<String, bool>,
    /// Special effects on the boss: the ones it starts with. An answer in
    /// `flags` counts more.
    pub effects: BTreeSet<i64>,
    /// The watched effect that just started on it, in [`Fight::combo`].
    pub signal: Option<i64>,
}

impl Default for Situation {
    fn default() -> Self {
        Self {
            distance: 3.0,
            angle: 0.0,
            hp: 1.0,
            player_hp: 1.0,
            numbers: BTreeMap::new(),
            flags: BTreeMap::new(),
            effects: BTreeSet::new(),
            signal: None,
        }
    }
}

/// One thing an act makes the boss do.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Step {
    Approach {
        stop: Option<f64>,
        run_from: Option<f64>,
        guard: Option<f64>,
    },
    Attack {
        anim: u32,
        goal: String,
    },
    Move {
        goal: String,
        anim: Option<u32>,
    },
    SetFlag {
        index: i64,
        value: f64,
    },
    /// Watches for a special effect on itself (set by the animation); when
    /// it appears, the Interrupt function picks a follow-up.
    Observe(i64),
    /// Drops what it was doing and picks an act again.
    Replan,
    Call(String),
}

impl Step {
    /// Bookkeeping a player does not see (memory writes, effect watches).
    pub fn is_bookkeeping(&self) -> bool {
        matches!(self, Step::SetFlag { .. } | Step::Observe(_))
    }
}

/// Where `StepSafety` prefers to go: its first four numbers weigh front, back,
/// left and right, wherever there is room.
fn safe_step(front: Option<f64>, rest: &[Val]) -> Option<&'static str> {
    let weight = |index: usize| match rest.get(index) {
        Some(Val::Num(weight)) => *weight,
        _ => 0.,
    };
    let ways = [
        (front.unwrap_or(0.), "StepForward"),
        (weight(0), "StepBack"),
        (weight(1).max(weight(2)), "StepAside"),
    ];
    let most = ways.iter().map(|(weight, _)| *weight).fold(0., f64::max);
    let mut best = ways
        .iter()
        .filter(|(weight, _)| *weight > 0. && *weight >= most);
    let way = best.next().map(|(_, way)| *way);
    way.filter(|_| best.next().is_none())
}

impl Step {
    pub fn from_goal(goal: &str, anim: Option<f64>, rest: &[Val]) -> Self {
        let short = goal
            .trim_start_matches("GOAL_COMMON_")
            .trim_start_matches("GOAL_");
        let anim_id = anim.filter(|a| *a >= 0.0).map(|a| a as u32);
        if (short.contains("Attack") || short.contains("Combo"))
            && let Some(anim) = anim_id
        {
            return Step::Attack {
                anim,
                goal: short.to_owned(),
            };
        }
        if short == "StepSafety" {
            return Step::Move {
                goal: safe_step(anim, rest).unwrap_or(short).to_owned(),
                anim: None,
            };
        }
        Step::Move {
            goal: short.to_owned(),
            anim: anim_id.filter(|a| *a > 0),
        }
    }

    /// The animation this step plays, if any.
    pub fn animation(&self) -> Option<u32> {
        match self {
            Step::Attack { anim, .. } => Some(*anim),
            Step::Move { anim, .. } => *anim,
            _ => None,
        }
    }

    /// Short action name for a preview whose animation is unavailable.
    pub fn preview_label(&self) -> String {
        match self {
            Step::Move { goal, .. } => Step::Move {
                goal: goal.clone(),
                anim: None,
            }
            .describe(),
            Step::Attack { .. } => self
                .describe()
                .rsplit_once(' ')
                .map(|(label, _)| label.to_owned())
                .unwrap_or_default(),
            _ => self.describe(),
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Step::Approach {
                stop,
                run_from,
                guard,
            } => {
                let mut s = match stop {
                    Some(d) => format!("Closes to {} m", expr::num(*d)),
                    None => "Closes in".to_owned(),
                };
                match run_from {
                    Some(r) if *r < 100.0 && stop.is_none_or(|s| *r > s) => {
                        s.push_str(&format!(", running beyond {} m", expr::num(*r)))
                    }
                    _ => {}
                }
                if let Some(g) = guard.filter(|g| *g > 0.0) {
                    s.push_str(&format!(" ({}% guarding)", expr::num(g)));
                }
                s
            }
            Step::Attack { anim, goal } => {
                let kind = if goal.contains("ComboFinal") {
                    "Combo finisher"
                } else if goal.contains("ComboRepeat") {
                    "Combo repeat"
                } else if goal.contains("Combo") {
                    "Combo attack"
                } else {
                    "Attack"
                };
                format!("{kind} {anim}")
            }
            Step::Move { goal, anim } => {
                let what = match goal.as_str() {
                    "StepForward" => "Steps forward",
                    "StepBack" => "Steps back",
                    "StepAside" => "Steps aside",
                    g if g.ends_with("StepLR") => "Steps aside",
                    g if g.ends_with("StepBack") => "Steps back",
                    g if g.ends_with("StepFront") => "Steps forward",
                    g if g.contains("SpinStep")
                        || g.contains("StepSafety")
                        || g.contains("StepBLR") =>
                    {
                        "Steps/rolls"
                    }
                    g if g.contains("SidewayMove") || g.contains("SideWayMove") => "Strafes",
                    g if g.contains("LeaveTarget") => "Backs off",
                    g if g.contains("KeepDist") => "Keeps away",
                    g if g.contains("Approach") => "Walks up",
                    g if g.contains("Warp") => "Teleports",
                    g if g.contains("MoveToSomewhere") => "Walks",
                    g if g.contains("Wait") => "Waits",
                    g if g.contains("Guard") => "Guards",
                    g if g.contains("Turn") => "Turns to you",
                    g if g.contains("AfterAttackAct") || g.contains("GetWellSpace") => {
                        "Repositions"
                    }
                    g if g.contains("EndureAttack") => "Endure attack",
                    g => {
                        return format!("{g}{}", anim.map(|a| format!(" {a}")).unwrap_or_default());
                    }
                };
                match anim {
                    Some(a) => format!("{what} ({a})"),
                    None => what.to_owned(),
                }
            }
            Step::SetFlag { index, value } => {
                format!("Remembers #{index} = {}", expr::num(*value))
            }
            Step::Observe(effect) => format!("Watches for effect {effect} (combo follow-up)"),
            Step::Replan => "Picks a new act".to_owned(),
            Step::Call(name) if name.contains("ActAfter") || name.contains("GetWellSpace") => {
                "Repositions".to_owned()
            }
            Step::Call(name) => format!("Runs {name}"),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ActOdds {
    pub act: u32,
    /// 0–1.
    pub chance: f64,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Odds {
    pub acts: Vec<ActOdds>,
    /// Chance that no act is picked (the AI waits or falls through).
    pub none: f64,
    /// Questions nobody can answer from the script alone, and the answer
    /// taken (change it in [`Situation::flags`]). [`human::question`] puts
    /// one in words.
    pub assumptions: BTreeMap<String, bool>,
    pub incomplete: bool,
}

/// Upper bound on distance samples taken by [`Fight::bands`].
pub const MAX_BAND_SAMPLES: usize = 4096;

#[derive(Clone, Debug, Serialize)]
pub struct Band {
    pub from: f32,
    pub to: f32,
    pub acts: Vec<(u32, f64)>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Outcome {
    pub chance: f64,
    pub steps: Vec<Step>,
}

pub struct Fight {
    functions: Vec<FunctionView>,
    /// `functions`, parsed.
    programs: Vec<Program>,
    globals: HashMap<String, Val>,
    activate: Option<usize>,
    weights: Option<String>,
    act_funcs: BTreeMap<u32, String>,
    defaults: BTreeMap<u32, Vec<Val>>,
    after: Option<String>,
}

fn find(functions: &[FunctionView], name: &str) -> Option<usize> {
    functions.iter().position(|f| f.name == name).or_else(|| {
        functions.iter().position(|f| {
            f.name.ends_with(&format!(".{name}")) || f.name.ends_with(&format!("_{name}"))
        })
    })
}

/// `Nata224000_Act01` / `Goal.Act01` -> 1.
pub fn act_number(function: &str) -> Option<u32> {
    let at = function.rfind("Act")?;
    if at > 0 && !matches!(function.as_bytes()[at - 1], b'_' | b'.') {
        return None;
    }
    function[at + 3..].parse().ok()
}

impl Fight {
    pub fn new(functions: &[FunctionView]) -> Self {
        let functions = functions.to_vec();
        let programs: Vec<Program> = functions.iter().map(|f| Program::new(&f.graph)).collect();
        let mut globals = HashMap::new();
        let sit = Situation::default();
        if let Some(main) = functions.iter().position(|f| f.depth == 0) {
            let mut i = Interp::new(&sit);
            if let Some(p) = i
                .run(&programs[main], HashMap::new())
                .paths
                .into_iter()
                .next()
            {
                globals = p
                    .env
                    .into_iter()
                    .filter(|(_, v)| matches!(v, Val::Num(_) | Val::Str(_) | Val::Bool(_)))
                    .collect();
            }
        }
        let calls_battle = |f: &FunctionView| {
            // The main chunk only defines functions named `…Battle_Activate`.
            f.depth > 0
                && f.graph
                    .blocks
                    .iter()
                    .flat_map(|b| &b.stmts)
                    .any(|s| s.text.contains("Battle_Activate("))
        };
        // Older scripts (Dark Souls' Gwyn, Gaping Dragon) roll and call
        // their act functions directly instead.
        let calls_acts = |f: &FunctionView| {
            f.graph.blocks.iter().flat_map(|b| &b.stmts).any(|s| {
                let call = s.text.split('(').next().unwrap_or("").trim();
                act_number(call).is_some() && !call.contains(':')
            })
        };
        let is_activate =
            |f: &FunctionView| f.name.ends_with("_Activate") || f.name.ends_with(".Activate");
        // Oldest style (Dark Souls' Sif): `ActNNPer` weights and the attacks
        // inline in Activate.
        let picks_inline = |f: &FunctionView| {
            f.graph.blocks.iter().any(|b| match &b.exit {
                Exit::Branch { cond, .. } => {
                    let c = cond.trim_end();
                    c.ends_with("Per") && c.contains("Act")
                }
                _ => false,
            })
        };
        let activate = functions
            .iter()
            .position(|f| is_activate(f) && calls_battle(f))
            .or_else(|| functions.iter().position(calls_battle))
            .or_else(|| {
                functions
                    .iter()
                    .position(|f| is_activate(f) && calls_acts(f))
            })
            .or_else(|| {
                functions
                    .iter()
                    .position(|f| is_activate(f) && picks_inline(f))
            });
        let weights = activate.and_then(|a| {
            functions[a]
                .graph
                .blocks
                .iter()
                .flat_map(|b| &b.stmts)
                .find_map(|s| {
                    let at = s.text.find("Battle_Activate(")?;
                    let e = expr::expr(
                        &s.text[s.text[..at]
                            .rfind(|c: char| !c.is_alphanumeric() && c != '_')
                            .map_or(0, |i| i + 1)..],
                    );
                    match e {
                        expr::Expr::Call(_, args) => match args.get(2) {
                            Some(expr::Expr::Name(n)) => Some(n.clone()),
                            _ => None,
                        },
                        _ => None,
                    }
                })
        });
        let mut fight = Self {
            functions,
            programs,
            globals,
            activate,
            weights,
            act_funcs: BTreeMap::new(),
            defaults: BTreeMap::new(),
            after: None,
        };
        // Act functions and defaults rarely depend on the situation: take
        // them from a few representative runs.
        for d in [1.0, 4.0, 10.0] {
            let sit = Situation {
                distance: d,
                ..Situation::default()
            };
            for p in fight.run_activate(&sit).paths {
                if let Some(b) = p.battle {
                    fight.act_funcs.extend(b.funcs);
                    fight.defaults.extend(b.defaults);
                    if b.after.is_some() {
                        fight.after = b.after;
                    }
                }
            }
        }
        fight
    }

    /// Whether the script has an act-picking `Activate` this can read.
    pub fn has_activate(&self) -> bool {
        self.activate.is_some()
    }

    pub fn activate(&self) -> Option<&FunctionView> {
        self.activate.map(|i| &self.functions[i])
    }

    fn run_activate(&self, sit: &Situation) -> eval::Run {
        let mut i = Interp::new(sit);
        match self.activate {
            Some(a) => i.run(&self.programs[a], self.globals.clone()),
            None => eval::Run {
                paths: Vec::new(),
                assumptions: Default::default(),
                incomplete: false,
            },
        }
    }

    pub fn odds(&self, sit: &Situation) -> Odds {
        let run = self.run_activate(sit);
        let mut acc: BTreeMap<u32, f64> = BTreeMap::new();
        let mut notes: BTreeMap<u32, Vec<String>> = BTreeMap::new();
        let mut none = 0.0;
        let mut total = 0.0;
        for p in &run.paths {
            total += p.weight;
            let inline;
            let b = match (&p.battle, p.inline_act) {
                (Some(b), _) => b,
                (None, Some((act, _))) => {
                    inline = eval::Battle {
                        weights: [(act, 1.0)].into(),
                        ..Default::default()
                    };
                    &inline
                }
                (None, None) => {
                    none += p.weight;
                    continue;
                }
            };
            let sum: f64 = b.weights.values().filter(|w| **w > 0.0).sum();
            if sum <= 0.0 {
                none += p.weight;
                continue;
            }
            for (act, w) in &b.weights {
                if *w > 0.0 {
                    *acc.entry(*act).or_default() += p.weight * w / sum;
                    if let Some(n) = b.notes.get(act) {
                        let list = notes.entry(*act).or_default();
                        for note in n {
                            if !list.contains(note) {
                                list.push(note.clone());
                            }
                        }
                    }
                }
            }
        }
        let total = if total > 0.0 { total } else { 1.0 };
        let mut acts: Vec<ActOdds> = acc
            .into_iter()
            .map(|(act, c)| ActOdds {
                act,
                chance: c / total,
                notes: notes.remove(&act).unwrap_or_default(),
            })
            .collect();
        acts.sort_by(|a, b| b.chance.total_cmp(&a.chance).then(a.act.cmp(&b.act)));
        Odds {
            acts,
            none: none / total,
            assumptions: run.assumptions,
            incomplete: run.incomplete,
        }
    }

    /// Act odds over distance (`step` meters), merged into bands with the
    /// same top acts (rounded to whole percents).
    ///
    /// Distance bands from 0 to `max` sampled every `step` metres. Returns nothing for a
    /// non-finite or negative range or a non-positive step; at most [`MAX_BAND_SAMPLES`].
    pub fn bands(&self, sit: &Situation, max: f32, step: f32) -> Vec<Band> {
        let mut out: Vec<Band> = Vec::new();
        if !(max.is_finite() && max >= 0.0 && step.is_finite() && step > 0.0) {
            return out;
        }
        let steps = ((max + 1e-3) / step)
            .floor()
            .min((MAX_BAND_SAMPLES - 1) as f32);
        for i in 0..=steps as usize {
            let d = i as f32 * step;
            let odds = self.odds(&Situation {
                distance: d,
                ..sit.clone()
            });
            let acts: Vec<(u32, f64)> = odds
                .acts
                .iter()
                .filter(|a| a.chance >= 0.005)
                .map(|a| (a.act, (a.chance * 100.0).round() / 100.0))
                .collect();
            match out.last_mut() {
                Some(last) if last.acts == acts => last.to = d,
                _ => out.push(Band {
                    from: d,
                    to: d,
                    acts,
                }),
            }
        }
        out
    }

    /// The function an act runs (`None` for a default approach-and-attack).
    pub fn act_function(&self, act: u32) -> Option<&FunctionView> {
        self.act_index(act).map(|i| &self.functions[i])
    }

    fn act_index(&self, act: u32) -> Option<usize> {
        let name = self.act_funcs.get(&act);
        name.and_then(|n| find(&self.functions, n)).or_else(|| {
            self.functions
                .iter()
                .position(|f| f.depth > 0 && act_number(&f.name) == Some(act))
        })
    }

    fn outcomes(&self, function: usize, sit: &Situation) -> Vec<Outcome> {
        self.outcomes_within(function, sit, 2)
    }

    /// `outcomes`, with the acts the function calls by name done as well,
    /// `depth` calls deep.
    fn outcomes_within(&self, function: usize, sit: &Situation, depth: u8) -> Vec<Outcome> {
        let mut i = Interp::new(sit);
        let run = i.run(&self.programs[function], self.globals.clone());
        let mut grouped: Vec<Outcome> = Vec::new();
        let mut add = |chance: f64, steps: Vec<Step>| {
            if let Some(o) = grouped.iter_mut().find(|o| o.steps == steps) {
                o.chance += chance;
            } else {
                grouped.push(Outcome { chance, steps });
            }
        };
        for p in run.paths {
            let called = p.battle.as_ref().filter(|_| depth > 0).and_then(|battle| {
                let (act, name) = battle.funcs.first_key_value()?;
                find(&self.functions, name).or_else(|| self.act_index(*act))
            });
            let Some(called) = called else {
                add(p.weight, p.steps);
                continue;
            };
            for then in self.outcomes_within(called, sit, depth - 1) {
                let mut steps = p.steps.clone();
                steps.extend(then.steps);
                add(p.weight * then.chance, steps);
            }
        }
        grouped.sort_by(|a, b| b.chance.total_cmp(&a.chance));
        grouped
    }

    /// What act `act` does where you stand, as weighted step sequences.
    pub fn plan(&self, act: u32, sit: &Situation) -> Vec<Outcome> {
        if let Some(function) = self.act_index(act) {
            return self.outcomes(function, sit);
        }
        // Inline picks: the Activate paths that took this act.
        let run = self.run_activate(sit);
        let mine: Vec<&eval::Path> = run
            .paths
            .iter()
            .filter(|p| p.battle.is_none() && p.inline_act.map(|a| a.0) == Some(act))
            .collect();
        if !mine.is_empty() {
            let total: f64 = mine.iter().map(|p| p.weight).sum();
            let mut grouped: Vec<Outcome> = Vec::new();
            for p in mine {
                let chance = p.weight / total.max(1e-12);
                match grouped.iter_mut().find(|o| o.steps == p.steps) {
                    Some(o) => o.chance += chance,
                    None => grouped.push(Outcome {
                        chance,
                        steps: p.steps.clone(),
                    }),
                }
            }
            grouped.sort_by(|a, b| b.chance.total_cmp(&a.chance));
            return grouped;
        }
        if let Some(d) = self.defaults.get(&act) {
            let stop = d.first().and_then(Val::num);
            let anim = d.get(2).and_then(Val::num);
            let mut steps = vec![Step::Approach {
                stop,
                run_from: stop.map(|s| s + 2.0),
                guard: None,
            }];
            if let Some(a) = anim {
                steps.push(Step::Attack {
                    anim: a as u32,
                    goal: "Attack".into(),
                });
            }
            return vec![Outcome { chance: 1.0, steps }];
        }
        Vec::new()
    }

    /// The after-act function (`…_ActAfter_AdjustSpace`) that runs once an
    /// act finishes: spacing, steps and strafes before the next pick.
    /// The goal's Interrupt function (follow-ups when watched effects
    /// appear, guard breaks, parries).
    pub fn interrupt(&self) -> Option<&FunctionView> {
        self.interrupt_index().map(|i| &self.functions[i])
    }

    fn interrupt_index(&self) -> Option<usize> {
        self.functions.iter().position(|f| {
            f.depth > 0 && (f.name.ends_with("Interrupt") || f.name.ends_with("Interupt"))
        })
    }

    /// What follows when an act's watched effect `effect` appears: the
    /// Interrupt function run with that effect on the boss, as weighted
    /// step sequences (empty steps: no follow-up).
    pub fn combo(&self, effect: i64, sit: &Situation) -> Vec<Outcome> {
        let Some(interrupt) = self.interrupt_index() else {
            return Vec::new();
        };
        let sit = Situation {
            signal: Some(effect),
            ..sit.clone()
        };
        self.outcomes(interrupt, &sit)
    }

    pub fn after(&self) -> Option<&FunctionView> {
        self.after_index().map(|i| &self.functions[i])
    }

    fn after_index(&self) -> Option<usize> {
        let name = self.after.as_ref()?;
        find(&self.functions, name)
    }

    pub fn after_plan(&self, sit: &Situation) -> Vec<Outcome> {
        self.after_index()
            .map(|function| self.outcomes(function, sit))
            .unwrap_or_default()
    }

    /// What it likeliest does right where it would pick an act, without
    /// picking one.
    fn without_act(&self, sit: &Situation) -> Vec<Step> {
        let paths = self.run_activate(sit).paths.into_iter();
        let steps = paths
            .filter(|path| path.battle.is_none() && path.inline_act.is_none())
            .max_by(|a, b| a.weight.total_cmp(&b.weight))
            .map(|path| path.steps)
            .unwrap_or_default();
        steps.into_iter().filter(|s| !s.is_bookkeeping()).collect()
    }

    /// What `Activate` itself does (memory writes, effect watches) on the
    /// likeliest way to pick `act`.
    fn picking(&self, act: u32, sit: &Situation) -> Vec<Step> {
        let picks = |path: &eval::Path| match &path.battle {
            Some(battle) => battle.weights.get(&act).is_some_and(|weight| *weight > 0.0),
            None => false,
        };
        self.run_activate(sit)
            .paths
            .into_iter()
            .filter(picks)
            .max_by(|a, b| a.weight.total_cmp(&b.weight))
            .map(|path| path.steps)
            .unwrap_or_default()
    }

    /// The next pick after `act` runs: AI memory it sets (`SetNumber`, when
    /// it is picked, in its most likely outcome and the after-act function)
    /// carried into
    /// another `Activate` run where you stand.
    pub fn follow_up(&self, act: u32, sit: &Situation) -> (BTreeMap<i64, f64>, Odds) {
        let mut numbers = sit.numbers.clone();
        let mut set = BTreeMap::new();
        let picked = self.picking(act, sit);
        let plans = [self.plan(act, sit), self.after_plan(sit)];
        let steps = plans.iter().filter_map(|plan| plan.first());
        for step in picked.iter().chain(steps.flat_map(|o| &o.steps)) {
            if let Step::SetFlag { index, value } = step {
                numbers.insert(*index, *value);
                set.insert(*index, *value);
            }
        }
        let odds = self.odds(&Situation {
            numbers,
            ..sit.clone()
        });
        (set, odds)
    }

    /// Acts whose pick depends on AI memory an act sets: `(act, memory index)`.
    pub fn memory_reads(&self) -> Vec<i64> {
        let Some(a) = self.activate() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for b in &a.graph.blocks {
            let texts = b
                .stmts
                .iter()
                .map(|s| s.text.as_str())
                .chain(match &b.exit {
                    Exit::Branch { cond, .. } => Some(cond.as_str()),
                    _ => None,
                });
            for t in texts {
                let mut rest = t;
                while let Some(at) = rest.find("GetNumber(") {
                    rest = &rest[at + 10..];
                    if let Some(n) = rest
                        .split(')')
                        .next()
                        .and_then(|n| n.trim().parse::<i64>().ok())
                        && !out.contains(&n)
                    {
                        out.push(n);
                    }
                }
            }
        }
        out
    }

    /// A function's flowchart in plain English: conditions as questions,
    /// act weights, approaches and attacks; bookkeeping lines dropped and
    /// empty pass-through boxes removed.
    pub fn flowchart(&self, function: &FunctionView) -> FunctionView {
        let b = human::bindings(
            function
                .graph
                .blocks
                .iter()
                .flat_map(|b| b.stmts.iter().map(|s| s.text.clone())),
        );
        let weights = self.weights.as_deref();
        let n = function.graph.blocks.len();
        let pos: HashMap<usize, usize> = function
            .graph
            .blocks
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id, i))
            .collect();
        let mut stmts: Vec<Vec<LuaStmt>> = Vec::with_capacity(n);
        for block in &function.graph.blocks {
            stmts.push(
                block
                    .stmts
                    .iter()
                    .filter_map(|s| {
                        human::statement(&s.text, weights, &b).map(|text| LuaStmt {
                            text,
                            attacks: s.attacks.clone(),
                        })
                    })
                    .collect(),
            );
        }
        // Follow empty boxes that only jump on, or branch to one place.
        let mut next: HashMap<usize, usize> = HashMap::new();
        for _ in 0..4 {
            for (i, block) in function.graph.blocks.iter().enumerate() {
                if !stmts[i].is_empty() {
                    continue;
                }
                let resolve = |id: usize, next: &HashMap<usize, usize>| {
                    let mut id = id;
                    for _ in 0..n {
                        match next.get(&id) {
                            Some(t) if *t != id => id = *t,
                            _ => break,
                        }
                    }
                    id
                };
                let target = match &block.exit {
                    Exit::Goto(t) => Some(resolve(*t, &next)),
                    Exit::Branch { yes, no, .. } if resolve(*yes, &next) == resolve(*no, &next) => {
                        Some(resolve(*yes, &next))
                    }
                    _ => None,
                };
                if let Some(t) = target.filter(|t| *t != block.id) {
                    next.insert(block.id, t);
                }
            }
        }
        let forward = |mut id: usize| {
            for _ in 0..n {
                match next.get(&id) {
                    Some(t) if *t != id => id = *t,
                    _ => break,
                }
            }
            id
        };
        let entry = function
            .graph
            .blocks
            .first()
            .map(|b| forward(b.id))
            .unwrap_or(0);
        // Keep blocks reachable from the entry, renumbered densely.
        let mut keep: Vec<usize> = Vec::new();
        let mut stack = vec![entry];
        while let Some(id) = stack.pop() {
            if keep.contains(&id) {
                continue;
            }
            let Some(&i) = pos.get(&id) else { continue };
            keep.push(id);
            match &function.graph.blocks[i].exit {
                Exit::Goto(t) => stack.push(forward(*t)),
                Exit::Branch { yes, no, .. } => {
                    stack.push(forward(*no));
                    stack.push(forward(*yes));
                }
                Exit::Return => {}
            }
        }
        keep.sort_by_key(|id| if *id == entry { 0 } else { id + 1 });
        let renum: HashMap<usize, usize> =
            keep.iter().enumerate().map(|(k, id)| (*id, k)).collect();
        let blocks = keep
            .iter()
            .map(|id| {
                let i = pos[id];
                let src = &function.graph.blocks[i];
                let exit = match &src.exit {
                    Exit::Return => Exit::Return,
                    Exit::Goto(t) => Exit::Goto(renum.get(&forward(*t)).copied().unwrap_or(0)),
                    Exit::Branch { cond, yes, no } => Exit::Branch {
                        cond: format!("{}?", human::condition(&expr::expr(cond), &b)),
                        yes: renum.get(&forward(*yes)).copied().unwrap_or(0),
                        no: renum.get(&forward(*no)).copied().unwrap_or(0),
                    },
                };
                Block {
                    id: renum[id],
                    start: src.start,
                    end: src.end,
                    stmts: stmts[i].clone(),
                    exit,
                }
            })
            .collect();
        FunctionView {
            name: function.name.clone(),
            params: function.params.clone(),
            line: function.line,
            depth: function.depth,
            graph: Graph { blocks },
            attacks: function.attacks.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_labels_describe_moves_without_requiring_an_animation() {
        assert_eq!(
            Step::from_goal("GOAL_COMMON_SidewayMove", None, &[]).preview_label(),
            "Strafes"
        );
        assert_eq!(
            Step::from_goal("GOAL_COMMON_SpinStep", Some(701.), &[]).preview_label(),
            "Steps/rolls"
        );
        let numbers = |numbers: &[f64]| numbers.iter().copied().map(Val::Num).collect::<Vec<_>>();
        let step = |front, rest: &[f64]| {
            Step::from_goal("GOAL_COMMON_StepSafety", Some(front), &numbers(rest)).describe()
        };
        assert_eq!(step(-1., &[100., 0., 0.]), "Steps back");
        assert_eq!(step(-1., &[0., 50., 50.]), "Steps aside");
        assert_eq!(step(-1., &[50., 50., 50.]), "Steps/rolls");
        assert_eq!(
            Step::from_goal("GOAL_COMMON_Wait", None, &[]).preview_label(),
            "Waits"
        );
        for (goal, label) in [
            ("GOAL_EnemyStepLR", "Steps aside"),
            ("GOAL_EnemyStepBack", "Steps back"),
            ("GOAL_EnemyStepBLR", "Steps/rolls"),
            ("GOAL_COMMON_FlexibleSideWayMove", "Strafes"),
            ("GOAL_EnemyFlexibleApproach", "Walks up"),
            ("GOAL_EnemyKeepDist", "Keeps away"),
            ("GOAL_COMMON_ToTargetWarp", "Teleports"),
        ] {
            assert_eq!(Step::from_goal(goal, None, &[]).preview_label(), label);
        }
        assert_eq!(
            Step::from_goal("GOAL_COMMON_AttackTunableSpin", Some(3021.), &[]).preview_label(),
            "Attack"
        );
    }

    #[test]
    fn bands_reject_bad_steps_and_cap_samples() {
        let fight = Fight::new(&[]);
        let sit = Situation::default();
        assert!(fight.bands(&sit, 10.0, 0.0).is_empty());
        assert!(fight.bands(&sit, 10.0, -1.0).is_empty());
        assert!(fight.bands(&sit, f32::INFINITY, 1.0).is_empty());
        assert!(fight.bands(&sit, 10.0, f32::NAN).is_empty());
        // A step so small the sample count overflows usize is capped, not a panic.
        let bands = fight.bands(&sit, 1e30, f32::MIN_POSITIVE);
        assert_eq!(bands.len(), 1);
        assert_eq!(fight.bands(&sit, 2.0, 0.5)[0].to, 2.0);
    }

    #[test]
    fn roll_ranges() {
        assert_eq!(act_number("Nata224000_Act01"), Some(1));
        assert_eq!(act_number("Goal.Act12"), Some(12));
    }
}
