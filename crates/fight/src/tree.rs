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

mod opener;
mod plan;
mod specials;
mod survey;
mod sweep;
pub use plan::{Follow, Place, Plan};
pub use specials::{Cause, Special};
pub use sweep::same_ranges;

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
    /// The animations that start each effect, followed up on or not.
    pub starts: BTreeMap<i64, Vec<u32>>,
    /// Questions with an assumed answer that would change what it picks:
    /// change them in [`Situation::flags`].
    pub assumptions: BTreeMap<String, bool>,
    /// Moves that take over when one thing is different.
    pub specials: Vec<Special>,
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
    /// each animation starts. An opener that starts an effect is no fight of
    /// its own then.
    pub fn with_signals(mut self, animations: &BTreeMap<u32, Vec<i64>>) -> Self {
        for (animation, effects) in animations {
            for effect in effects {
                self.starts.entry(*effect).or_default().push(*animation);
            }
        }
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
        self.after_its_opener()
    }

    /// The effects with follow-ups that `animations` start.
    pub fn started_by(&self, animations: &[u32]) -> Vec<i64> {
        let started = animations.iter().filter_map(|id| self.signals.get(id));
        let mut effects: Vec<i64> = Vec::new();
        for effect in started.flatten() {
            if self.has_follow_ups(*effect) && !effects.contains(effect) {
                effects.push(*effect);
            }
        }
        effects
    }

    /// The effects that lead to what can follow `act`. An act often watches
    /// for the effects of its whole combo: those its own attacks start come
    /// first, the others only count when the animations tell nothing.
    pub fn follow_effects(&self, act: u32) -> Vec<i64> {
        let Some(node) = self.acts.get(&act) else {
            return Vec::new();
        };
        let steps = node.plan.iter().flat_map(|outcome| &outcome.steps);
        let animations: Vec<u32> = steps.filter_map(Step::animation).collect();
        let started = self.started_by(&animations);
        if !started.is_empty() {
            return started;
        }
        let mut observed = node.observes.clone();
        observed.retain(|effect| self.has_follow_ups(*effect));
        observed
    }

    fn has_follow_ups(&self, effect: i64) -> bool {
        self.combos.iter().any(|combo| combo.effect == effect)
    }

    /// What can follow any of `effects` with `hp` left, 0–1.
    pub fn follow_ups(&self, effects: &[i64], hp: f32) -> Vec<FollowUps<'_>> {
        let here = |(state, phase): &(usize, usize)| {
            let phase = self.states.get(*state)?.phases.get(*phase)?;
            phase.contains(hp).then_some(*state)
        };
        let of = |effect: &i64| {
            let effect = *effect;
            (self.combos.iter()).filter(move |combo| combo.effect == effect)
        };
        effects
            .iter()
            .flat_map(of)
            .map(|combo| FollowUps {
                states: combo.places.iter().filter_map(here).collect(),
                sides: &combo.sides,
            })
            .filter(|follow_ups| !follow_ups.states.is_empty())
            .collect()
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
    if *yes {
        text
    } else {
        crate::human::negated(&text)
    }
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

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Side {
    /// Angle spans, degrees clockwise from the boss's front, `from..to`
    /// (may wrap); sides that pick the same are merged (left and right).
    pub spans: Vec<(f32, f32)>,
    pub ranges: Vec<Range>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Range {
    /// Meters, `to = None` for "and beyond".
    pub from: f32,
    pub to: Option<f32>,
    /// `(act, chance 0–1)`, most likely first.
    pub acts: Vec<(u32, f64)>,
    /// Chance that no act is picked.
    pub none: f64,
    /// What it does then, where that is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idle: Option<Idle>,
}

/// What an enemy does while it doesn't attack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Idle {
    Waits,
    Turns,
    WalksAround,
    /// Towards you, without an attack at the end of it.
    WalksUp,
    Dodges,
}

impl Idle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Waits => "Waits",
            Self::Turns => "Turns to you",
            Self::WalksAround => "Walks around",
            Self::WalksUp => "Walks up to you",
            Self::Dodges => "Dodges",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ActNode {
    pub plan: Vec<Outcome>,
    /// What it starts with instead when you stand on another side, like a step
    /// that goes left or right.
    pub elsewhere: Vec<Outcome>,
    pub cooldown: Vec<String>,
    /// AI memory the act sets, and the acts picked next because of it.
    pub sets: BTreeMap<i64, f64>,
    pub next: Vec<(u32, f64)>,
    /// Effects its attacks watch for: the Interrupt follow-ups in
    /// [`Tree::combos`].
    pub observes: Vec<i64>,
}

/// What can follow an attack at some HP.
#[derive(Clone, Debug)]
pub struct FollowUps<'a> {
    /// The [`Tree::states`] it is like this in.
    pub states: Vec<usize>,
    pub sides: &'a [ComboSide],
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
    pub fn contains(&self, distance: f32) -> bool {
        distance >= self.from && self.to.is_none_or(|to| distance < to)
    }

    pub fn label(&self) -> String {
        Range {
            from: self.from,
            to: self.to,
            acts: Vec::new(),
            none: 0.0,
            idle: None,
        }
        .label()
    }
}

/// Whether `angle` is in one of the spans, which may wrap.
fn spans_contain(spans: &[(f32, f32)], angle: f32) -> bool {
    all_around(spans)
        || spans
            .iter()
            .any(|(from, to)| (angle - from).rem_euclid(360.0) < (to - from).rem_euclid(360.0))
}

impl Side {
    pub fn contains(&self, angle: f32) -> bool {
        spans_contain(&self.spans, angle)
    }

    pub fn is_all_around(&self) -> bool {
        all_around(&self.spans)
    }

    pub fn facts(&self) -> String {
        spans_facts(&self.spans)
    }

    pub fn label(&self) -> String {
        spans_label(&self.spans)
    }

    /// The angle spans as numbers, "315°–45°, 75°–285°".
    pub fn degrees(&self) -> String {
        spans_degrees(&self.spans)
    }
}

impl ComboSide {
    pub fn contains(&self, angle: f32) -> bool {
        spans_contain(&self.spans, angle)
    }

    pub fn facts(&self) -> String {
        spans_facts(&self.spans)
    }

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
    let side = |angle: f32| {
        [
            "Front",
            "Front-right",
            "Right",
            "Behind-right",
            "Behind",
            "Behind-left",
            "Left",
            "Front-left",
        ][(((angle.rem_euclid(360.0) + 22.5) / 45.0) as usize) % 8]
    };
    // Wider than half a circle: told by what is left out.
    if let [(from, to)] = spans
        && (to - from).rem_euclid(360.0) > 215.0
    {
        let missing = to + (from - to).rem_euclid(360.0) / 2.0;
        return format!("Not {}", side(missing).to_lowercase())
            .replace("Not front", "Not in front");
    }
    let names: Vec<&str> = (spans.iter())
        .map(|(from, to)| side(from + (to - from).rem_euclid(360.0) / 2.0))
        .collect();
    let mut text = names.join(" or ").to_lowercase();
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

/// The spans as the script's checks have them, one fact per line.
fn spans_facts(spans: &[(f32, f32)]) -> String {
    if all_around(spans) {
        return "Any angle".into();
    }
    let facts = spans.iter().map(|(from, to)| {
        let width = (to - from).rem_euclid(360.0);
        let start = (from + width / 2.0).round().rem_euclid(360.0);
        format!("Angle start: {start:.0}\nAngle width: {width:.0}")
    });
    facts.collect::<Vec<_>>().join("\nOR\n")
}

/// The same for a stretch of distance.
fn distance_facts(from: f32, to: Option<f32>) -> String {
    let meters = |distance: f32| crate::expr::num(distance.into());
    let min = (from > 0.0).then(|| format!("Min distance: {}", meters(from)));
    let max = to.map(|to| format!("Max distance: {}", meters(to)));
    let facts: Vec<String> = min.into_iter().chain(max).collect();
    match facts.is_empty() {
        true => "Any distance".into(),
        false => facts.join("\n"),
    }
}

/// A stretch of distance in words.
fn distance_label(from: f32, to: Option<f32>) -> String {
    let meters = |distance: f32| crate::expr::num(distance.into());
    match to {
        // Distances are to its body, and below 0 inside of it.
        Some(to) if to < 0.05 => "Touching it".into(),
        Some(to) if from <= 0.0 => format!("Under {} m", meters(to)),
        Some(to) => format!("{} to {} m", meters(from), meters(to)),
        None if from <= 0.0 => "Any distance".into(),
        None => format!("Over {} m", meters(from)),
    }
}

impl Range {
    pub fn contains(&self, distance: f32) -> bool {
        distance >= self.from && self.to.is_none_or(|to| distance < to)
    }

    pub fn label(&self) -> String {
        distance_label(self.from, self.to)
    }
}

impl ComboRange {
    /// "Min distance: 3" and "Max distance: 5", a line each.
    pub fn facts(&self) -> String {
        distance_facts(self.from, self.to)
    }
}

impl Place {
    pub fn label(&self) -> String {
        match self {
            Self::Side(side) => side.label(),
            Self::Distance { from, to } => distance_label(*from, *to),
        }
    }

    /// What is asked about, and the numbers that make it so, a line each:
    /// "Angle start: 0", "Angle width: 120".
    pub fn facts(&self) -> String {
        match self {
            Self::Side(side) => side.facts(),
            Self::Distance { from, to } => distance_facts(*from, *to),
        }
    }
}

impl Phase {
    /// Whether it is in this phase with `hp` left, 0–1.
    pub fn contains(&self, hp: f32) -> bool {
        if self.hp_from >= 1.0 {
            return hp >= 1.0;
        }
        (hp > self.hp_from || self.hp_from <= 0.0) && hp <= self.hp_to
    }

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
            "Full HP".into()
        } else if self.hp_from <= 0.0 && self.hp_to >= 1.0 {
            "Whole fight".into()
        } else if self.hp_to >= 1.0 {
            format!("Above {} HP", pct(self.hp_from))
        } else if self.hp_from <= 0.0 {
            format!("Below {} HP", pct(self.hp_to))
        } else {
            format!("{} to {} HP", pct(self.hp_from), pct(self.hp_to))
        }
    }
}
