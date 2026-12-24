//! The whole fight as a decision tree, like a hand-made move-tree chart:
//!
//! ```text
//! Phase (its HP) ─ where you are (angle) ─ how far (distance) ─ Act 07 30%
//!                                                              └ attacks, cooldown, what follows
//! ```
//!
//! Built by running `Activate` over a grid of situations and merging the
//! situations that pick the same acts, so every branch is a real difference
//! in what the boss does.
use crate::{Outcome, Step};
use serde::Serialize;
use std::collections::BTreeMap;

mod survey;
mod sweep;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Tree {
    /// The usual fight, then what it does when a question nobody can answer
    /// from the script (a special effect on itself, where you stand, …) has
    /// another answer.
    pub states: Vec<State>,
    /// Interrupt follow-ups (combos) per state and watched effect.
    pub combos: Vec<Combo>,
    /// Effects it watches for whatever it does. Which of its animations
    /// start them is in the game's animation events: [`Tree::with_signals`].
    pub watches: Vec<i64>,
    /// Animations that start an effect it follows up on.
    pub signals: BTreeMap<u32, Vec<i64>>,
    /// Questions with an assumed answer that would change what it picks:
    /// change them in [`Situation::flags`].
    pub assumptions: BTreeMap<String, bool>,
    /// What each act does, and what it leads to.
    pub acts: BTreeMap<u32, ActNode>,
    /// What it does after every act (spacing, steps).
    pub after: Vec<Outcome>,
    pub incomplete: bool,
}

/// Where an act can be picked: a distance band within an angle span around
/// the boss, and the chance of picking it there.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Zone {
    /// Meters; `to = None` for "and beyond".
    pub from: f32,
    pub to: Option<f32>,
    /// Degrees clockwise from the boss's front, `start..end` (may wrap).
    pub start: f32,
    pub end: f32,
    pub chance: f64,
}

impl Tree {
    /// Ties the follow-ups to the acts they come after, with the effects
    /// each animation starts.
    pub fn with_signals(mut self, animations: &BTreeMap<u32, Vec<i64>>) -> Self {
        let follows = |effect: &&i64| self.combos.iter().any(|combo| combo.effect == **effect);
        self.signals = animations
            .iter()
            .map(|(animation, effects)| (*animation, effects.iter().filter(follows).copied()))
            .map(|(animation, effects)| (animation, effects.collect::<Vec<_>>()))
            .filter(|(_, effects)| !effects.is_empty())
            .collect();
        for node in self.acts.values_mut() {
            for effect in signalled(&self.signals, &node.plan) {
                if self.watches.contains(&effect) && !node.observes.contains(&effect) {
                    node.observes.push(effect);
                }
            }
        }
        self
    }

    /// The effects that may follow `outcomes`: the ones they watch for
    /// themselves, and the ones their animations start.
    pub fn next_effects(&self, outcomes: &[Outcome]) -> Vec<i64> {
        let mut effects = Vec::new();
        let watched = outcomes
            .iter()
            .flat_map(|o| &o.steps)
            .filter_map(|s| match s {
                Step::Observe(effect) => Some(*effect),
                _ => None,
            });
        for effect in watched.chain(signalled(&self.signals, outcomes)) {
            let follows = self.combos.iter().any(|combo| combo.effect == effect);
            if follows && !effects.contains(&effect) {
                effects.push(effect);
            }
        }
        effects
    }
    /// Every place `act` can be picked, across states and HP phases (the same
    /// band and span keeps its highest chance).
    pub fn zones(&self, act: u32) -> Vec<Zone> {
        let mut out: Vec<Zone> = Vec::new();
        for phase in self.states.iter().flat_map(|s| &s.phases) {
            for side in &phase.sides {
                for range in &side.ranges {
                    let Some(chance) = range
                        .acts
                        .iter()
                        .find(|(a, _)| *a == act)
                        .map(|(_, c)| *c)
                        .filter(|c| *c > 0.0)
                    else {
                        continue;
                    };
                    for &(start, end) in &side.spans {
                        let zone = Zone {
                            from: range.from,
                            to: range.to,
                            start,
                            end,
                            chance,
                        };
                        match out.iter_mut().find(|z| {
                            z.from == zone.from
                                && z.to == zone.to
                                && z.start == zone.start
                                && z.end == zone.end
                        }) {
                            Some(existing) => existing.chance = existing.chance.max(chance),
                            None => out.push(zone),
                        }
                    }
                }
            }
        }
        out
    }

    /// The states and phases of `places` in words, `None` when that is the
    /// whole tree.
    pub fn places_label(&self, places: &[(usize, usize)]) -> Option<String> {
        let mut labels = Vec::new();
        let mut everywhere = true;
        for (index, state) in self.states.iter().enumerate() {
            let phases: Vec<&Phase> = state
                .phases
                .iter()
                .enumerate()
                .filter(|(phase, _)| places.contains(&(index, *phase)))
                .map(|(_, phase)| phase)
                .collect();
            let whole = phases.len() == state.phases.len();
            everywhere &= whole;
            if phases.is_empty() {
                continue;
            }
            let hp: Vec<String> = phases.iter().map(|phase| phase.label()).collect();
            labels.push(match (self.states.len() > 1, whole) {
                (true, true) => state.label(),
                (true, false) => format!("{} · {}", state.label(), hp.join(", ")),
                (false, _) => hp.join(", "),
            });
        }
        (!everywhere).then(|| labels.join(" / "))
    }

    /// The act whose plan plays animation `anim` (the first, if several).
    pub fn act_for_animation(&self, anim: u32) -> Option<u32> {
        self.acts.iter().find_map(|(act, node)| {
            node.plan
                .iter()
                .flat_map(|o| &o.steps)
                .any(|s| s.animation() == Some(anim))
                .then_some(*act)
        })
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct State {
    /// The questions (as in [`Situation::flags`]) and their answers, none
    /// for the usual fight.
    pub when: Vec<(String, bool)>,
    /// Without the phases that are just like in the usual fight.
    pub phases: Vec<Phase>,
}

/// A question answered, in words.
fn answered((question, yes): &(String, bool)) -> String {
    let text = crate::human::question(question);
    if *yes { text } else { format!("not ({text})") }
}

impl State {
    pub fn label(&self) -> String {
        if self.when.is_empty() {
            return "Usually".into();
        }
        let answers: Vec<String> = self.when.iter().map(answered).collect();
        format!("When {}", answers.join(" and "))
    }
}

/// What it does once, before the rest of a phase.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct First {
    pub act: Option<u32>,
    /// What it does instead of picking an act.
    pub steps: Vec<Step>,
    /// The question whose answer has to change for it to go on, when the
    /// act does not remember by itself that it is done.
    pub until: Option<(String, bool)>,
}

impl First {
    /// The act, or the steps that are none.
    pub fn describe(&self) -> String {
        match self.act {
            Some(act) => format!("Act {act:02}"),
            None => {
                let steps: Vec<String> = self.steps.iter().map(Step::describe).collect();
                steps.join(" → ")
            }
        }
    }

    pub fn label(&self) -> String {
        match &self.until {
            None => "First".into(),
            Some(until) => format!("First, until {}", answered(until)),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Phase {
    /// HP range, 0–1: above `hp_from`, up to and including `hp_to` (the
    /// lowest phase starts at 0).
    pub hp_from: f32,
    pub hp_to: f32,
    /// The opener, or what it does when the phase begins.
    pub first: Vec<First>,
    pub sides: Vec<Side>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Side {
    /// Angle spans, degrees clockwise from the boss's front, `from..to`
    /// (may wrap); sides that pick the same are merged (left and right).
    pub spans: Vec<(f32, f32)>,
    pub ranges: Vec<Range>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Range {
    /// Meters, `to = None` for "and beyond".
    pub from: f32,
    pub to: Option<f32>,
    /// `(act, chance 0–1)`, most likely first.
    pub acts: Vec<(u32, f64)>,
    /// Chance that no act is picked.
    pub none: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ActNode {
    pub plan: Vec<Outcome>,
    pub cooldown: Vec<String>,
    /// AI memory the act sets, and the acts picked next because of it.
    pub sets: BTreeMap<i64, f64>,
    pub next: Vec<(u32, f64)>,
    /// Effects its attacks watch for: the Interrupt follow-ups in
    /// [`Tree::combos`].
    pub observes: Vec<i64>,
}

/// What follows when a watched effect appears, in one state, by distance.
#[derive(Clone, Debug, Serialize)]
pub struct Combo {
    /// The [`Tree::states`] and their phases it applies to (identical
    /// tables are merged).
    pub places: Vec<(usize, usize)>,
    pub effect: i64,
    pub sides: Vec<ComboSide>,
}

/// Where you are around the boss when it follows up.
#[derive(Clone, Debug, Serialize)]
pub struct ComboSide {
    /// As in [`Side::spans`].
    pub spans: Vec<(f32, f32)>,
    pub ranges: Vec<ComboRange>,
}

/// The effects the animations of `outcomes` start.
fn signalled(signals: &BTreeMap<u32, Vec<i64>>, outcomes: &[Outcome]) -> Vec<i64> {
    let steps = outcomes.iter().flat_map(|outcome| &outcome.steps);
    let effects = steps.filter_map(|step| signals.get(&step.animation()?));
    effects.flatten().copied().collect()
}

#[derive(Clone, Debug, Serialize)]
pub struct ComboRange {
    pub from: f32,
    pub to: Option<f32>,
    /// Weighted follow-ups (empty steps: nothing follows).
    pub outcomes: Vec<Outcome>,
}

impl ComboRange {
    pub fn label(&self) -> String {
        Range {
            from: self.from,
            to: self.to,
            acts: Vec::new(),
            none: 0.0,
        }
        .label()
    }
}

impl Side {
    pub fn label(&self) -> String {
        spans_label(&self.spans)
    }

    /// The angle spans as numbers, "315°–45°, 75°–285°".
    pub fn degrees(&self) -> String {
        spans_degrees(&self.spans)
    }
}

impl ComboSide {
    pub fn label(&self) -> String {
        spans_label(&self.spans)
    }

    pub fn degrees(&self) -> String {
        spans_degrees(&self.spans)
    }

    pub fn is_all_around(&self) -> bool {
        all_around(&self.spans)
    }
}

fn all_around(spans: &[(f32, f32)]) -> bool {
    spans.iter().any(|(from, to)| to - from >= 359.0)
}

fn spans_label(spans: &[(f32, f32)]) -> String {
    if all_around(spans) {
        return "Any angle".into();
    }
    let names: Vec<&str> = spans
        .iter()
        .map(|(from, to)| {
            let mid = (from + (to - from) / 2.0).rem_euclid(360.0);
            [
                "Front",
                "Front-right",
                "Right",
                "Behind-right",
                "Behind",
                "Behind-left",
                "Left",
                "Front-left",
            ][(((mid + 22.5) / 45.0) as usize) % 8]
        })
        .collect();
    let mut text = names.join(" or ");
    if let Some(first) = text.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    text
}

fn spans_degrees(spans: &[(f32, f32)]) -> String {
    if all_around(spans) {
        return "all around".into();
    }
    spans
        .iter()
        .map(|(a, b)| format!("{:.0}°–{:.0}°", a.rem_euclid(360.0), b.rem_euclid(360.0)))
        .collect::<Vec<_>>()
        .join(", ")
}

impl Range {
    pub fn label(&self) -> String {
        match self.to {
            Some(to) if self.from <= 0.0 => format!("distance < {}", crate::expr::num(to.into())),
            Some(to) => format!(
                "{} ≤ distance < {}",
                crate::expr::num(self.from.into()),
                crate::expr::num(to.into())
            ),
            None if self.from <= 0.0 => "Any distance".into(),
            None => format!("{} ≤ distance", crate::expr::num(self.from.into())),
        }
    }
}

impl Phase {
    pub fn label(&self) -> String {
        let pct = |v: f32| {
            let p = v * 100.0;
            if (p - p.round()).abs() < 0.05 {
                format!("{:.0}%", p.round())
            } else {
                format!("{p:.1}%")
            }
        };
        if self.hp_from >= 1.0 {
            "HP = 100%".into()
        } else if self.hp_from <= 0.0 && self.hp_to >= 1.0 {
            "Whole fight".into()
        } else if self.hp_to >= 1.0 {
            format!("HP > {}", pct(self.hp_from))
        } else if self.hp_from <= 0.0 {
            format!("HP ≤ {}", pct(self.hp_to))
        } else {
            format!("{} < HP ≤ {}", pct(self.hp_from), pct(self.hp_to))
        }
    }
}
