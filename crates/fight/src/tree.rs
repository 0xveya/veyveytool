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
use crate::{Fight, Outcome, Situation, Step};
use serde::Serialize;
use std::collections::BTreeMap;

/// Act odds rounded to whole percents, for merging.
type Picks = Vec<(u32, u32)>;

/// Whether two picks are the same to a player: at most 8% of the picks
/// move between acts (rounding wiggle from cooldowns and ranges).
fn close(a: &Picks, b: &Picks) -> bool {
    let mut moved = 0u32;
    for (act, p) in a {
        let q = b.iter().find(|(x, _)| x == act).map_or(0, |(_, q)| *q);
        moved += p.abs_diff(q);
    }
    for (act, q) in b {
        if !a.iter().any(|(x, _)| x == act) {
            moved += q;
        }
    }
    moved <= 16
}

fn close_all(a: &[Picks], b: &[Picks]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| close(x, y))
}

#[derive(Clone, Debug, Serialize)]
pub struct Tree {
    /// Usually one state; several when what it does hinges on a state the
    /// overview cannot know (a special effect on itself, …).
    pub states: Vec<State>,
    /// An act it opens the fight with (picked first, then never again).
    pub opener: Option<u32>,
    /// What each act does, and what it leads to.
    pub acts: BTreeMap<u32, ActNode>,
    /// What it does after every act (spacing, steps).
    pub after: Vec<Outcome>,
    pub incomplete: bool,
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
    /// HP range, 0–1: `hp_from..hp_to` (the top phase includes 1).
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
}

impl Side {
    pub fn label(&self) -> String {
        if self.spans.iter().any(|(from, to)| to - from >= 359.0) {
            return "Anywhere around it".into();
        }
        let names: Vec<&str> = self
            .spans
            .iter()
            .map(|(from, to)| {
                let mid = (from + (to - from) / 2.0).rem_euclid(360.0);
                if to - from >= 90.0 {
                    match mid as i32 {
                        0..=44 | 316..=360 => "in front",
                        45..=134 => "on its right",
                        135..=225 => "behind it",
                        _ => "on its left",
                    }
                } else {
                    // Narrow sides: eight compass sectors.
                    [
                        "in front",
                        "front-right",
                        "on its right",
                        "back-right",
                        "behind it",
                        "back-left",
                        "on its left",
                        "front-left",
                    ][(((mid + 22.5) / 45.0) as usize) % 8]
                }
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
            Some(to) if self.from <= 0.0 => format!("closer than {to:.1} m"),
            Some(to) => format!("{:.1}–{to:.1} m", self.from),
            None if self.from <= 0.0 => "any distance".into(),
            None => format!("{:.1} m or farther", self.from),
        }
    }
}

impl Phase {
    pub fn label(&self) -> String {
        let pct = |v: f32| (v * 100.0).round();
        if self.hp_from <= 0.0 && self.hp_to >= 1.0 {
            "Whole fight".into()
        } else if self.hp_to >= 1.0 {
            format!("HP {:.0}% or more", pct(self.hp_from))
        } else if self.hp_from <= 0.0 {
            format!("HP below {:.0}%", pct(self.hp_to))
        } else {
            format!("HP {:.0}–{:.0}%", pct(self.hp_from), pct(self.hp_to))
        }
    }
}

const MAX_DIST: f32 = 20.0;

impl Fight {
    fn picks(&self, sit: &Situation) -> (Picks, f64, bool) {
        let odds = self.odds(sit);
        let picks = odds
            .acts
            .iter()
            .map(|a| (a.act, (a.chance * 100.0).round() as u32))
            .filter(|(_, c)| *c > 0)
            .collect();
        (picks, odds.none, odds.incomplete)
    }

    fn ranges(&self, sit: &Situation, step: f32) -> (Vec<Range>, Vec<Picks>, bool) {
        let mut out: Vec<Range> = Vec::new();
        let mut keys: Vec<Picks> = Vec::new();
        let mut incomplete = false;
        let mut d = 0.0;
        while d <= MAX_DIST + 1e-3 {
            let odds = self.odds(&Situation {
                distance: d,
                ..sit.clone()
            });
            incomplete |= odds.incomplete;
            let key: Picks = odds
                .acts
                .iter()
                .map(|a| (a.act, (a.chance * 100.0).round() as u32))
                .filter(|(_, c)| *c > 0)
                .collect();
            if keys.last().is_some_and(|k| close(k, &key)) {
                if let Some(last) = out.last_mut() {
                    last.to = Some(d + step);
                }
            } else {
                out.push(Range {
                    from: d,
                    to: Some(d + step),
                    acts: odds
                        .acts
                        .iter()
                        .filter(|a| a.chance >= 0.005)
                        .map(|a| (a.act, a.chance))
                        .collect(),
                    none: odds.none,
                });
                keys.push(key);
            }
            d += step;
        }
        if let Some(last) = out.last_mut() {
            last.to = None;
        }
        (out, keys, incomplete)
    }

    /// HP phases, sides and distance ranges for `base`; acts seen go into
    /// `seen` with a situation where they are picked.
    fn phases_of(
        &self,
        base: &Situation,
        seen: &mut BTreeMap<u32, Situation>,
        incomplete: &mut bool,
    ) -> Vec<Phase> {
        // Phases: HP steps whose picks differ at a few probe spots.
        let probes: Vec<(f32, f32)> = [1.0f32, 3.0, 6.0, 10.0, 15.0]
            .iter()
            .flat_map(|d| [0.0f32, 90.0, 180.0, 270.0].map(|a| (*d, a)))
            .collect();
        let mut phase_hps: Vec<(f32, f32, Vec<Picks>)> = Vec::new();
        for i in (1..=20).rev() {
            let hp = i as f32 * 0.05;
            let sig: Vec<Picks> = probes
                .iter()
                .map(|(d, a)| {
                    let (p, _, inc) = self.picks(&Situation {
                        distance: *d,
                        angle: *a,
                        hp,
                        ..base.clone()
                    });
                    *incomplete |= inc;
                    p
                })
                .collect();
            match phase_hps.last_mut() {
                Some(last) if close_all(&last.2, &sig) => last.0 = hp,
                _ => phase_hps.push((hp, hp, sig)),
            }
        }
        // (lowest HP sampled, highest HP sampled) -> HP ranges that meet.
        if let Some(last) = phase_hps.last_mut() {
            last.0 = 0.0;
        }
        let mut phases = Vec::new();
        for (index, (hp_from, probe, _)) in phase_hps.iter().enumerate() {
            let hp = *probe;
            let hp_to = if index == 0 {
                1.0
            } else {
                phase_hps[index - 1].0
            };
            // Sides: 30° steps with the same picks by distance.
            let angles: Vec<f32> = (0..12).map(|i| i as f32 * 30.0).collect();
            let sigs: Vec<Vec<Picks>> = angles
                .iter()
                .map(|a| {
                    let (_, keys, inc) = self.ranges(
                        &Situation {
                            angle: *a,
                            hp,
                            ..base.clone()
                        },
                        1.0,
                    );
                    *incomplete |= inc;
                    keys
                })
                .collect();
            // Group contiguous equal signatures around the circle.
            let n = angles.len();
            let start = (0..n).find(|i| !close_all(&sigs[*i], &sigs[(i + n - 1) % n]));
            let mut groups: Vec<(f32, f32, f32)> = Vec::new(); // from, to, probe angle
            match start {
                None => groups.push((0.0, 360.0, 0.0)),
                Some(s) => {
                    let mut i = s;
                    let mut from = s;
                    for _ in 0..n {
                        let j = (i + 1) % n;
                        if !close_all(&sigs[j], &sigs[from]) {
                            groups.push((
                                angles[from] - 15.0,
                                angles[from] - 15.0 + ((j + n - from) % n) as f32 * 30.0,
                                angles[from],
                            ));
                            from = j;
                        }
                        i = j;
                        if i == s {
                            break;
                        }
                    }
                }
            }
            // Front first.
            groups.sort_by_key(|(from, to, _)| {
                let mid = (from + (to - from) / 2.0).rem_euclid(360.0);
                ((mid + 45.0).rem_euclid(360.0) * 10.0) as i32
            });
            let mut sides = Vec::new();
            for (from, to, probe) in groups {
                let probe_angle = if to - from >= 359.0 {
                    0.0
                } else {
                    // The middle of the side, snapped to the probe grid.
                    let mid = from + (to - from) / 2.0;
                    let snapped = (mid / 30.0).round() * 30.0;
                    if snapped >= from && snapped <= to {
                        snapped.rem_euclid(360.0)
                    } else {
                        probe
                    }
                };
                let sit = Situation {
                    angle: probe_angle,
                    hp,
                    ..base.clone()
                };
                let (ranges, _, inc) = self.ranges(&sit, 0.5);
                *incomplete |= inc;
                for r in &ranges {
                    for (act, _) in &r.acts {
                        seen.entry(*act).or_insert_with(|| Situation {
                            distance: r.from + 0.25,
                            ..sit.clone()
                        });
                    }
                }
                let same = |a: &[Range], b: &[Range]| {
                    let picks = |r: &Range| -> Picks {
                        r.acts
                            .iter()
                            .map(|(a, c)| (*a, (c * 100.0).round() as u32))
                            .collect()
                    };
                    a.len() == b.len()
                        && a.iter().zip(b).all(|(x, y)| {
                            x.from == y.from && x.to == y.to && close(&picks(x), &picks(y))
                        })
                };
                match sides
                    .iter_mut()
                    .find(|s: &&mut Side| same(&s.ranges, &ranges))
                {
                    Some(side) => side.spans.push((from, to)),
                    None => sides.push(Side {
                        spans: vec![(from, to)],
                        ranges,
                    }),
                }
            }
            phases.push(Phase {
                hp_from: *hp_from,
                hp_to,
                sides,
            });
        }
        phases
    }

    /// Probe spots for phases and states: distance × angle.
    fn probes() -> Vec<(f32, f32)> {
        [1.0f32, 3.0, 6.0, 10.0, 15.0]
            .iter()
            .flat_map(|d| [0.0f32, 90.0, 180.0, 270.0].map(|a| (*d, a)))
            .collect()
    }

    /// The fight as a tree for `base` (memory and flags as given; HP,
    /// angle and distance are swept).
    ///
    /// When it would pick nothing but an opener, the tree is built for the
    /// memory the opener leaves. When it picks nothing at all with the
    /// default answers (phases kept as special effects on itself, like
    /// Radagon's), each answer that makes it pick becomes a state.
    pub fn tree(&self, base: &Situation) -> Tree {
        let mut incomplete = false;
        let mut seen: BTreeMap<u32, Situation> = BTreeMap::new();
        let mut base = base.clone();
        let mut phases = self.phases_of(&base, &mut seen, &mut incomplete);
        let only = |phases: &[Phase]| -> Vec<u32> {
            let mut acts: Vec<u32> = phases
                .iter()
                .flat_map(|p| &p.sides)
                .flat_map(|s| &s.ranges)
                .flat_map(|r| r.acts.iter().map(|(a, _)| *a))
                .collect();
            acts.sort_unstable();
            acts.dedup();
            acts
        };
        let mut opener = None;
        if let [act] = only(&phases)[..]
            && let Some(sit) = seen.get(&act).cloned()
        {
            let (sets, _) = self.follow_up(act, &sit);
            if !sets.is_empty() {
                opener = Some(act);
                base.numbers.extend(sets);
                phases = self.phases_of(&base, &mut seen, &mut incomplete);
            }
        }
        let mut states = Vec::new();
        if only(&phases).len() <= 1 {
            let mut keys: Vec<String> = Vec::new();
            for (d, a) in Self::probes() {
                let odds = self.odds(&Situation {
                    distance: d,
                    angle: a,
                    ..base.clone()
                });
                for k in odds.assumptions {
                    if !keys.contains(&k) && !base.flags.contains_key(&k) {
                        keys.push(k);
                    }
                }
            }
            for key in keys.into_iter().take(16) {
                let on = !key.starts_with("IsFinishTimer");
                let mut sit = base.clone();
                sit.flags.insert(key.clone(), on);
                let at = |sit: &Situation| -> Vec<Picks> {
                    Self::probes()
                        .iter()
                        .map(|(d, a)| {
                            self.picks(&Situation {
                                distance: *d,
                                angle: *a,
                                ..sit.clone()
                            })
                            .0
                        })
                        .collect()
                };
                let mine = at(&sit);
                // A state worth a branch picks something, and something else.
                if mine.iter().all(Vec::is_empty) || close_all(&mine, &at(&base)) {
                    continue;
                }
                let state = self.phases_of(&sit, &mut seen, &mut incomplete);
                states.push(State {
                    when: Some((key, on)),
                    phases: state,
                });
                if states.len() >= 8 {
                    break;
                }
            }
        }
        if states.is_empty() || !only(&phases).is_empty() {
            states.push(State { when: None, phases });
        }
        let after_sit = base.clone();
        let acts = seen
            .into_iter()
            .map(|(act, sit)| {
                let plan = self.plan(act, &sit);
                let odds = self.odds(&sit);
                let cooldown = odds
                    .acts
                    .iter()
                    .find(|a| a.act == act)
                    .map(|a| a.notes.clone())
                    .unwrap_or_default();
                let sets_memory = plan
                    .iter()
                    .chain(self.after_plan(&sit).iter())
                    .any(|o| o.steps.iter().any(|s| matches!(s, Step::SetFlag { .. })));
                let (sets, next) = if sets_memory {
                    let (sets, next) = self.follow_up(act, &sit);
                    let rounded = |o: &crate::Odds| -> Picks {
                        o.acts
                            .iter()
                            .map(|a| (a.act, (a.chance * 100.0).round() as u32))
                            .collect()
                    };
                    // Only worth showing when the memory changes the pick.
                    let next = if rounded(&next) == rounded(&odds) {
                        Vec::new()
                    } else {
                        next.acts.iter().map(|a| (a.act, a.chance)).collect()
                    };
                    (sets, next)
                } else {
                    Default::default()
                };
                (
                    act,
                    ActNode {
                        plan,
                        cooldown,
                        sets,
                        next,
                    },
                )
            })
            .collect();
        Tree {
            states,
            opener,
            acts,
            after: self.after_plan(&after_sit),
            incomplete,
        }
    }
}
