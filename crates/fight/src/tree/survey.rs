//! Builds the [`Tree`]: runs the fight over situations and keeps what differs.
use super::sweep::{ARC_STEP, Picks, Sweep, arcs, close, close_all, percent, same_ranges};
use super::{ActNode, Combo, ComboRange, Phase, Range, Side, State, Tree};
use crate::{Fight, Odds, Outcome, Situation, Step};
use std::collections::BTreeMap;

const MAX_DIST: f32 = 20.0;
const MAX_COMBO_DIST: f32 = 15.0;

impl Fight {
    /// The fight as a tree for `base` (memory and flags as given; HP,
    /// angle and distance are swept).
    ///
    /// When it would pick nothing but an opener, the tree is built for the
    /// memory the opener leaves. When it picks nothing at all with the
    /// default answers (phases kept as special effects on itself, like
    /// Radagon's), each answer that makes it pick becomes a state.
    pub fn tree(&self, base: &Situation) -> Tree {
        let mut base = base.clone();
        let mut survey = Survey {
            fight: self,
            seen: BTreeMap::new(),
            incomplete: false,
        };
        let mut phases = survey.phases(&base);
        let mut opener = None;
        if let Some((act, memory)) = survey.opener(&phases) {
            opener = Some(act);
            base.numbers.extend(memory);
            phases = survey.phases(&base);
        }
        let (mut states, mut situations) = (Vec::new(), Vec::new());
        if acts_in(&phases).len() <= 1 {
            (states, situations) = survey.states(&base).into_iter().unzip();
        }
        if states.is_empty() || !acts_in(&phases).is_empty() {
            states.push(State { when: None, phases });
            situations.push(base.clone());
        }
        let acts: BTreeMap<u32, ActNode> = survey
            .seen
            .into_iter()
            .map(|(act, sit)| (act, self.act_node(act, &sit)))
            .collect();
        Tree {
            opener,
            combos: self.combos(&acts, &situations),
            assumptions: self.open_questions(&states, &situations),
            states,
            acts,
            after: self.after_plan(&base),
            incomplete: survey.incomplete,
        }
    }

    fn picks_at_spots(&self, sit: &Situation) -> Vec<Picks> {
        spots(sit).map(|s| picks(&self.odds(&s))).collect()
    }

    fn act_node(&self, act: u32, sit: &Situation) -> ActNode {
        let plan = self.plan(act, sit);
        let odds = self.odds(sit);
        let cooldown = odds
            .acts
            .iter()
            .find(|a| a.act == act)
            .map(|a| a.notes.clone())
            .unwrap_or_default();
        let sets_memory = plan
            .iter()
            .chain(self.after_plan(sit).iter())
            .any(|o| o.steps.iter().any(|s| matches!(s, Step::SetFlag { .. })));
        let (sets, next) = if sets_memory {
            let (sets, next) = self.follow_up(act, sit);
            let rounded =
                |o: &Odds| -> Picks { o.acts.iter().map(|a| (a.act, percent(a.chance))).collect() };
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
        ActNode {
            observes: observed(&plan),
            plan,
            cooldown,
            sets,
            next,
        }
    }

    /// Combo follow-ups: every watched effect, chained, in every state.
    fn combos(&self, acts: &BTreeMap<u32, ActNode>, situations: &[Situation]) -> Vec<Combo> {
        let mut combos: Vec<Combo> = Vec::new();
        for (state, sit) in situations.iter().enumerate() {
            let mut queue: Vec<i64> = acts.values().flat_map(|n| n.observes.clone()).collect();
            let mut done: Vec<i64> = Vec::new();
            while let Some(effect) = queue.pop() {
                if done.contains(&effect) || done.len() > 40 {
                    continue;
                }
                done.push(effect);
                let ranges = self.combo_ranges(effect, sit);
                for range in &ranges {
                    queue.extend(observed(&range.outcomes));
                }
                let plays_something = ranges
                    .iter()
                    .flat_map(|r| &r.outcomes)
                    .flat_map(|o| &o.steps)
                    .any(|s| s.animation().is_some());
                if !plays_something {
                    continue;
                }
                match combos
                    .iter_mut()
                    .find(|c| c.effect == effect && same_combo(&c.ranges, &ranges))
                {
                    Some(c) => c.states.push(state),
                    None => combos.push(Combo {
                        states: vec![state],
                        effect,
                        ranges,
                    }),
                }
            }
        }
        combos
    }

    fn combo_ranges(&self, effect: i64, sit: &Situation) -> Vec<ComboRange> {
        let sweep = Sweep {
            end: MAX_COMBO_DIST,
            step: 0.5,
            exact: true,
        };
        let sample = |distance: f32| {
            let outcomes = self.combo(
                effect,
                &Situation {
                    distance,
                    ..sit.clone()
                },
            );
            let key: Vec<(Vec<u32>, u32)> = outcomes
                .iter()
                .map(|o| {
                    let animations = o.steps.iter().filter_map(Step::animation);
                    (animations.collect(), percent(o.chance))
                })
                .collect();
            (key, outcomes)
        };
        sweep
            .bands(sample, |a, b| a == b, |_, _| {})
            .into_iter()
            .map(|band| ComboRange {
                from: band.from,
                to: band.to,
                outcomes: band.value,
            })
            .collect()
    }

    /// Questions whose other answer changes what it picks somewhere, for
    /// toggles: timers such as Radagon's flying attacks, special effects.
    fn open_questions(&self, states: &[State], situations: &[Situation]) -> BTreeMap<String, bool> {
        let is_state = |query: &String| {
            states
                .iter()
                .any(|s| s.when.as_ref().is_some_and(|(key, _)| key == query))
        };
        let mut out = BTreeMap::new();
        for spot in situations.iter().flat_map(spots) {
            let odds = self.odds(&spot);
            for (query, answer) in &odds.assumptions {
                if out.contains_key(query) || is_state(query) {
                    continue;
                }
                let mut other = spot.clone();
                other.flags.insert(query.clone(), !answer);
                if picks(&self.odds(&other)) != picks(&odds) {
                    out.insert(query.clone(), *answer);
                }
            }
        }
        out
    }
}

/// Sweeps HP, direction and distance, noting every act it comes across.
struct Survey<'f> {
    fight: &'f Fight,
    /// Acts picked anywhere, with a situation where they are.
    seen: BTreeMap<u32, Situation>,
    incomplete: bool,
}

/// Neighbouring HP steps that pick the same.
struct HpBand {
    lowest: f32,
    highest: f32,
    picks: Vec<Picks>,
}

impl Survey<'_> {
    /// HP phases, sides and distance ranges for `base`.
    fn phases(&mut self, base: &Situation) -> Vec<Phase> {
        let bands = self.hp_bands(base);
        let cuts = self.hp_cuts(base, &bands);
        bands
            .iter()
            .enumerate()
            .map(|(index, band)| Phase {
                hp_from: cuts.get(index).copied().unwrap_or(0.0),
                hp_to: if index == 0 { 1.0 } else { cuts[index - 1] },
                sides: self.sides(&Situation {
                    hp: band.highest,
                    ..base.clone()
                }),
            })
            .collect()
    }

    fn picks_at_hp(&mut self, base: &Situation, hp: f32) -> Vec<Picks> {
        let sit = Situation { hp, ..base.clone() };
        spots(&sit)
            .map(|spot| {
                let odds = self.fight.odds(&spot);
                self.incomplete |= odds.incomplete;
                picks(&odds)
            })
            .collect()
    }

    /// From full HP down, in 5% steps.
    fn hp_bands(&mut self, base: &Situation) -> Vec<HpBand> {
        let mut bands: Vec<HpBand> = Vec::new();
        for i in (1..=20).rev() {
            let hp = i as f32 * 0.05;
            let picks = self.picks_at_hp(base, hp);
            match bands.last_mut() {
                Some(last) if close_all(&last.picks, &picks) => last.lowest = hp,
                _ => bands.push(HpBand {
                    lowest: hp,
                    highest: hp,
                    picks,
                }),
            }
        }
        bands
    }

    /// The exact HP where each change happens, by bisection between the
    /// samples (scripts compare `GetHpRate() <= 0.7`: the change point
    /// belongs to the lower phase).
    fn hp_cuts(&mut self, base: &Situation, bands: &[HpBand]) -> Vec<f32> {
        bands
            .windows(2)
            .map(|pair| {
                let (upper, lower) = (&pair[0], &pair[1]);
                let (mut lo, mut hi) = (lower.highest, upper.lowest);
                for _ in 0..12 {
                    let mid = (lo + hi) / 2.0;
                    if close_all(&self.picks_at_hp(base, mid), &upper.picks) {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                (lo * 1000.0).round() / 1000.0
            })
            .collect()
    }

    /// Directions that pick the same by distance, merged (left and right).
    fn sides(&mut self, base: &Situation) -> Vec<Side> {
        let around: Vec<Vec<Picks>> = (0..12)
            .map(|i| {
                let sit = Situation {
                    angle: i as f32 * ARC_STEP,
                    ..base.clone()
                };
                self.ranges(&sit, 1.0).1
            })
            .collect();
        let mut sides: Vec<Side> = Vec::new();
        for arc in arcs(&around, |a, b| close_all(a, b)) {
            let sit = Situation {
                angle: arc.direction(),
                ..base.clone()
            };
            let (ranges, _) = self.ranges(&sit, 0.5);
            for r in &ranges {
                for (act, _) in &r.acts {
                    self.seen.entry(*act).or_insert_with(|| Situation {
                        distance: r.from + 0.25,
                        ..sit.clone()
                    });
                }
            }
            let span = (arc.from, arc.to);
            match sides
                .iter_mut()
                .find(|side| same_ranges(&side.ranges, &ranges))
            {
                Some(side) => side.spans.push(span),
                None => sides.push(Side {
                    spans: vec![span],
                    ranges,
                }),
            }
        }
        sides
    }

    /// Distance ranges and their rounded picks. Steps up to half a meter
    /// also find where exactly the pick changes (`< 3` and `<= 10` both
    /// read right).
    fn ranges(&mut self, sit: &Situation, step: f32) -> (Vec<Range>, Vec<Picks>) {
        let sweep = Sweep {
            end: MAX_DIST,
            step,
            exact: step <= 0.5,
        };
        let sample = |distance: f32| {
            let odds = self.fight.odds(&Situation {
                distance,
                ..sit.clone()
            });
            (picks(&odds), odds)
        };
        let bands = sweep.bands(sample, close, |last, next| {
            last.incomplete |= next.incomplete;
        });
        self.incomplete |= bands.iter().any(|band| band.value.incomplete);
        bands
            .into_iter()
            .map(|band| {
                let range = Range {
                    from: band.from,
                    to: band.to,
                    acts: band
                        .value
                        .acts
                        .iter()
                        .filter(|a| a.chance >= 0.005)
                        .map(|a| (a.act, a.chance))
                        .collect(),
                    none: band.value.none,
                };
                (range, band.key)
            })
            .unzip()
    }

    /// The only act it picks, if that leaves AI memory behind, and what it
    /// leaves.
    fn opener(&self, phases: &[Phase]) -> Option<(u32, BTreeMap<i64, f64>)> {
        let [act] = acts_in(phases)[..] else {
            return None;
        };
        let (memory, _) = self.fight.follow_up(act, self.seen.get(&act)?);
        (!memory.is_empty()).then_some((act, memory))
    }

    /// The answers to unknown queries that make it pick something it does
    /// not pick otherwise.
    fn states(&mut self, base: &Situation) -> Vec<(State, Situation)> {
        let mut queries: Vec<(String, bool)> = Vec::new();
        for spot in spots(base) {
            for (query, answer) in self.fight.odds(&spot).assumptions {
                if !queries.iter().any(|(known, _)| *known == query)
                    && !base.flags.contains_key(&query)
                {
                    queries.push((query, answer));
                }
            }
        }
        let usual = self.fight.picks_at_spots(base);
        let mut out = Vec::new();
        for (query, answer) in queries.into_iter().take(16) {
            let on = !answer;
            let mut sit = base.clone();
            sit.flags.insert(query.clone(), on);
            let picks = self.fight.picks_at_spots(&sit);
            if picks.iter().all(Vec::is_empty) || close_all(&picks, &usual) {
                continue;
            }
            let state = State {
                when: Some((query, on)),
                phases: self.phases(&sit),
            };
            out.push((state, sit));
            if out.len() >= 8 {
                break;
            }
        }
        out
    }
}

fn picks(odds: &Odds) -> Picks {
    odds.acts
        .iter()
        .map(|a| (a.act, percent(a.chance)))
        .filter(|(_, c)| *c > 0)
        .collect()
}

/// `sit` at the places phases and states are compared by.
fn spots(sit: &Situation) -> impl Iterator<Item = Situation> + '_ {
    [1.0f32, 3.0, 6.0, 10.0, 15.0]
        .into_iter()
        .flat_map(|distance| [0.0f32, 90.0, 180.0, 270.0].map(|angle| (distance, angle)))
        .map(|(distance, angle)| Situation {
            distance,
            angle,
            ..sit.clone()
        })
}

fn acts_in(phases: &[Phase]) -> Vec<u32> {
    let mut acts: Vec<u32> = phases
        .iter()
        .flat_map(|p| &p.sides)
        .flat_map(|s| &s.ranges)
        .flat_map(|r| r.acts.iter().map(|(a, _)| *a))
        .collect();
    acts.sort_unstable();
    acts.dedup();
    acts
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

fn same_combo(a: &[ComboRange], b: &[ComboRange]) -> bool {
    let same_outcomes = |a: &[Outcome], b: &[Outcome]| {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(p, q)| p.steps == q.steps && (p.chance - q.chance).abs() < 0.005)
    };
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.from == y.from && x.to == y.to && same_outcomes(&x.outcomes, &y.outcomes)
        })
}

#[cfg(test)]
mod tests;
