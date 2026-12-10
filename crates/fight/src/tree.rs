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

/// The point between `lo` (where `before` holds) and `hi` (where it does
/// not) where it stops holding, to a hundredth.
fn boundary(mut lo: f32, mut hi: f32, before: impl Fn(f32) -> bool) -> f32 {
    for _ in 0..10 {
        let mid = (lo + hi) / 2.0;
        if before(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    // `<= 10` holds at 10 itself: report 10, not 10.01.
    let r = (lo * 100.0).round() / 100.0;
    if (r - lo.round()).abs() < 0.02 {
        lo.round()
    } else {
        r
    }
}

fn observed(outcomes: &[Outcome]) -> Vec<i64> {
    let mut out = Vec::new();
    for o in outcomes {
        for s in &o.steps {
            if let Step::Observe(e) = s
                && !out.contains(e)
            {
                out.push(*e);
            }
        }
    }
    out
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
                // Where exactly the pick changes (`< 3` and `<= 10` both
                // read right), for the final, fine-grained ranges.
                let mut from = d;
                if step <= 0.5
                    && let Some(prev) = keys.last()
                {
                    let picks_at = |x: f32| -> Picks {
                        self.odds(&Situation {
                            distance: x,
                            ..sit.clone()
                        })
                        .acts
                        .iter()
                        .map(|a| (a.act, (a.chance * 100.0).round() as u32))
                        .filter(|(_, c)| *c > 0)
                        .collect()
                    };
                    from = boundary(d - step, d, |x| close(&picks_at(x), prev));
                    if let Some(last) = out.last_mut() {
                        last.to = Some(from);
                    }
                }
                out.push(Range {
                    from,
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
        let signature = |hp: f32, incomplete: &mut bool| -> Vec<Picks> {
            probes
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
                .collect()
        };
        // Groups of 5% HP steps that pick the same: (lowest, highest, picks).
        let mut groups: Vec<(f32, f32, Vec<Picks>)> = Vec::new();
        for i in (1..=20).rev() {
            let hp = i as f32 * 0.05;
            let sig = signature(hp, incomplete);
            match groups.last_mut() {
                Some(last) if close_all(&last.2, &sig) => last.0 = hp,
                _ => groups.push((hp, hp, sig)),
            }
        }
        // The exact HP where each change happens, by bisection between the
        // samples (scripts compare `GetHpRate() <= 0.7`: the change point
        // belongs to the lower phase).
        let mut cuts = Vec::new();
        for w in groups.windows(2) {
            let (upper, lower) = (&w[0], &w[1]);
            let (mut lo, mut hi) = (lower.1, upper.0);
            for _ in 0..12 {
                let mid = (lo + hi) / 2.0;
                if close_all(&signature(mid, incomplete), &upper.2) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            cuts.push((lo * 1000.0).round() / 1000.0);
        }
        let mut phases = Vec::new();
        for (index, (_, probe, _)) in groups.iter().enumerate() {
            let hp = *probe;
            let hp_to = if index == 0 { 1.0 } else { cuts[index - 1] };
            let hp_from = cuts.get(index).copied().unwrap_or(0.0);
            let hp_from = &hp_from;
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
        let mut state_sits: Vec<Situation> = Vec::new();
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
                state_sits.push(sit.clone());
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
            state_sits.push(base.clone());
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
                let observes = observed(&plan);
                (
                    act,
                    ActNode {
                        plan,
                        cooldown,
                        sets,
                        next,
                        observes,
                    },
                )
            })
            .collect::<BTreeMap<u32, ActNode>>();
        // Combo follow-ups: every watched effect, chained, in every state.
        let mut combos = Vec::new();
        for (index, sit) in state_sits.iter().enumerate() {
            let mut queue: Vec<i64> = acts.values().flat_map(|n| n.observes.clone()).collect();
            let mut done: Vec<i64> = Vec::new();
            while let Some(effect) = queue.pop() {
                if done.contains(&effect) || done.len() > 40 {
                    continue;
                }
                done.push(effect);
                let mut ranges: Vec<ComboRange> = Vec::new();
                let mut keys: Vec<Vec<(Vec<u32>, u32)>> = Vec::new();
                let mut d = 0.0f32;
                while d <= 15.0 + 1e-3 {
                    let outcomes = self.combo(
                        effect,
                        &Situation {
                            distance: d,
                            ..sit.clone()
                        },
                    );
                    let key: Vec<(Vec<u32>, u32)> = outcomes
                        .iter()
                        .map(|o| {
                            (
                                o.steps.iter().filter_map(Step::animation).collect(),
                                (o.chance * 100.0).round() as u32,
                            )
                        })
                        .collect();
                    if keys.last() == Some(&key) {
                        if let Some(last) = ranges.last_mut() {
                            last.to = Some(d + 0.5);
                        }
                    } else {
                        queue.extend(observed(&outcomes));
                        let mut from = d;
                        if let Some(prev) = keys.last() {
                            let key_at = |x: f32| -> Vec<(Vec<u32>, u32)> {
                                self.combo(
                                    effect,
                                    &Situation {
                                        distance: x,
                                        ..sit.clone()
                                    },
                                )
                                .iter()
                                .map(|o| {
                                    (
                                        o.steps.iter().filter_map(Step::animation).collect(),
                                        (o.chance * 100.0).round() as u32,
                                    )
                                })
                                .collect()
                            };
                            from = boundary(d - 0.5, d, |x| key_at(x) == *prev);
                            if let Some(last) = ranges.last_mut() {
                                last.to = Some(from);
                            }
                        }
                        ranges.push(ComboRange {
                            from,
                            to: Some(d + 0.5),
                            outcomes,
                        });
                        keys.push(key);
                    }
                    d += 0.5;
                }
                if let Some(last) = ranges.last_mut() {
                    last.to = None;
                }
                let any = ranges.iter().any(|r| {
                    r.outcomes
                        .iter()
                        .any(|o| o.steps.iter().any(|s| s.animation().is_some()))
                });
                let same = |a: &[ComboRange], b: &[ComboRange]| {
                    a.len() == b.len()
                        && a.iter().zip(b).all(|(x, y)| {
                            x.from == y.from
                                && x.to == y.to
                                && x.outcomes.len() == y.outcomes.len()
                                && x.outcomes.iter().zip(&y.outcomes).all(|(p, q)| {
                                    p.steps == q.steps && (p.chance - q.chance).abs() < 0.005
                                })
                        })
                };
                if any {
                    match combos
                        .iter_mut()
                        .find(|c: &&mut Combo| c.effect == effect && same(&c.ranges, &ranges))
                    {
                        Some(c) => c.states.push(index),
                        None => combos.push(Combo {
                            states: vec![index],
                            effect,
                            ranges,
                        }),
                    }
                }
            }
        }
        // Defaults the overview assumed (timers such as Radagon's flying
        // attacks), for toggles.
        let mut assumptions: Vec<String> = Vec::new();
        for sit in &state_sits {
            for (d, a) in Self::probes() {
                for k in self
                    .odds(&Situation {
                        distance: d,
                        angle: a,
                        ..sit.clone()
                    })
                    .assumptions
                {
                    if !assumptions.contains(&k)
                        && !states
                            .iter()
                            .any(|s| s.when.as_ref().is_some_and(|w| w.0 == k))
                        && k.starts_with("IsFinishTimer")
                    {
                        assumptions.push(k);
                    }
                }
            }
        }
        Tree {
            states,
            opener,
            combos,
            assumptions,
            acts,
            after: self.after_plan(&after_sit),
            incomplete,
        }
    }
}
