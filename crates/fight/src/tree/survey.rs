//! Builds the [`Tree`]: runs the fight over situations and keeps what differs.
use super::opener::own_effect;
use super::sweep::{ARC_STEP, Picks, Sweep, arcs, close, close_all, percent, same_ranges};
use super::{
    ActNode, Combo, ComboRange, ComboSide, First, Phase, Range, Side, Special, State, Tree,
};
use crate::{Fight, Odds, Outcome, Situation, Step};
use std::collections::BTreeMap;

const MAX_DIST: f32 = 20.0;
const MAX_COMBO_DIST: f32 = 15.0;

impl Fight {
    /// The fight as a tree for `base` (memory and flags as given; HP,
    /// angle and distance are swept).
    ///
    /// An act it is certain to do once, as an opener or when a phase
    /// begins, is told apart from what it does from then on. Each answer
    /// that reveals acts it never picks otherwise becomes a state.
    pub fn tree(&self, base: &Situation) -> Tree {
        let mut survey = Survey {
            fight: self,
            seen: BTreeMap::new(),
            incomplete: false,
        };
        let usual = survey.state(Vec::new(), base);
        let few = survey.seen.len() <= 1;
        let others = survey.states(&usual, few);
        let picks_something = |phase: &Phase| {
            let mut ranges = phase.sides.iter().flat_map(|side| &side.ranges);
            !phase.first.is_empty() || ranges.any(|range| !range.acts.is_empty())
        };
        let show = others.is_empty() || usual.0.phases.iter().any(picks_something);
        let (states, situations): (Vec<State>, Vec<Vec<Situation>>) =
            show.then_some(usual).into_iter().chain(others).unzip();
        let acts: BTreeMap<u32, ActNode> = survey
            .seen
            .iter()
            .map(|(act, sit)| (*act, self.act_node(*act, sit)))
            .collect();
        let watches = self.watches(&situations);
        let assumptions = self.open_questions(&states, &situations);
        Tree {
            specials: self.special_cases(&assumptions, &states, &situations),
            combos: self.combos(&acts, &watches, &situations),
            watches,
            signals: BTreeMap::new(),
            starts: BTreeMap::new(),
            assumptions,
            acts,
            after: self.after_plan(base),
            incomplete: survey.incomplete,
            states,
        }
    }

    /// Its special cases, without those the phases already begin with.
    fn special_cases(
        &self,
        assumptions: &BTreeMap<String, bool>,
        states: &[State],
        situations: &[Vec<Situation>],
    ) -> Vec<Special> {
        let phases = states.iter().flat_map(|state| &state.phases);
        let first: Vec<u32> = phases
            .flat_map(|phase| &phase.first)
            .filter_map(|first| first.act)
            .collect();
        let mut specials = self.specials(assumptions, situations);
        specials.retain(|special| special.acts.iter().any(|(act, _)| !first.contains(act)));
        specials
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
        let (sets, next) = self.follow_up(act, sit);
        let (sets, next) = if !sets.is_empty() {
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
            elsewhere: self.elsewhere(act, sit, &plan),
            plan,
            cooldown,
            sets,
            next,
        }
    }

    /// What `act` starts with on the sides where it doesn't start like `plan`.
    fn elsewhere(&self, act: u32, sit: &Situation, plan: &[Outcome]) -> Vec<Outcome> {
        let start = |outcome: &Outcome| outcome.steps.iter().find_map(Step::animation);
        let mut known: Vec<u32> = plan.iter().filter_map(start).collect();
        let mut out = Vec::new();
        for angle in [45., 135., 225., 315.] {
            let there = Situation {
                angle,
                ..sit.clone()
            };
            for outcome in self.plan(act, &there) {
                if let Some(first) = start(&outcome)
                    && !known.contains(&first)
                {
                    known.push(first);
                    out.push(outcome);
                }
            }
        }
        out
    }

    /// Effects `Activate` watches for, whatever it picks then.
    fn watches(&self, situations: &[Vec<Situation>]) -> Vec<i64> {
        let mut out = Vec::new();
        for (_, sit) in places(situations) {
            for step in self.run_activate(sit).paths.iter().flat_map(|p| &p.steps) {
                if let Step::Observe(effect) = step
                    && !out.contains(effect)
                {
                    out.push(*effect);
                }
            }
        }
        out
    }

    /// Combo follow-ups: every watched effect, chained, in every phase.
    fn combos(
        &self,
        acts: &BTreeMap<u32, ActNode>,
        watches: &[i64],
        situations: &[Vec<Situation>],
    ) -> Vec<Combo> {
        let mut combos: Vec<Combo> = Vec::new();
        for (place, sit) in places(situations) {
            let own = acts.values().flat_map(|n| &n.observes);
            let mut queue: Vec<i64> = own.chain(watches).copied().collect();
            let mut done: Vec<i64> = Vec::new();
            while let Some(effect) = queue.pop() {
                if done.contains(&effect) || done.len() > 60 {
                    continue;
                }
                done.push(effect);
                let sides = self.combo_sides(effect, sit);
                let outcomes = |sides: &[ComboSide]| -> Vec<Outcome> {
                    let ranges = sides.iter().flat_map(|side| &side.ranges);
                    ranges.flat_map(|range| range.outcomes.clone()).collect()
                };
                let outcomes = outcomes(&sides);
                queue.extend(observed(&outcomes));
                let does_something = outcomes
                    .iter()
                    .any(|o| o.steps.iter().any(|step| !step.is_bookkeeping()));
                if !does_something {
                    continue;
                }
                match combos
                    .iter_mut()
                    .find(|c| c.effect == effect && same_combo(&c.sides, &sides))
                {
                    Some(c) => c.places.push(place),
                    None => combos.push(Combo {
                        places: vec![place],
                        effect,
                        sides,
                    }),
                }
            }
        }
        combos
    }

    /// The follow-ups of `effect` by where you are around it.
    fn combo_sides(&self, effect: i64, sit: &Situation) -> Vec<ComboSide> {
        let at = |angle: f32| Situation {
            angle,
            ..sit.clone()
        };
        let around: Vec<Vec<FollowUps>> = (0..12)
            .map(|i| {
                let ranges = self.combo_ranges(effect, &at(i as f32 * ARC_STEP), false);
                ranges
                    .iter()
                    .map(|range| follow_ups(&range.outcomes))
                    .collect()
            })
            .collect();
        let mut sides: Vec<ComboSide> = Vec::new();
        for arc in arcs(&around, |a, b| a == b) {
            let ranges = self.combo_ranges(effect, &at(arc.direction()), true);
            let span = (arc.from, arc.to);
            match sides
                .iter_mut()
                .find(|side| same_combo_ranges(&side.ranges, &ranges))
            {
                Some(side) => side.spans.push(span),
                None => sides.push(ComboSide {
                    spans: vec![span],
                    ranges,
                }),
            }
        }
        sides
    }

    fn combo_ranges(&self, effect: i64, sit: &Situation, exact: bool) -> Vec<ComboRange> {
        let sweep = Sweep {
            end: MAX_COMBO_DIST,
            step: if exact { 0.5 } else { 1.5 },
            exact,
        };
        let sample = |distance: f32| {
            let outcomes = self.combo(
                effect,
                &Situation {
                    distance,
                    ..sit.clone()
                },
            );
            (follow_ups(&outcomes), outcomes)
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
    fn open_questions(
        &self,
        states: &[State],
        situations: &[Vec<Situation>],
    ) -> BTreeMap<String, bool> {
        let is_state = |query: &String| {
            states
                .iter()
                .any(|s| s.when.iter().any(|(key, _)| key == query))
        };
        let mut out = BTreeMap::new();
        for spot in places(situations).flat_map(|(_, sit)| spots(sit)) {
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
    /// At its highest step, with what earlier phases left behind.
    sit: Situation,
    first: Vec<First>,
    picks: Vec<Picks>,
}

/// Rounds an act may take until it remembers that it is done.
const MAX_ROUNDS: usize = 3;
/// Answers looked at together, and how many sets of them in all.
const MAX_ANSWERS: usize = 3;
const MAX_TRIED: usize = 200;
const MAX_STATES: usize = 8;

/// A state and the situation each of its phases was surveyed in.
type Surveyed = (State, Vec<Situation>);

impl Survey<'_> {
    /// HP phases, sides and distance ranges for `base`.
    fn state(&mut self, when: Vec<(String, bool)>, base: &Situation) -> Surveyed {
        let mut base = base.clone();
        base.flags.extend(when.iter().cloned());
        let bands = self.hp_bands(&base);
        let cuts = self.hp_cuts(&bands);
        let phases = bands
            .iter()
            .enumerate()
            .map(|(index, band)| Phase {
                hp_from: cuts.get(index).copied().unwrap_or(0.0),
                hp_to: if index == 0 { 1.0 } else { cuts[index - 1] },
                first: band.first.clone(),
                sides: self.sides(&band.sit),
            })
            .collect();
        let situations = bands.into_iter().map(|band| band.sit).collect();
        (State { when, phases }, situations)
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
        let mut sit = base.clone();
        for i in (1..=20).rev() {
            sit.hp = i as f32 * 0.05;
            let mut picks = self.picks_at_hp(&sit, sit.hp);
            if let Some(last) = bands.last_mut()
                && close_all(&last.picks, &picks)
            {
                last.lowest = sit.hp;
                continue;
            }
            let mut first = Vec::new();
            if let Some((acts, after)) = self.once(&sit, &picks, bands.last()) {
                sit = after;
                first = acts;
                picks = self.picks_at_hp(&sit, sit.hp);
            }
            bands.push(HpBand {
                lowest: sit.hp,
                sit: sit.clone(),
                first,
                picks,
            });
        }
        bands
    }

    /// What it does once at `sit`, where it always picks the same act, and
    /// the situation that leaves behind: the AI memory it writes or, when a
    /// phase begins after `before`, a special effect on itself.
    fn once(
        &mut self,
        sit: &Situation,
        picks: &[Picks],
        before: Option<&HpBand>,
    ) -> Option<(Vec<First>, Situation)> {
        let mut sit = sit.clone();
        let mut first: Vec<First> = Vec::new();
        let mut act = only_act(picks);
        if act.is_none() {
            // It may attack without picking an act for it.
            let steps = self.fight.without_act(&sit);
            if steps.is_empty() || !picks.iter().all(Vec::is_empty) {
                return None;
            }
            let (until, after, next) = self.changes(None, &sit, before?)?;
            first.push(First {
                act: None,
                steps,
                until: Some(until),
            });
            sit = after;
            act = only_act(&next);
        }
        // An opener and the acts it leads to, until they come around again.
        // One effect may end what just began, not all that follows.
        while let Some(current) = act
            && first.iter().all(|done| done.act != Some(current))
        {
            let step = match self.remembers(current, &sit) {
                Some((after, next)) => Some((None, after, next)),
                None => before
                    .filter(|_| first.iter().all(|done| done.until.is_none()))
                    .and_then(|before| self.changes(Some(current), &sit, before))
                    .map(|(until, after, next)| (Some(until), after, next)),
            };
            let Some((until, after, next)) = step else {
                break;
            };
            self.seen.entry(current).or_insert_with(|| sit.clone());
            first.push(First {
                act: Some(current),
                steps: Vec::new(),
                until,
            });
            sit = after;
            act = only_act(&next);
        }
        (!first.is_empty()).then_some((first, sit))
    }

    /// `sit` once `act` has written down that it is done.
    fn remembers(&mut self, act: u32, sit: &Situation) -> Option<(Situation, Vec<Picks>)> {
        let mut sit = sit.clone();
        for _ in 0..MAX_ROUNDS {
            let (memory, _) = self.fight.follow_up(act, &sit);
            if memory
                .iter()
                .all(|(index, value)| sit.numbers.get(index) == Some(value))
            {
                return None;
            }
            sit.numbers.extend(memory);
            let picks = self.picks_at_hp(&sit, sit.hp);
            if only_act(&picks) != Some(act) && !picks.iter().all(Vec::is_empty) {
                return Some((sit, picks));
            }
        }
        None
    }

    /// The special effect on itself that ends `act`: the one after which it
    /// picks from the most acts. The fight goes on, so some of them are from
    /// `before`; else the effect belongs to another form of the boss.
    fn changes(
        &mut self,
        act: Option<u32>,
        sit: &Situation,
        before: &HpBand,
    ) -> Option<((String, bool), Situation, Vec<Picks>)> {
        let mut best: Option<((String, bool), Situation, Vec<Picks>)> = None;
        let known = acts_in(&before.picks);
        for (question, answer) in self.questions(std::slice::from_ref(sit)) {
            if answer || !question.starts_with("HasSpecialEffectId(TARGET_SELF") {
                continue;
            }
            let mut after = sit.clone();
            after.flags.insert(question.clone(), true);
            let picks = self.picks_at_hp(&after, after.hp);
            let acts = acts_in(&picks);
            if !acts.iter().any(|act| known.contains(act)) {
                continue;
            }
            let count = acts.len();
            let most = best
                .as_ref()
                .map_or(0, |(_, _, picks)| acts_in(picks).len());
            if count > most && (act.is_none() || only_act(&picks) != act) {
                best = Some(((question, true), after, picks));
            }
        }
        best
    }

    /// Every question asked at `situations`, with the answer taken.
    fn questions(&self, situations: &[Situation]) -> BTreeMap<String, bool> {
        let mut out = BTreeMap::new();
        for spot in situations.iter().flat_map(spots) {
            out.extend(self.fight.odds(&spot).assumptions);
        }
        out
    }

    /// The exact HP where each change happens, by bisection between the
    /// samples (scripts compare `GetHpRate() <= 0.7`: the change point
    /// belongs to the lower phase).
    fn hp_cuts(&mut self, bands: &[HpBand]) -> Vec<f32> {
        bands
            .windows(2)
            .map(|pair| {
                let (upper, lower) = (&pair[0], &pair[1]);
                let (mut lo, mut hi) = (lower.sit.hp, upper.lowest);
                for _ in 0..12 {
                    let mid = (lo + hi) / 2.0;
                    if close_all(&self.picks_at_hp(&upper.sit, mid), &upper.picks) {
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
                    idle: None,
                };
                (range, band.key)
            })
            .unzip()
    }

    /// The answers that reveal acts not seen yet, the most revealing first.
    /// With `few` acts in the `usual` fight, any difference counts.
    fn states(&mut self, usual: &Surveyed, few: bool) -> Vec<Surveyed> {
        let (usual, situations) = usual;
        let known = self.questions(situations);
        let given = |question: &String| situations[0].flags.contains_key(question);
        let mut level: Vec<Vec<(String, bool)>> = known
            .iter()
            .filter(|(question, _)| !given(question))
            .map(|(question, answer)| vec![(question.clone(), !answer)])
            .collect();
        let mut shown = vec![self.picks_with(situations, &[]).0];
        let usual_acts = acts_in(&shown[0]).len().max(1);
        let (mut out, mut left, mut tried) = (Vec::new(), Vec::new(), 0);
        for _ in 0..MAX_ANSWERS {
            let (mut found, mut deeper) = (Vec::new(), Vec::new());
            for when in std::mem::take(&mut level) {
                tried += 1;
                if tried > MAX_TRIED {
                    break;
                }
                let (picks, asked) = self.picks_with(situations, &when);
                // Some questions only come up after another answer, and a
                // different fight may answer all of them differently.
                let differs = !acts_in(&picks).iter().all(|a| self.seen.contains_key(a));
                for (question, answer) in asked {
                    if (differs || !known.contains_key(&question))
                        && !given(&question)
                        && !when.iter().any(|(q, _)| *q == question)
                    {
                        let mut both = when.clone();
                        both.push((question, !answer));
                        deeper.push(both);
                    }
                }
                found.push((when, picks));
            }
            while out.len() < MAX_STATES {
                let new = |acts: &[u32], seen: &BTreeMap<u32, Situation>| {
                    acts.iter().filter(|act| !seen.contains_key(act)).count()
                };
                let Some(best) = (0..found.len()).max_by_key(|&i| {
                    let acts = acts_in(&found[i].1);
                    (new(&acts, &self.seen), std::cmp::Reverse(i))
                }) else {
                    break;
                };
                let acts = acts_in(&found[best].1);
                let reveals = new(&acts, &self.seen) > 0;
                if !reveals && !few {
                    break;
                }
                let (when, picks) = found.remove(best);
                let differs = few && out.is_empty() && !acts.is_empty();
                if !reveals && !(differs && !shown.iter().any(|s| close_all(s, &picks))) {
                    continue;
                }
                shown.push(picks);
                out.push(self.other_state(when, usual, &situations[0]));
            }
            left.extend(found);
            level = deeper;
        }
        // An effect it gets early on can stand for most of the fight, even if
        // a later part has all of its acts as well.
        let mut early = Vec::new();
        for (when, picks) in left {
            let is_effect = matches!(&when[..], [(question, true)]
                if own_effect(question).is_some());
            if is_effect
                && out.len() + early.len() < MAX_STATES
                && acts_in(&picks).len() >= 2 * usual_acts
                && !shown.iter().any(|shown| close_all(shown, &picks))
            {
                shown.push(picks);
                early.push(self.other_state(when, usual, &situations[0]));
            }
        }
        early.append(&mut out);
        early
    }

    /// The state for the answers `when`, without the phases that `usual`
    /// has as well.
    fn other_state(
        &mut self,
        when: Vec<(String, bool)>,
        usual: &State,
        base: &Situation,
    ) -> Surveyed {
        let base = Situation {
            hp: 1.0,
            ..base.clone()
        };
        let (mut state, mut situations) = self.state(when, &base);
        let is_usual = |phase: &Phase| usual.phases.iter().any(|other| same_phase(phase, other));
        if !state.phases.iter().all(is_usual) {
            let mut keep = state.phases.iter().map(|phase| !is_usual(phase));
            situations.retain(|_| keep.next().unwrap_or(true));
            state.phases.retain(|phase| !is_usual(phase));
        }
        (state, situations)
    }

    /// Its picks at every spot of `situations` with the answers `when`, and
    /// the questions that came up.
    fn picks_with(
        &self,
        situations: &[Situation],
        when: &[(String, bool)],
    ) -> (Vec<Picks>, BTreeMap<String, bool>) {
        let (mut all, mut asked) = (Vec::new(), BTreeMap::new());
        for mut spot in situations.iter().flat_map(spots) {
            spot.flags.extend(when.iter().cloned());
            let odds = self.fight.odds(&spot);
            all.push(picks(&odds));
            asked.extend(odds.assumptions);
        }
        (all, asked)
    }
}

/// Every phase's situation and its place in [`Tree::states`].
pub(super) fn places(
    situations: &[Vec<Situation>],
) -> impl Iterator<Item = ((usize, usize), &Situation)> {
    situations.iter().enumerate().flat_map(|(state, phases)| {
        let place = move |(phase, sit)| ((state, phase), sit);
        phases.iter().enumerate().map(place)
    })
}

fn same_phase(a: &Phase, b: &Phase) -> bool {
    (a.hp_from, a.hp_to) == (b.hp_from, b.hp_to)
        && a.first == b.first
        && a.sides.len() == b.sides.len()
        && a.sides
            .iter()
            .zip(&b.sides)
            .all(|(x, y)| x.spans == y.spans && same_ranges(&x.ranges, &y.ranges))
}

fn picks(odds: &Odds) -> Picks {
    odds.acts
        .iter()
        .map(|a| (a.act, percent(a.chance)))
        .filter(|(_, c)| *c > 0)
        .collect()
}

/// `sit` at the places phases and states are compared by.
pub(super) fn spots(sit: &Situation) -> impl Iterator<Item = Situation> + '_ {
    [1.0f32, 3.0, 6.0, 10.0, 15.0]
        .into_iter()
        .flat_map(|distance| [0.0f32, 90.0, 180.0, 270.0].map(|angle| (distance, angle)))
        .map(|(distance, angle)| Situation {
            distance,
            angle,
            ..sit.clone()
        })
}

fn acts_in(picks: &[Picks]) -> Vec<u32> {
    let mut acts: Vec<u32> = picks.iter().flatten().map(|(act, _)| *act).collect();
    acts.sort_unstable();
    acts.dedup();
    acts
}

/// The act it is certain to pick, wherever you are.
fn only_act(picks: &[Picks]) -> Option<u32> {
    match acts_in(picks)[..] {
        [act] if picks.iter().all(|spot| !spot.is_empty()) => Some(act),
        _ => None,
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

/// What follows and how often, for comparing: the steps a player sees and
/// whole percents.
type FollowUps = Vec<(Vec<Step>, u32)>;

fn follow_ups(outcomes: &[Outcome]) -> FollowUps {
    outcomes
        .iter()
        .map(|o| {
            let seen = o.steps.iter().filter(|step| !step.is_bookkeeping());
            (seen.cloned().collect(), percent(o.chance))
        })
        .collect()
}

fn same_combo(a: &[ComboSide], b: &[ComboSide]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.spans == y.spans && same_combo_ranges(&x.ranges, &y.ranges))
}

fn same_combo_ranges(a: &[ComboRange], b: &[ComboRange]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            (x.from, x.to) == (y.from, y.to) && follow_ups(&x.outcomes) == follow_ups(&y.outcomes)
        })
}

#[cfg(test)]
pub(super) mod tests;
