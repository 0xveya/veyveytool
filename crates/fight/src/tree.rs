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
use crate::Outcome;
use serde::Serialize;
use std::collections::BTreeMap;

mod survey;
mod sweep;

#[derive(Clone, Debug, Serialize)]
pub struct Tree {
    /// Usually one state; several when what it does hinges on a state the
    /// overview cannot know (a special effect on itself, …).
    pub states: Vec<State>,
    /// An act it opens the fight with (picked first, then never again).
    pub opener: Option<u32>,
    /// Interrupt follow-ups (combos) per state and watched effect.
    pub combos: Vec<Combo>,
    /// Queries answered with a default (timers, special effects): toggle
    /// them in [`Situation::flags`].
    pub assumptions: Vec<String>,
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
    /// The query (as in [`Situation::flags`]) and its answer, `None` for
    /// "always".
    pub when: Option<(String, bool)>,
    pub phases: Vec<Phase>,
}

impl State {
    pub fn label(&self) -> String {
        match &self.when {
            None => "Otherwise".into(),
            Some((key, on)) => {
                let text = crate::human::query(&crate::expr::expr(&format!("ai:{key}")))
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| key.clone());
                if *on {
                    format!("When {text}")
                } else {
                    format!("When not: {text}")
                }
            }
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Phase {
    /// HP range, 0–1: above `hp_from`, up to and including `hp_to` (the
    /// lowest phase starts at 0).
    pub hp_from: f32,
    pub hp_to: f32,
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
    /// The [`Tree::states`] it applies to (identical tables are merged).
    pub states: Vec<usize>,
    pub effect: i64,
    pub ranges: Vec<ComboRange>,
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
        if self.spans.iter().any(|(from, to)| to - from >= 359.0) {
            return "Any angle".into();
        }
        let names: Vec<&str> = self
            .spans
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

    /// The angle spans as numbers, "315°–45°, 75°–285°".
    pub fn degrees(&self) -> String {
        if self.spans.iter().any(|(from, to)| to - from >= 359.0) {
            return "all around".into();
        }
        self.spans
            .iter()
            .map(|(a, b)| format!("{:.0}°–{:.0}°", a.rem_euclid(360.0), b.rem_euclid(360.0)))
            .collect::<Vec<_>>()
            .join(", ")
    }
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
