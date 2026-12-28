//! The fight against a Dark Souls II boss as the same tree the other games'
//! scripts give: which attacks it picks, and how often, by its HP, where you
//! stand around it and how far away.
//!
//! Its AI is an ezstate state machine: states ask for distances and random
//! rolls, and attacks are commands with the number of the attack. [`tree`]
//! plays the machine through for every situation it tells apart.
mod chart;
pub use chart::chart;
mod moves;
mod program;
mod run;
#[cfg(test)]
mod tests;

pub use moves::{DASH, Moves, hit_of, number};

use program::Program;
use rayon::prelude::*;
use run::{Limits, Path, Run, Spot, Turn, Until};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use veyveytool_esd::Esd;
use veyveytool_fight::{
    ActNode, First, Idle, Outcome, Phase, Range, Side, State, Step, Tree, same_ranges,
};

/// Degrees between the directions looked at. Scripts ask for multiples of it.
const ARC: f32 = 15.0;
const DIRECTIONS: usize = 24;
/// Scripts tell nothing apart further away.
const FAR: f64 = 40.0;
/// The most stances a boss has.
const STANCES: u8 = 4;
/// How many openers a mode may have.
const OPENERS: usize = 3;
/// Rarer picks are not worth a line.
const RARE: f64 = 0.004;
/// So many times more often than not it does nothing for a long time where it
/// is not said to attack.
const HARDLY: f64 = 10.;

/// Whether the machine has attacks to pick at all.
pub fn picks_attacks(esd: &Esd) -> bool {
    Program::new(esd).attacks()
}

/// The fight in `esd`, `None` when nothing in it attacks.
pub fn tree(esd: &Esd, moves: &Moves) -> Option<Tree> {
    let program = Program::new(esd);
    let mut survey = Survey::new(&program, moves);
    let (usual, been) = survey.fight()?;
    let mut others: Vec<(i64, Vec<Phase>)> = Vec::new();
    let rest: Vec<i64> = program
        .modes()
        .filter(|mode| !been.contains(mode))
        .collect();
    for (mode, phases, acts) in Survey::modes(&program, moves, rest) {
        survey.learn(acts);
        let known = |known: &Vec<Phase>| same_phases(known, &phases);
        let again = known(&usual) || others.iter().any(|(_, other)| known(other));
        if phases.iter().any(attacks) && !again {
            others.push((mode, phases));
        }
    }
    let (mut usual, mut begins) = (usual, been[0]);
    // What a boss does before its fight begins is not the usual.
    let most = (0..others.len()).max_by_key(|&at| variety(&others[at].1));
    if let Some((mode, phases)) = most.map(|at| &mut others[at])
        && variety(phases) > variety(&usual)
    {
        std::mem::swap(&mut usual, phases);
        std::mem::swap(&mut begins, mode);
        others.sort_by_key(|(mode, _)| *mode);
    }
    let when = |mode: i64| vec![(format!("IsInMode({mode})"), true)];
    let others = others.into_iter();
    let states = std::iter::once((Vec::new(), usual))
        .chain(others.map(|(mode, phases)| (when(mode), phases)));
    let states = states.map(|(when, phases)| State { when, phases });
    let states = states.collect();
    let node = |plan| ActNode {
        plan,
        elsewhere: Vec::new(),
        cooldown: Vec::new(),
        sets: BTreeMap::new(),
        next: Vec::new(),
        observes: Vec::new(),
    };
    let (plans, after) = survey.plans();
    let acts = plans.into_iter().map(|(act, plan)| (act, node(plan)));
    Some(Tree {
        states,
        acts: acts.collect(),
        after,
        ..Tree::default()
    })
}

/// Nothing, when it always goes straight on.
fn after(outcomes: Vec<Outcome>) -> Vec<Outcome> {
    let moves = outcomes.iter().any(|outcome| !outcome.steps.is_empty());
    if moves { shares(outcomes) } else { Vec::new() }
}

/// How likely each way through a mode is at `distance` in front, the attack
/// it leads to, and the groups and states it ends in: for finding out why a
/// boss does nothing.
pub fn ends(esd: &Esd, moves: &Moves, mode: i64, distance: f64) -> Vec<End> {
    let program = Program::new(esd);
    let Some(start) = Path::start(&program, mode) else {
        return Vec::new();
    };
    let spot = Spot {
        distance,
        angle: 7.5,
        hp: 100.,
    };
    let run = Run {
        program: &program,
        moves,
        mode,
        stance: 0.,
        spot,
        until: Until::Over,
        limits: RefCell::default(),
        next: Cell::default(),
        near: Cell::default(),
        facing: Cell::default(),
    };
    let ends = run.outcomes(start).into_iter();
    let ends = ends.map(|path| (path.chance, path.first, path.places()));
    ends.collect()
}

/// Its chance, its first attack and where it ended.
pub type End = (f64, Option<u32>, Vec<(i64, i64)>);

fn attacks(phase: &Phase) -> bool {
    let mut ranges = phase.sides.iter().flat_map(|side| &side.ranges);
    !phase.first.is_empty() || ranges.any(|range| !range.acts.is_empty())
}

/// How many attacks it picks from.
fn variety(phases: &[Phase]) -> usize {
    let ranges = (phases.iter())
        .flat_map(|phase| &phase.sides)
        .flat_map(|side| &side.ranges);
    let mut acts: Vec<u32> = ranges.flat_map(|range| &range.acts).map(|a| a.0).collect();
    acts.sort_unstable();
    acts.dedup();
    acts.len()
}

fn same_phases(a: &[Phase], b: &[Phase]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.hp_from == b.hp_from && a.first == b.first && same_sides(a, b))
}

fn same_sides(a: &Phase, b: &Phase) -> bool {
    a.sides.len() == b.sides.len()
        && (a.sides.iter().zip(&b.sides))
            .all(|(a, b)| a.spans == b.spans && same_ranges(&a.ranges, &b.ranges))
}

/// Where an attack was picked the most.
struct Seen<'a> {
    chance: f64,
    mode: i64,
    stance: f64,
    spot: Spot,
    start: Path<'a>,
}

/// A mode, its phases and its attacks.
type Known<'a> = (i64, Vec<Phase>, BTreeMap<u32, Seen<'a>>);

struct Survey<'a> {
    program: &'a Program,
    moves: &'a Moves,
    stance: f64,
    acts: BTreeMap<u32, Seen<'a>>,
}

/// What it picks in one situation.
#[derive(Default)]
struct Pick {
    acts: Vec<(u32, f64)>,
    none: f64,
    idle: Option<Idle>,
}

impl<'a> Survey<'a> {
    /// The fight from its first mode on, through those its HP leads to, with
    /// the modes that are part of it. `None` when it never attacks.
    fn fight(&mut self) -> Option<(Vec<Phase>, Vec<i64>)> {
        let mut mode = self.program.modes().next()?;
        let mut been = vec![mode];
        let mut out: Vec<Phase> = Vec::new();
        let mut hp = 100.;
        let mut openers: Vec<First> = Vec::new();
        loop {
            let mut limits = Limits::default();
            let mut first = Vec::new();
            while let Some((next, begins)) = self.leaves(mode, hp, &mut limits) {
                if been.contains(&next) || !self.program.groups.contains_key(&next) {
                    break;
                }
                first.extend(begins);
                been.push(next);
                mode = next;
                openers.clear();
            }
            self.stance = self.stance_of(mode, hp);
            let mut phase = self.phase(mode, hp, &mut limits);
            // What it did when the mode began is over.
            if openers != phase.first {
                openers.clone_from(&phase.first);
                first.append(&mut phase.first);
            }
            phase.first = first;
            let below = limits.hp.iter().copied().filter(|limit| *limit < hp);
            let next = below.fold(0., f64::max);
            phase.hp_from = (next / 100.) as f32;
            phase.hp_to = (hp / 100.) as f32;
            match out.last_mut() {
                Some(above) if phase.first.is_empty() && same_sides(above, &phase) => {
                    above.hp_from = phase.hp_from;
                }
                _ => out.push(phase),
            }
            if next <= 0. {
                break;
            }
            hp = next;
        }
        // Without a way from one to the next, the one with the most to it is
        // the usual fight.
        if variety(&out) == 0 {
            let modes = Self::modes(self.program, self.moves, self.program.modes().collect());
            let phases = modes.into_iter().map(|(mode, phases, acts)| {
                self.learn(acts);
                (mode, phases)
            });
            let most = (phases.collect::<Vec<_>>().into_iter())
                .filter(|(_, phases)| phases.iter().any(attacks))
                .max_by_key(|(mode, phases)| (variety(phases), std::cmp::Reverse(*mode)))?;
            return Some((most.1, vec![most.0]));
        }
        Some((out, been))
    }

    /// The mode it goes on to with this much HP, if it is likely to, and what
    /// it is certain to do first.
    fn leaves(&mut self, mode: i64, hp: f64, limits: &mut Limits) -> Option<(i64, Vec<First>)> {
        let spot = Spot {
            distance: 3.,
            angle: 7.5,
            hp: hp - 0.01,
        };
        let run = self.run(mode, spot, Until::Leaving);
        let paths = run.outcomes(Path::start(self.program, mode)?);
        limits.add(run.limits.into_inner());
        let mut next: BTreeMap<i64, f64> = BTreeMap::new();
        let mut acts: Vec<Option<u32>> = Vec::new();
        let mut all = 0.;
        for path in &paths {
            all += path.chance;
            if let Some(mode) = path.next_mode() {
                *next.entry(mode).or_default() += path.chance;
                acts.push(path.first);
            }
        }
        let (next, chance) = next.into_iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
        if chance <= all / 2. {
            return None;
        }
        acts.dedup();
        let [Some(act)] = *acts.as_slice() else {
            return Some((next, Vec::new()));
        };
        let start = Path::start(self.program, mode)?;
        self.acts.entry(act).or_insert_with(|| Seen {
            chance: 0.,
            mode,
            stance: self.stance,
            spot,
            start,
        });
        let first = First {
            act: Some(act),
            steps: Vec::new(),
            until: None,
        };
        Some((next, vec![first]))
    }

    /// The first stance a mode attacks in.
    fn stance_of(&mut self, mode: i64, hp: f64) -> f64 {
        for stance in 0..STANCES {
            self.stance = f64::from(stance);
            let mut limits = Limits::default();
            let phase = self.phase(mode, hp, &mut limits);
            if !limits.stance || attacks(&phase) {
                return self.stance;
            }
        }
        0.
    }

    fn new(program: &'a Program, moves: &'a Moves) -> Self {
        Self {
            program,
            moves,
            stance: 0.,
            acts: BTreeMap::new(),
        }
    }

    /// Modes with their phases, looked at side by side, and where each of
    /// their attacks was picked.
    fn modes(program: &'a Program, moves: &'a Moves, modes: Vec<i64>) -> Vec<Known<'a>> {
        let read = |mode| {
            let mut survey = Survey::new(program, moves);
            let phases = survey.mode(mode);
            (mode, phases, survey.acts)
        };
        modes.into_par_iter().map(read).collect()
    }

    /// Adds where attacks were picked elsewhere.
    fn learn(&mut self, acts: BTreeMap<u32, Seen<'a>>) {
        for (act, seen) in acts {
            let known = self.acts.get(&act);
            if known.is_none_or(|known| known.chance < seen.chance - 1e-6) {
                self.acts.insert(act, seen);
            }
        }
    }

    /// A mode's phases, in the first stance it attacks in.
    fn mode(&mut self, mode: i64) -> Vec<Phase> {
        for stance in 0..STANCES {
            self.stance = f64::from(stance);
            let (phases, asked) = self.phases(mode);
            if !asked || phases.iter().any(attacks) {
                return phases;
            }
        }
        Vec::new()
    }

    /// The HP ranges the mode differs in, from full HP down, and whether its
    /// stance matters to it.
    fn phases(&mut self, mode: i64) -> (Vec<Phase>, bool) {
        let mut stance = false;
        let mut out: Vec<Phase> = Vec::new();
        let mut hp = 100.;
        loop {
            let mut limits = Limits::default();
            let mut phase = self.phase(mode, hp, &mut limits);
            let below = limits.hp.iter().copied().filter(|limit| *limit < hp);
            let next = below.fold(0., f64::max);
            phase.hp_from = (next / 100.) as f32;
            phase.hp_to = (hp / 100.) as f32;
            match out.last_mut() {
                Some(above) if above.first == phase.first && same_sides(above, &phase) => {
                    above.hp_from = phase.hp_from;
                }
                _ => out.push(phase),
            }
            stance |= limits.stance;
            if next <= 0. {
                return (out, stance);
            }
            hp = next;
        }
    }

    fn phase(&mut self, mode: i64, hp: f64, limits: &mut Limits) -> Phase {
        // Just below where the phase begins.
        let hp = hp - 0.01;
        let (first, start) = self.openers(mode, hp, limits);
        let directions = match &start {
            Some(start) => self.around(mode, start, hp, limits),
            None => vec![Vec::new(); DIRECTIONS],
        };
        Phase {
            hp_from: 0.,
            hp_to: 1.,
            first,
            sides: sides(directions),
        }
    }

    /// What it picks in every direction.
    fn around(
        &mut self,
        mode: i64,
        start: &Path<'a>,
        hp: f64,
        limits: &mut Limits,
    ) -> Vec<Vec<Range>> {
        let angle = |direction: usize| f64::from(ARC) * (direction as f64 + 0.5);
        // Directions looked at, with what was asked about them there: those
        // that nothing tells apart from one are like it.
        let mut known: Vec<(usize, Vec<Turn>, Vec<Range>)> = Vec::new();
        let like = |known: &[(usize, Vec<Turn>, Vec<Range>)], direction: usize| {
            known.iter().position(|(other, turns, _)| {
                let (here, there) = (angle(direction), angle(*other));
                turns.iter().all(|turn| turn.seen(here) == turn.seen(there))
            })
        };
        // The first says which others are worth a look, those side by side.
        let mut asked: Vec<Turn> = Vec::new();
        loop {
            let mut next: Vec<usize> = Vec::new();
            for direction in (0..DIRECTIONS).filter(|at| like(&known, *at).is_none()) {
                let alike = |other: &usize| {
                    let (here, there) = (angle(direction), angle(*other));
                    asked.iter().all(|turn| turn.seen(here) == turn.seen(there))
                };
                if !next.iter().any(alike) {
                    next.push(direction);
                }
            }
            if next.is_empty() {
                break;
            }
            let look = |direction: usize| {
                let mut survey = Survey::new(self.program, self.moves);
                survey.stance = self.stance;
                let mut limits = Limits::default();
                let ranges = survey.ranges(mode, start, angle(direction), hp, &mut limits);
                (direction, ranges, limits, survey.acts)
            };
            let looks: Vec<_> = next.into_par_iter().map(look).collect();
            for (direction, ranges, mut found, acts) in looks {
                self.learn(acts);
                let turns = std::mem::take(&mut found.angle);
                asked.extend(&turns);
                limits.add(found);
                known.push((direction, turns, ranges));
            }
        }
        let ranges = |direction| match like(&known, direction) {
            Some(same) => known[same].2.clone(),
            None => Vec::new(),
        };
        (0..DIRECTIONS).map(ranges).collect()
    }

    /// What it does before it begins to pick, and the moment after that.
    fn openers(
        &mut self,
        mode: i64,
        hp: f64,
        limits: &mut Limits,
    ) -> (Vec<First>, Option<Path<'a>>) {
        let mut first = Vec::new();
        let mut start = Path::start(self.program, mode);
        while let Some(path) = start.take_if(|_| first.len() < OPENERS) {
            let spots = [(1., 7.5), (3., 7.5), (9., 7.5), (3., 172.5)];
            let spots = spots.map(|(distance, angle)| Spot {
                distance,
                angle,
                hp,
            });
            let mut only = None;
            let certain = spots.into_iter().all(|spot| {
                let pick = self.pick(mode, &path, spot, limits);
                match pick.acts.as_slice() {
                    [(act, chance)] if *chance > 0.99 => *only.get_or_insert(*act) == *act,
                    _ => false,
                }
            });
            let after = certain.then(|| {
                let outcomes = self.run(mode, spots[1], Until::Over).outcomes(path.clone());
                (outcomes.into_iter())
                    .filter(|path| path.first.is_some())
                    .max_by(|a, b| a.chance.total_cmp(&b.chance))
            });
            match (only, after.flatten()) {
                (Some(act), Some(after)) => {
                    first.push(First {
                        act: Some(act),
                        steps: Vec::new(),
                        until: None,
                    });
                    start = Some(after.next_pick());
                }
                _ => return (first, Some(path)),
            }
        }
        // Always the same: that is no opener.
        match start {
            Some(_) => (Vec::new(), Path::start(self.program, mode)),
            None => (first, None),
        }
    }

    /// What it picks in one direction, by distance.
    fn ranges(
        &mut self,
        mode: i64,
        start: &Path<'a>,
        angle: f64,
        hp: f64,
        limits: &mut Limits,
    ) -> Vec<Range> {
        let mut out: Vec<Range> = Vec::new();
        // Where it is, and where the chart says it is.
        let (mut from, mut began) = (0., 0.);
        while from < FAR {
            let mut asked = Limits::default();
            let spot = Spot {
                distance: from + 1e-3,
                angle,
                hp,
            };
            let pick = self.pick(mode, start, spot, &mut asked);
            let beyond = asked.distance.iter().copied();
            let to = beyond
                .filter(|limit| *limit > from + 2e-3)
                .fold(f64::INFINITY, f64::min);
            // Nobody sees where exactly a circle on the ground ends.
            let ends = match asked.spots.contains(&to) {
                true => (to * 2.).round() / 2.,
                false => to,
            };
            asked.distance.clear();
            asked.spots.clear();
            limits.add(asked);
            let range = Range {
                from: began as f32,
                to: (to < FAR).then_some(ends as f32),
                acts: pick.acts,
                none: pick.none,
                idle: pick.idle,
            };
            match out.last_mut() {
                Some(last) if same_picks(last, &range) => last.to = range.to,
                _ if ends <= began => {}
                _ => out.push(range),
            }
            (from, began) = (to, ends.max(began));
        }
        out
    }

    fn run(&self, mode: i64, spot: Spot, until: Until) -> Run<'a> {
        Run {
            program: self.program,
            moves: self.moves,
            mode,
            stance: self.stance,
            spot,
            until,
            limits: RefCell::default(),
            next: Cell::default(),
            near: Cell::default(),
            facing: Cell::default(),
        }
    }

    fn pick(&mut self, mode: i64, start: &Path<'a>, spot: Spot, limits: &mut Limits) -> Pick {
        let run = self.run(mode, spot, Until::Attack);
        let outcomes = run.outcomes(start.clone());
        limits.add(run.limits.into_inner());
        let mut picks: BTreeMap<u32, f64> = BTreeMap::new();
        let mut pick = Pick::default();
        // What counts: a round that led to nothing is followed by another.
        let mut all = 0.;
        let mut late = 0.;
        let mut idle: BTreeMap<Idle, f64> = BTreeMap::new();
        for path in &outcomes {
            if path.first.is_none() {
                *idle.entry(path.idle()).or_default() += path.chance;
            }
            match path.first {
                Some(act) => *picks.entry(act).or_default() += path.chance,
                None if path.late() => {
                    late += path.chance;
                    continue;
                }
                None if path.walked => pick.none += path.chance,
                None => continue,
            }
            all += path.chance;
        }
        // It attacks later then, unless it hardly ever does.
        if late > all * HARDLY {
            pick.none += late;
            all += late;
        }
        let most = idle.into_iter().max_by(|a, b| a.1.total_cmp(&b.1));
        pick.idle = most.map(|(idle, _)| idle);
        if all < RARE {
            pick.none = 1.;
            return pick;
        }
        pick.none /= all;
        for (act, chance) in picks {
            let chance = chance / all;
            if chance < RARE {
                pick.none += chance;
                continue;
            }
            pick.acts.push((act, chance));
            let seen = self.acts.get(&act);
            if seen.is_none_or(|seen| seen.chance < chance - 1e-6) {
                let seen = Seen {
                    chance,
                    mode,
                    stance: self.stance,
                    spot,
                    start: start.clone(),
                };
                self.acts.insert(act, seen);
            }
        }
        pick.acts.sort_by(|a, b| b.1.total_cmp(&a.1));
        pick
    }

    /// What every attack leads to, and what it does after any of them.
    fn plans(&mut self) -> (BTreeMap<u32, Vec<Outcome>>, Vec<Outcome>) {
        let mut plans = BTreeMap::new();
        let mut after = Vec::new();
        for (act, seen) in std::mem::take(&mut self.acts) {
            self.stance = seen.stance;
            let outcomes = self
                .run(seen.mode, seen.spot, Until::Over)
                .outcomes(seen.start);
            let mut plan = Vec::new();
            for path in outcomes.iter().filter(|path| path.first == Some(act)) {
                let attack = |step: &Step| step.animation().is_some() || is_attack(step);
                let last = path.steps.iter().rposition(attack);
                let (steps, then) = path
                    .steps
                    .split_at(last.map_or(path.steps.len(), |at| at + 1));
                add(&mut plan, path.chance, steps);
                add(&mut after, path.chance, then);
            }
            // Too rare to be followed to its end: its own hits, then.
            if plan.is_empty() {
                let hits = 0..self.moves.hits(act).len().max(1);
                let steps: Vec<Step> = hits.map(|hit| run::strike(self.moves, act, hit)).collect();
                add(&mut plan, 1., &steps);
            }
            plans.insert(act, shares(plan));
        }
        (plans, self::after(after))
    }
}

/// Whether it is an attack without an animation known for it.
fn is_attack(step: &Step) -> bool {
    matches!(step, Step::Move { goal, .. } if goal.starts_with("Attack"))
}

/// Adds to the outcome with these steps.
fn add(outcomes: &mut Vec<Outcome>, chance: f64, steps: &[Step]) {
    match outcomes.iter_mut().find(|outcome| outcome.steps == steps) {
        Some(outcome) => outcome.chance += chance,
        None => outcomes.push(Outcome {
            chance,
            steps: steps.to_vec(),
        }),
    }
}

/// Shares of the whole, the likeliest first, without the rare ones.
fn shares(mut outcomes: Vec<Outcome>) -> Vec<Outcome> {
    let all: f64 = outcomes.iter().map(|outcome| outcome.chance).sum();
    for outcome in &mut outcomes {
        outcome.chance /= all;
    }
    outcomes.retain(|outcome| outcome.chance >= RARE);
    outcomes.sort_by(|a, b| b.chance.total_cmp(&a.chance));
    outcomes
}

fn same_picks(a: &Range, b: &Range) -> bool {
    let bare = |range: &Range| Range {
        from: 0.,
        to: None,
        ..range.clone()
    };
    same_ranges(&[bare(a)], &[bare(b)])
}

/// Directions that pick alike as one side, the ones in front first.
fn sides(directions: Vec<Vec<Range>>) -> Vec<Side> {
    let mut found: Vec<(Vec<usize>, Vec<Range>)> = Vec::new();
    for (index, ranges) in directions.into_iter().enumerate() {
        match found
            .iter_mut()
            .find(|(_, known)| same_ranges(known, &ranges))
        {
            Some((at, _)) => at.push(index),
            None => found.push((vec![index], ranges)),
        }
    }
    let side = |(at, ranges): (Vec<usize>, Vec<Range>)| Side {
        spans: spans(&at),
        ranges,
    };
    found.into_iter().map(side).collect()
}

/// Neighbouring directions as spans of degrees; what goes through the front
/// begins below 0.
fn spans(at: &[usize]) -> Vec<(f32, f32)> {
    if at.len() == DIRECTIONS {
        return vec![(0., 360.)];
    }
    let begins = |index: &&usize| !at.contains(&((**index + DIRECTIONS - 1) % DIRECTIONS));
    let mut out: Vec<(f32, f32)> = (at.iter().filter(begins))
        .map(|&begin| {
            let long =
                (0..DIRECTIONS).take_while(|step| at.contains(&((begin + step) % DIRECTIONS)));
            let from = begin as f32 * ARC;
            let to = from + long.count() as f32 * ARC;
            if to > 360. {
                (from - 360., to - 360.)
            } else {
                (from, to)
            }
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// The animations an attack can go through, hit by hit.
pub fn attacks_of(node: &ActNode) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    for step in node.plan.iter().flat_map(|outcome| &outcome.steps) {
        if let Step::Attack { anim, .. } = step
            && !out.contains(anim)
        {
            out.push(*anim);
        }
    }
    out
}
