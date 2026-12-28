//! Plays a script's state machine through in one situation. A random roll is
//! kept as the range it can still be in: where a condition tells two parts of
//! it apart, the run splits in two, so that the odds come out exact.
use crate::moves::{self, DASH, Moves};
use crate::program::{ATTACK, Code, Order, Program, Way, What};
use rustc_hash::{FxHashMap, FxHasher};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use veyveytool_esd::{Binary, Op};
use veyveytool_fight::{Idle, Step};

/// How long one hit takes. Scripts wait for less than that to look at the
/// next one, and for more than that to give up on it.
const HIT: f64 = 1.5;
/// How long a step to the side takes.
const DODGE: f64 = 1.0;
/// Time between two looks at a state nothing happened in.
const TICK: f64 = 0.5;
/// Standing around for longer is waiting for you to do something.
const PATIENCE: f64 = 12.0;
/// The same while it moves without getting closer.
const WALK: f64 = 6.0;
/// Closer than this it only runs into you.
const NEAR: f64 = 0.5;
/// A fight in which it still has not attacked by then is one where it does not.
const SOON: f64 = 10.0;
/// The most hits and steps that follow one another. More is a loop.
const MAX_STEPS: usize = 8;
const MAX_LOOKS: usize = 600;
/// Ways to go that are less likely are not followed.
const RARE: f64 = 0.001;
/// How often a mode may wait for something outside of the script.
const TOLD: u8 = 24;
/// How long ago something was at most: a fight has not gone on for longer.
const AGO: f64 = 60.;
/// The same where a mode has just begun.
const BEGUN: f64 = 10.;
/// The shared flag that says which mode it is in.
const MODE_FLAG: u32 = 0;

/// What [`MODE_FLAG`] is in a mode.
fn mode_value(mode: i64) -> f64 {
    mode as f64 / 10. + 36.
}

/// Where you are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spot {
    pub distance: f64,
    /// Degrees clockwise from its front, 0–360.
    pub angle: f64,
    /// 0–100.
    pub hp: f64,
}

/// How far a run goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Until {
    /// The first attack begins.
    Attack,
    /// The first attack and what follows from it are over.
    Over,
    /// It goes on to another mode, or has been through all of this one.
    Leaving,
}

/// What a run compared the situation with: it goes the same way up to there.
#[derive(Clone, Debug, Default)]
pub(crate) struct Limits {
    pub distance: Vec<f64>,
    /// Distances where a spot beside it begins or ends in this direction.
    pub spots: Vec<f64>,
    pub angle: Vec<Turn>,
    pub hp: Vec<f64>,
    /// Whether it asked which stance it is in.
    pub stance: bool,
}

impl Limits {
    pub fn add(&mut self, other: Self) {
        self.distance.extend(other.distance);
        self.spots.extend(other.spots);
        for turn in other.angle {
            if !self.angle.contains(&turn) {
                self.angle.push(turn);
            }
        }
        self.hp.extend(other.hp);
        self.stance |= other.stance;
    }
}

/// Something asked about the direction you are in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Turn {
    /// How far from its front, to either side.
    Front(f64),
    /// Clockwise from one direction to another.
    Between(f64, f64),
    /// How far from a spot beside it.
    Beside(Beside, f64),
}

/// A spot that moves and turns with it: so far to its right and ahead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Beside {
    right: f64,
    ahead: f64,
}

impl Beside {
    /// How much of the way to it is in the direction of `angle`.
    fn along(self, angle: f64) -> f64 {
        let (sin, cos) = angle.to_radians().sin_cos();
        self.right * sin + self.ahead * cos
    }

    /// How far from it you are.
    fn from(self, distance: f64, angle: f64) -> f64 {
        let (sin, cos) = angle.to_radians().sin_cos();
        (distance * sin - self.right).hypot(distance * cos - self.ahead)
    }

    /// The distances in the direction of `angle` that are `limit` from it.
    fn crossings(self, limit: f64, angle: f64) -> impl Iterator<Item = f64> {
        let along = self.along(angle);
        let across = self.right.powi(2) + self.ahead.powi(2) - along.powi(2);
        let half = (limit.powi(2) - across).max(0.).sqrt();
        let found = if half > 0. { 2 } else { 0 };
        let both = [along - half, along + half].into_iter();
        both.take(found).filter(|distance| *distance > 0.)
    }
}

impl Turn {
    pub fn holds(self, angle: f64) -> bool {
        match self {
            Self::Front(limit) => front(angle) < limit,
            Self::Between(from, to) => {
                (angle - from).rem_euclid(360.) <= (to - from).rem_euclid(360.)
            }
            Self::Beside(spot, limit) => spot.crossings(limit, angle).next().is_some(),
        }
    }

    /// The answer in a direction, for all distances together: whether it
    /// holds, and for a spot from where to where, in half metres.
    pub fn seen(self, angle: f64) -> [i32; 3] {
        let mut seen = [i32::from(self.holds(angle)), 0, 0];
        if let Self::Beside(spot, limit) = self {
            let ends = spot.crossings(limit, angle);
            for (seen, end) in seen[1..].iter_mut().zip(ends) {
                *seen = (end * 2.).round() as i32;
            }
        }
        seen
    }
}

fn front(angle: f64) -> f64 {
    let angle = angle.rem_euclid(360.);
    angle.min(360. - angle)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Value {
    Number(f64),
    Roll(u8),
    Distance,
    /// How far from its front you are, to either side.
    Front,
    /// How far from that spot you are.
    From(Beside),
    Hp,
    /// The time since then, at most this long.
    Since(f64, f64),
    /// The called group has not returned.
    Ongoing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Walks {
    #[default]
    No,
    /// To the side, or away.
    About,
    /// Towards you. It gets there: how long that takes depends on how fast it
    /// is, which no script says.
    Closer,
}

#[derive(Clone, Debug)]
struct Frame {
    group: i64,
    state: i64,
    since: f64,
    args: Vec<Value>,
    registers: [Value; 8],
    /// What the group called in this state returned.
    result: Option<f64>,
    walks: Walks,
    /// Whether it turns to you, which it gets done like it gets to you.
    turns: bool,
}

#[derive(Clone, Debug)]
struct Attack {
    number: u32,
    hit: usize,
    /// When the next hit begins, or it ends.
    until: f64,
    stops: bool,
}

/// One way a run can go so far.
#[derive(Clone, Debug)]
pub(crate) struct Path<'a> {
    pub chance: f64,
    /// The attack it began with.
    pub first: Option<u32>,
    pub steps: Vec<Step>,
    /// What it did so far that says the most.
    idles: Idle,
    /// How far away you are by now.
    distance: f64,
    /// The direction you are in by now.
    angle: f64,
    /// The weapon it has changed to.
    weapon: Option<f64>,
    frames: Vec<Frame>,
    /// Commands left to run, the next one last.
    orders: Vec<&'a Order>,
    rolls: BTreeMap<u8, Roll>,
    timers: BTreeMap<u32, f64>,
    flags: BTreeMap<u32, f64>,
    clock: f64,
    /// When this pick began.
    begun: f64,
    /// Since when nothing has happened.
    still: f64,
    attack: Option<Attack>,
    dodge: Option<f64>,
    /// The states of its mode it was in since it last attacked.
    been: Vec<i64>,
    /// Where you were when it began with the first of them.
    round: (f64, f64),
    /// Whether it went towards you since then, and the next distance below
    /// yours that it asked about.
    closer: bool,
    asked: f64,
    /// Whether it went after you.
    pub walked: bool,
    looks: usize,
    /// How often it went on to another state.
    changes: usize,
    /// Whether it is still at what its mode was started for.
    busy: bool,
    guards: bool,
    /// Whether it has attacked at all, also before this pick.
    acted: bool,
    /// The mode it goes on to, as its flag has it.
    leaves: Option<f64>,
    /// How often it was given the shared flags it waits for.
    told: u8,
}

/// The values an expression works on.
struct Stack {
    values: [Value; 24],
    len: usize,
}

impl Default for Stack {
    fn default() -> Self {
        Self {
            values: [Value::Number(0.); 24],
            len: 0,
        }
    }
}

impl Stack {
    fn push(&mut self, value: Value) {
        if let Some(slot) = self.values.get_mut(self.len) {
            *slot = value;
            self.len += 1;
        }
    }

    fn last(&self) -> Option<Value> {
        self.values.get(self.len.checked_sub(1)?).copied()
    }

    fn pop(&mut self) -> Option<Value> {
        let value = self.last()?;
        self.len -= 1;
        Some(value)
    }
}

/// What is left of a roll: from here up to there, without the end itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Roll {
    from: f64,
    to: f64,
    /// Between whole numbers only whole numbers are rolled.
    whole: bool,
}

impl Roll {
    fn new(from: f64, to: f64) -> Self {
        let whole = from.fract() == 0. && to.fract() == 0. && from < to;
        let to = if whole { to + 1. } else { to };
        Self { from, to, whole }
    }

    /// Stands for all of it.
    fn middle(self) -> f64 {
        (self.from + self.to - f64::from(self.whole)) / 2.
    }

    /// Where it has to be told apart to compare it with `other`.
    fn splits(self, op: Binary, other: f64) -> Option<f64> {
        let (at, above) = match self.whole {
            true => (other.ceil(), other.floor() + 1.),
            false => (other, other),
        };
        let points = match op {
            Binary::Less | Binary::AtLeast => [at, at],
            Binary::AtMost | Binary::Greater => [above, above],
            _ => [at, above],
        };
        let inside = |at: &f64| self.from < *at && *at < self.to;
        points.into_iter().find(inside)
    }
}

/// A roll has to be told apart at a point first.
struct Split {
    roll: u8,
    at: f64,
}

pub(crate) struct Run<'a> {
    pub program: &'a Program,
    pub moves: &'a Moves,
    pub mode: i64,
    /// Its weapon or form, for bosses with several.
    pub stance: f64,
    pub spot: Spot,
    pub until: Until,
    pub limits: RefCell<Limits>,
    /// When a time asked about in this look has another answer.
    pub next: Cell<f64>,
    /// How close it has to come for that.
    pub near: Cell<f64>,
    /// How far it has to turn for that.
    pub facing: Cell<f64>,
}

/// Paths to follow further, the earliest first. Those in the same state are
/// one: loops that roll again until something fits would take forever else.
#[derive(Default)]
struct Open<'a> {
    paths: BTreeMap<(Due, u64), Path<'a>>,
    at: FxHashMap<u64, Due>,
}

/// When a path is up: in half seconds, then in looks.
type Due = (u64, usize);

impl<'a> Open<'a> {
    fn push(&mut self, path: Path<'a>) {
        let state = path.state();
        if let Some(at) = self.at.get(&state)
            && let Some(same) = self.paths.get_mut(&(*at, state))
        {
            same.chance += path.chance;
            return;
        }
        let at = ((path.clock / TICK) as u64, path.looks);
        self.at.insert(state, at);
        self.paths.insert((at, state), path);
    }

    fn pop(&mut self) -> Option<Path<'a>> {
        let ((_, state), path) = self.paths.pop_first()?;
        self.at.remove(&state);
        Some(path)
    }

    fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }
}

impl<'a> Path<'a> {
    /// All that decides how it goes on, as one number. Times count from now:
    /// when it got here makes no difference.
    fn state(&self) -> u64 {
        let mut hash = FxHasher::default();
        let ago = |time: f64| (self.clock - time).to_bits();
        for frame in &self.frames {
            (frame.group, frame.state, frame.walks, frame.turns).hash(&mut hash);
            ago(frame.since).hash(&mut hash);
            frame.result.map(f64::to_bits).hash(&mut hash);
            for value in frame.args.iter().chain(&frame.registers) {
                std::mem::discriminant(value).hash(&mut hash);
                match value {
                    Value::Number(number) => number.to_bits().hash(&mut hash),
                    Value::Roll(roll) => roll.hash(&mut hash),
                    Value::From(spot) => {
                        (spot.right.to_bits(), spot.ahead.to_bits()).hash(&mut hash);
                    }
                    _ => {}
                }
            }
        }
        for order in &self.orders {
            order.id.hash(&mut hash);
        }
        for (slot, roll) in &self.rolls {
            (slot, roll.from.to_bits(), roll.to.to_bits()).hash(&mut hash);
        }
        for (timer, time) in &self.timers {
            (timer, (self.clock - time).min(AGO).to_bits()).hash(&mut hash);
        }
        for (flag, value) in &self.flags {
            (flag, value.to_bits()).hash(&mut hash);
        }
        ago(self.still).hash(&mut hash);
        (self.distance.to_bits(), self.angle.to_bits()).hash(&mut hash);
        self.weapon.map(f64::to_bits).hash(&mut hash);
        (self.round.0.to_bits(), self.round.1.to_bits()).hash(&mut hash);
        (self.closer, self.asked.to_bits()).hash(&mut hash);
        (
            &self.been,
            self.walked,
            self.busy,
            self.guards,
            self.acted,
            self.told,
        )
            .hash(&mut hash);
        (
            self.leaves.map(f64::to_bits),
            self.first,
            self.dodge.map(ago),
        )
            .hash(&mut hash);
        if let Some(attack) = &self.attack {
            (attack.number, attack.hit, ago(attack.until), attack.stops).hash(&mut hash);
        }
        for step in &self.steps {
            match step {
                Step::Attack { anim, .. } => anim.hash(&mut hash),
                Step::Move { goal, .. } => goal.hash(&mut hash),
                _ => {}
            }
        }
        hash.finish()
    }

    pub fn start(program: &'a Program, mode: i64) -> Option<Self> {
        let state = *program.groups.get(&mode)?.keys().next()?;
        let mut path = Self {
            chance: 1.,
            first: None,
            steps: Vec::new(),
            idles: Idle::Waits,
            distance: 0.,
            angle: 0.,
            weapon: None,
            frames: vec![Frame::new(mode, state, Vec::new())],
            orders: Vec::new(),
            rolls: BTreeMap::new(),
            timers: BTreeMap::new(),
            flags: BTreeMap::new(),
            // Nothing it waits after has just happened.
            clock: 1000.,
            begun: 1000.,
            still: 1000.,
            attack: None,
            dodge: None,
            been: Vec::new(),
            round: (0., 0.),
            closer: false,
            asked: 0.,
            walked: false,
            looks: 0,
            changes: 0,
            busy: false,
            guards: false,
            acted: false,
            leaves: None,
            told: 0,
        };
        path.enter(program, state);
        Some(path)
    }

    /// Whether it went on and on without attacking.
    pub fn late(&self) -> bool {
        self.first.is_none() && (self.clock - self.begun > SOON || self.looks > MAX_LOOKS)
    }

    /// What it does instead of an attack.
    pub fn idle(&self) -> Idle {
        match self.steps.is_empty() {
            false => Idle::Dodges,
            true => self.idles,
        }
    }

    /// Whether it goes through its mode again from somewhere else. Scripts let
    /// a boss take a step towards you, look what it can do, and take another.
    fn next_round(&mut self) -> bool {
        if self.closer && self.round == (self.distance, self.angle) && self.distance > NEAR {
            self.come_to(self.asked);
        }
        let here = (self.distance, self.angle);
        let moved = self.round != here;
        self.round = here;
        self.closer = false;
        self.been.clear();
        moved
    }

    /// Walks up to you until it is just closer than `limit`.
    fn come_to(&mut self, limit: f64) {
        self.clock += TICK;
        self.still = self.clock;
        self.distance = (limit - 1e-3).max(NEAR);
        self.asked = 0.;
        self.idles = self.idles.max(Idle::WalksUp);
    }

    /// The mode it goes on to.
    pub fn next_mode(&self) -> Option<i64> {
        let value = self.leaves?;
        Some(((value - mode_value(0)) * 10.) as i64)
    }

    /// The groups it is in, from its mode down, with their states.
    pub fn places(&self) -> Vec<(i64, i64)> {
        let frames = self.frames.iter();
        frames.map(|frame| (frame.group, frame.state)).collect()
    }

    /// The same moment for a new question, some time later.
    pub fn next_pick(mut self) -> Self {
        self.chance = 1.;
        self.first = None;
        self.steps.clear();
        self.clock += 1000.;
        self.still = self.clock;
        self.begun = self.clock;
        for frame in &mut self.frames {
            frame.since = self.clock;
        }
        self.been.clear();
        self.walked = false;
        self.idles = Idle::Waits;
        self.looks = 0;
        self
    }

    fn enter(&mut self, program: &'a Program, state: i64) {
        let clock = self.clock;
        let Some(frame) = self.frames.last_mut() else {
            return;
        };
        self.changes += 1;
        frame.state = state;
        frame.since = clock;
        frame.result = None;
        frame.walks = Walks::No;
        frame.turns = false;
        // Every state asks anew before it looks at an answer again.
        frame.registers = [Value::Number(0.); 8];
        self.still = clock;
        if let Some(place) = program.place(frame.group, state) {
            let orders = place.entry.iter().chain(&place.during);
            let before = self.orders.len();
            self.orders.extend(orders);
            self.orders[before..].reverse();
        }
    }
}

impl Frame {
    fn new(group: i64, state: i64, args: Vec<Value>) -> Self {
        Self {
            group,
            state,
            since: 0.,
            args,
            registers: [Value::Number(0.); 8],
            result: None,
            walks: Walks::No,
            turns: false,
        }
    }
}

/// One hit of an attack as a step.
pub(crate) fn strike(moves: &Moves, number: u32, hit: usize) -> Step {
    match moves.hits(number).get(hit) {
        Some(&anim) => Step::Attack {
            anim,
            goal: if hit == 0 { "Attack" } else { "ComboAttack" }.into(),
        },
        None => Step::Move {
            goal: format!("Attack {number}"),
            anim: None,
        },
    }
}

fn truth(yes: bool) -> Value {
    Value::Number(if yes { 1. } else { 0. })
}

impl<'a> Run<'a> {
    /// Every way it can go from `start` until it has attacked, and what it
    /// does about you instead.
    pub fn outcomes(&self, mut start: Path<'a>) -> Vec<Path<'a>> {
        start.distance = self.spot.distance;
        start.angle = self.spot.angle;
        start.round = (start.distance, start.angle);
        let mut open = Open::default();
        open.push(start);
        let mut paths = Vec::new();
        while let Some(mut path) = open.pop() {
            loop {
                if path.looks > MAX_LOOKS {
                    paths.push(path);
                    break;
                }
                let state = path.changes;
                match self.advance(&mut path) {
                    Ok(true) if path.changes == state || open.is_empty() => {}
                    // Another way may have come to the same state.
                    Ok(true) => {
                        open.push(path);
                        break;
                    }
                    Ok(false) => {
                        paths.push(path);
                        break;
                    }
                    // Nothing has changed yet when a roll has to be split.
                    Err(split) => {
                        let (low, high) = path.split(split);
                        for path in [low, high] {
                            if path.chance >= RARE {
                                open.push(path);
                            }
                        }
                        break;
                    }
                }
            }
        }
        paths
    }

    /// One command, one change of state or some time. `false` at the end.
    fn advance(&self, path: &mut Path<'a>) -> Result<bool, Split> {
        path.looks += 1;
        let ends = match self.until {
            Until::Attack => path.first.is_some() || path.late(),
            Until::Leaving => path.leaves.is_some(),
            Until::Over => path.late() || path.steps.len() >= MAX_STEPS,
        };
        if ends {
            return Ok(false);
        }
        self.near.set(0.);
        if let Some(order) = path.orders.last().copied() {
            self.obey(path, order)?;
            path.asked = path.asked.max(self.near.get());
            return Ok(true);
        }
        self.next.set(f64::INFINITY);
        self.facing.set(0.);
        for index in 0..path.frames.len() {
            let frame = &path.frames[index];
            let Some(place) = self.program.place(frame.group, frame.state) else {
                return Ok(false);
            };
            let mut registers = frame.registers;
            let way = self.way(path, index, &place.ways, &mut registers)?;
            path.asked = path.asked.max(self.near.get());
            path.frames[index].registers = registers.map(|value| self.now(path, value));
            if let Some(way) = way {
                return Ok(self.go(path, index, way));
            }
        }
        // A mode begins once something outside of the script says so.
        if path.told < TOLD && path.clock - path.still >= 1. {
            let last = path.frames.last();
            let place = last.and_then(|frame| self.program.place(frame.group, frame.state));
            if place.is_some_and(|place| tell(&mut path.flags, &place.ways)) {
                path.told += 1;
                return Ok(true);
            }
        }
        Ok(self.wait(path))
    }

    /// Moves the group at `index` along `way`, which ends all below it.
    fn go(&self, path: &mut Path<'a>, index: usize, way: &'a Way) -> bool {
        path.frames.truncate(index + 1);
        let Some(target) = way.target else {
            path.orders.extend(way.pass.iter().rev());
            return true;
        };
        if index == 0 {
            let over = path.first.is_some() && path.attack.is_none();
            if over && self.until != Until::Leaving {
                return false;
            }
            if path.been.contains(&target) && (path.first.is_some() || !path.next_round()) {
                return false;
            }
            path.been.push(target);
        }
        let frame = &path.frames[index];
        let left = self.program.place(frame.group, frame.state);
        path.enter(self.program, target);
        path.orders.extend(way.pass.iter().rev());
        if let Some(left) = left {
            path.orders.extend(left.exit.iter().rev());
        }
        true
    }

    fn wait(&self, path: &mut Path<'a>) -> bool {
        let walks = path.frames.iter().any(|frame| frame.walks != Walks::No);
        // Just below the next distance that something is asked about.
        let near = (self.near.get() - 1e-3).max(NEAR);
        let closer = path.frames.iter().any(|frame| frame.walks == Walks::Closer);
        let closer = closer && path.distance > near;
        let facing = (self.facing.get() - 1e-3).max(0.);
        // It looks at you while it walks.
        let turns = walks || path.frames.iter().any(|frame| frame.turns);
        let turns = turns && front(path.angle) > facing;
        let patience = match (path.first.is_some(), walks) {
            (true, _) => HIT,
            (false, true) => WALK,
            (false, false) => PATIENCE,
        };
        // Until then every look would be like this one.
        let until = match (&path.attack, path.dodge) {
            (Some(attack), _) => attack.until,
            (None, Some(until)) => until,
            (None, None) => {
                let told = path.still + 1.;
                let next = if told > path.clock {
                    told
                } else {
                    f64::INFINITY
                };
                next.min(path.still + patience)
            }
        };
        if (closer || turns) && path.attack.is_none() && path.dodge.is_none() {
            if turns {
                let right = path.angle.rem_euclid(360.) < 180.;
                path.angle = if right { facing } else { 360. - facing };
            }
            if closer {
                path.come_to(self.near.get());
            } else {
                path.clock += TICK;
                path.still = path.clock;
            }
            return true;
        }
        let ticks = (self.next.get().min(until) - path.clock) / TICK;
        path.clock += TICK * ticks.ceil().max(1.);
        if let Some(attack) = &mut path.attack {
            path.still = path.clock;
            if path.clock >= attack.until {
                let hits = self.moves.hits(attack.number);
                attack.hit += 1;
                if attack.hit < hits.len() && !attack.stops {
                    attack.until += HIT;
                    path.steps
                        .push(strike(self.moves, attack.number, attack.hit));
                } else {
                    path.attack = None;
                }
            }
            return true;
        }
        if let Some(until) = path.dodge {
            path.still = path.clock;
            if path.clock >= until {
                path.dodge = None;
            }
            return true;
        }
        path.walked |= walks && path.clock - path.still > 1.;
        if path.walked {
            path.idles = path.idles.max(Idle::WalksAround);
        }
        path.clock - path.still < patience
    }

    /// The first way whose conditions hold.
    fn way(
        &self,
        path: &Path<'a>,
        frame: usize,
        ways: &'a [Way],
        registers: &mut [Value; 8],
    ) -> Result<Option<&'a Way>, Split> {
        for way in ways {
            let holds = self.value(path, frame, &way.when, registers)?;
            if !self.is_true(path, holds)? {
                continue;
            }
            if way.target.is_some() || way.returns() {
                return Ok(Some(way));
            }
            if let Some(way) = self.way(path, frame, &way.ways, registers)? {
                return Ok(Some(way));
            }
        }
        Ok(None)
    }

    fn obey(&self, path: &mut Path<'a>, order: &'a Order) -> Result<(), Split> {
        let index = path.frames.len() - 1;
        let mut registers = path.frames[index].registers;
        let runs = match &order.when {
            Some(when) => {
                let holds = self.value(path, index, when, &mut registers)?;
                self.is_true(path, holds)?
            }
            None => true,
        };
        let mut args = Vec::with_capacity(order.args.len());
        if runs {
            for arg in &order.args {
                let value = self.value(path, index, arg, &mut registers)?;
                args.push(self.now(path, value));
            }
        }
        path.orders.pop();
        path.frames[index].registers = registers.map(|value| self.now(path, value));
        if !runs {
            return Ok(());
        }
        let number = |index: usize| match args.get(index) {
            Some(value) => self.number(path, *value),
            None => 0.,
        };
        match order.what {
            What::Run(group) => {
                let first = self.program.groups.get(&group);
                match first.and_then(|states| states.keys().next()) {
                    Some(&state) if path.frames.len() < 24 => {
                        path.orders.clear();
                        path.frames.push(Frame::new(group, state, args));
                        path.enter(self.program, state);
                    }
                    _ => path.frames[index].result = Some(0.),
                }
            }
            What::Return => {
                let result = number(0);
                if index > 0 {
                    path.orders.clear();
                    path.frames.truncate(index);
                    path.frames[index - 1].result = Some(result);
                    path.still = path.clock;
                }
            }
            What::Plain(1) => {
                let roll = Roll::new(number(1), number(2));
                path.rolls.insert(number(0) as u8, roll);
            }
            What::Plain(2) => {
                path.timers.insert(number(0) as u32, path.clock);
            }
            What::Plain(ATTACK) => {
                let (id, dash) = (number(0) as u32, number(1) != 0.);
                self.attack(path, id, dash);
            }
            What::Plain(5206) => path.guards = number(0) != 0.,
            What::Plain(5208) => {
                if let Some(attack) = &mut path.attack {
                    attack.stops = true;
                }
            }
            What::Plain(5220) => self.dodge(path, None),
            What::Plain(5221) => {
                let ways = (1..5).map(number).filter(|angle| *angle >= 0.);
                let ways: Vec<f64> = ways.collect();
                self.dodge(path, Some(&ways));
            }
            What::Plain(7301) => path.busy = false,
            What::Plain(7302) => path.busy = true,
            What::Plain(5300) => {
                let (flag, value) = (number(0) as u32, number(1));
                if flag == MODE_FLAG && value != mode_value(self.mode) {
                    path.leaves = Some(value);
                }
                path.flags.insert(flag, value);
            }
            What::Plain(5405 | 5406 | 5505 | 5506 | 5535 | 5536) => {
                path.frames[index].walks = Walks::Closer;
                path.closer = true;
            }
            What::Plain(5903) => {
                path.idles = path.idles.max(Idle::Turns);
                path.frames[index].turns = true;
            }
            What::Plain(5904) => path.idles = path.idles.max(Idle::Turns),
            What::Plain(5210) => path.weapon = Some(number(0)),
            What::Plain(5565 | 5566) => path.frames[index].walks = Walks::About,
            What::Plain(_) => {}
        }
        Ok(())
    }

    fn attack(&self, path: &mut Path<'a>, id: u32, dash: bool) {
        let Some(number) = moves::number(id) else {
            return;
        };
        let dashed = number + DASH;
        let number = match dash && !self.moves.hits(dashed).is_empty() {
            true => dashed,
            false => number,
        };
        path.first.get_or_insert(number);
        path.acted = true;
        path.steps.push(strike(self.moves, number, 0));
        path.attack = Some(Attack {
            number,
            hit: 0,
            until: path.clock + HIT,
            stops: false,
        });
    }

    fn dodge(&self, path: &mut Path<'a>, ways: Option<&[f64]>) {
        if path.dodge.is_some() || path.attack.is_some() {
            return;
        }
        let goal = match ways {
            Some([180.]) => "StepBack",
            Some([0.]) => "StepForward",
            Some([90. | 270.] | [90., 270.] | [270., 90.]) => "StepAside",
            _ => "StepSafety",
        };
        path.steps.push(Step::Move {
            goal: goal.into(),
            anim: None,
        });
        path.dodge = Some(path.clock + DODGE);
    }

    fn is_true(&self, path: &Path<'a>, value: Value) -> Result<bool, Split> {
        Ok(match value {
            Value::Ongoing => false,
            value => self.compare(path, Binary::NotEqual, value, Value::Number(0.))?,
        })
    }

    /// Time stands still in what is kept.
    fn now(&self, path: &Path<'a>, value: Value) -> Value {
        match value {
            Value::Since(..) => Value::Number(self.number(path, value)),
            value => value,
        }
    }

    /// `value` for a sum: how it changes with time is lost.
    fn exact(&self, path: &Path<'a>, value: Value) -> f64 {
        if let Value::Since(..) = value {
            self.next.set(path.clock);
        }
        self.number(path, value)
    }

    fn number(&self, path: &Path<'a>, value: Value) -> f64 {
        match value {
            Value::Since(then, most) => (path.clock - then).min(most),
            Value::Number(number) => number,
            Value::Distance => path.distance,
            Value::Front => front(path.angle),
            Value::From(spot) => spot.from(path.distance, path.angle),
            Value::Hp => self.spot.hp,
            Value::Roll(roll) => path.rolls.get(&roll).copied().unwrap_or_default().middle(),
            Value::Ongoing => f64::NAN,
        }
    }

    fn value(
        &self,
        path: &Path<'a>,
        frame: usize,
        code: &Code,
        registers: &mut [Value; 8],
    ) -> Result<Value, Split> {
        let mut stack = Stack::default();
        let nothing = Value::Number(0.);
        for op in code {
            let value = match *op {
                Op::Number(number) => Value::Number(number),
                Op::Call(count) => {
                    let mut args = [0.; 8];
                    let count = usize::from(count).min(args.len());
                    for arg in args[..count].iter_mut().rev() {
                        *arg = stack.pop().map_or(0., |value| self.exact(path, value));
                    }
                    let id = stack.pop().map_or(0., |id| self.number(path, id));
                    self.ask(path, frame, id as u32, &args[..count])
                }
                Op::Binary(op) => {
                    let right = stack.pop().unwrap_or(nothing);
                    let left = stack.pop().unwrap_or(nothing);
                    self.binary(path, op, left, right)?
                }
                Op::Negate => {
                    let value = stack.pop().unwrap_or(nothing);
                    Value::Number(-self.exact(path, value))
                }
                Op::Not => {
                    let value = stack.pop().unwrap_or(nothing);
                    truth(!self.is_true(path, value)?)
                }
                Op::Store(register) => {
                    let value = stack.last().unwrap_or(nothing);
                    registers[usize::from(register) % 8] = value;
                    continue;
                }
                Op::Load(register) => registers[usize::from(register) % 8],
                Op::Argument => {
                    let index = stack.pop().map_or(0., |index| self.number(path, index));
                    let args = &path.frames[frame].args;
                    args.get(index as usize).copied().unwrap_or(nothing)
                }
                Op::CallResult => {
                    if frame + 1 < path.frames.len() {
                        Value::Ongoing
                    } else {
                        Value::Number(path.frames[frame].result.unwrap_or(-1.))
                    }
                }
                Op::CallOngoing => Value::Ongoing,
                Op::Other => nothing,
            };
            stack.push(value);
        }
        Ok(stack.pop().unwrap_or(nothing))
    }

    fn binary(
        &self,
        path: &Path<'a>,
        op: Binary,
        left: Value,
        right: Value,
    ) -> Result<Value, Split> {
        let numbers = || (self.exact(path, left), self.exact(path, right));
        Ok(match op {
            Binary::Add => Value::Number(numbers().0 + numbers().1),
            Binary::Subtract => Value::Number(numbers().0 - numbers().1),
            Binary::Multiply => Value::Number(numbers().0 * numbers().1),
            Binary::Divide => {
                let (left, right) = numbers();
                Value::Number(if right == 0. { 0. } else { left / right })
            }
            Binary::And => truth(self.is_true(path, left)? && self.is_true(path, right)?),
            Binary::Or => truth(self.is_true(path, left)? || self.is_true(path, right)?),
            op => truth(self.compare(path, op, left, right)?),
        })
    }

    fn asked_distance(&self, path: &Path<'a>, limit: f64) {
        if limit < path.distance {
            self.near.set(self.near.get().max(limit));
        }
        // It has walked there: not what tells two distances apart.
        if path.distance != self.spot.distance {
            return;
        }
        let mut limits = self.limits.borrow_mut();
        if !limits.distance.contains(&limit) {
            limits.distance.push(limit);
        }
    }

    fn asked_turn(&self, path: &Path<'a>, turn: Turn) {
        if let Turn::Front(limit) = turn
            && limit < front(path.angle)
        {
            self.facing.set(self.facing.get().max(limit));
        }
        if path.angle != self.spot.angle {
            return;
        }
        let mut limits = self.limits.borrow_mut();
        if !limits.angle.contains(&turn) {
            limits.angle.push(turn);
        }
    }

    fn compare(
        &self,
        path: &Path<'a>,
        op: Binary,
        left: Value,
        right: Value,
    ) -> Result<bool, Split> {
        if left == Value::Ongoing || right == Value::Ongoing {
            return Ok((left == right) == (op == Binary::Equal));
        }
        let (a, b) = (self.number(path, left), self.number(path, right));
        // `5 < roll` asks the roll for more than 5.
        let turned = match op {
            Binary::Less => Binary::Greater,
            Binary::AtMost => Binary::AtLeast,
            Binary::Greater => Binary::Less,
            Binary::AtLeast => Binary::AtMost,
            op => op,
        };
        for (value, op, other) in [(left, op, b), (right, turned, a)] {
            match value {
                Value::Distance => self.asked_distance(path, other),
                Value::Front => self.asked_turn(path, Turn::Front(other)),
                // It is never less than 0 away.
                Value::From(spot) if other > 0. => {
                    for distance in spot.crossings(other, path.angle) {
                        self.asked_distance(path, distance);
                        self.limits.borrow_mut().spots.push(distance);
                    }
                    self.asked_turn(path, Turn::Beside(spot, other));
                }
                Value::Hp => {
                    let mut limits = self.limits.borrow_mut();
                    if !limits.hp.contains(&other) {
                        limits.hp.push(other);
                    }
                }
                Value::Since(then, most) => {
                    let (at, soon) = (then + other, self.next.get());
                    // Scripts also ask for more than a time.
                    let at = if at > path.clock { at } else { at + 1e-6 };
                    if other <= most && at > path.clock && at < soon {
                        self.next.set(at);
                    }
                }
                Value::Roll(roll) if left != right => {
                    let rolled = path.rolls.get(&roll).copied().unwrap_or_default();
                    if let Some(at) = rolled.splits(op, other) {
                        return Err(Split { roll, at });
                    }
                }
                _ => {}
            }
        }
        // Between the ends of what is left of a roll nothing is told apart:
        // its middle stands for all of it.
        Ok(match op {
            Binary::Less => a < b,
            Binary::AtMost => a <= b,
            Binary::Greater => a > b,
            Binary::AtLeast => a >= b,
            Binary::Equal => a == b,
            _ => a != b,
        })
    }

    /// What the game answers. Functions have numbers only; these are the ones
    /// whose meaning shows from how the scripts use them, for a boss that
    /// sees you, stands free and has nothing special going on.
    fn ask(&self, path: &Path<'a>, frame: usize, id: u32, args: &[f64]) -> Value {
        let arg = |index: usize| args.get(index).copied().unwrap_or_default();
        let turn = |turn: Turn| {
            self.asked_turn(path, turn);
            turn.holds(path.angle)
        };
        match id {
            1 => Value::Roll(arg(0) as u8),
            2 => {
                let since = path.timers.get(&(arg(0) as u32)).copied().unwrap_or(0.);
                // A mode that has just begun is not over after its time.
                let most = match self.until {
                    Until::Leaving => BEGUN,
                    _ => AGO,
                };
                Value::Since(since, most)
            }
            3 => Value::Since(path.frames[frame].since, f64::INFINITY),
            4 => Value::Number((arg(0) + arg(1)) / 2.),
            5000 | 5011 => truth(path.attack.is_none() && path.dodge.is_none()),
            5001 => truth(path.attack.is_some()),
            5003 => truth(path.dodge.is_some()),
            // The hits of the attack so far, with the one that is on.
            5008 => {
                let hits = path.attack.as_ref().map_or(0, |attack| attack.hit + 1);
                Value::Number(hits as f64)
            }
            // The effect an opener gives it.
            5072 => truth(path.acted),
            5100 => Value::Number(path.weapon.unwrap_or_else(|| {
                self.limits.borrow_mut().stance = true;
                self.stance
            })),
            // Whether an attack is ready again.
            5091 => Value::Number(1.),
            5200 => Value::Hp,
            // Its HP in points. Those that can be revived lie down with 1.
            5209 => Value::Number(1000.),
            5622 => truth(path.frames[frame].turns && front(path.angle) > 1.),
            5600 => Value::Number(0.),
            5602 | 5605 | 5621 | 5643 | 5646 | 7093 | 7300 | 7303 => truth(true),
            5603 => Value::Number(99.),
            5903 | 5909 => truth(arg(0) == 0.),
            5004 => truth(path.guards),
            5900 => Value::Number(path.flags.get(&(arg(0) as u32)).copied().unwrap_or(0.)),
            5901 => Value::Number(self.mode as f64),
            7302 => truth(!path.busy),
            7001 => Value::Distance,
            7002 => Value::Front,
            7003 => truth(turn(Turn::Between(arg(0), arg(1)))),
            // How high up you are, then how far to a side of its front or back.
            7004 => {
                let (from, to) = (arg(2), arg(3));
                let turned = if arg(5) == 0. { 0. } else { 180. };
                let right = turn(Turn::Between(turned + from, turned + to));
                let left = turn(Turn::Between(turned - to, turned - from));
                truth((right || left) && arg(0) <= 0.)
            }
            7016 => Value::From(Beside {
                right: arg(0),
                ahead: arg(2),
            }),
            7018 => {
                let (from, to) = (arg(0), arg(1));
                self.asked_distance(path, from);
                self.asked_distance(path, to);
                truth((from..to).contains(&path.distance))
            }
            _ => Value::Number(0.),
        }
    }
}

/// Sets the shared flags the first of `ways` asks for. `false` when they are
/// already set.
fn tell(flags: &mut BTreeMap<u32, f64>, ways: &[Way]) -> bool {
    let Some(way) = ways.first() else {
        return false;
    };
    let mut news = false;
    let kept = |op: &&Op| !matches!(op, Op::Store(_));
    let when: Vec<Op> = way.when.iter().filter(kept).copied().collect();
    for asked in when.windows(5) {
        if let [
            Op::Number(5900.),
            Op::Number(flag),
            Op::Call(1),
            Op::Number(value),
            Op::Binary(Binary::Equal),
        ] = asked
        {
            news |= flags.insert(*flag as u32, *value) != Some(*value);
        }
    }
    news
}

impl<'a> Path<'a> {
    fn split(self, split: Split) -> (Self, Self) {
        let Split { roll, at } = split;
        let rolled = self.rolls.get(&roll).copied().unwrap_or_default();
        let share = (at - rolled.from) / (rolled.to - rolled.from);
        let (mut low, mut high) = (self.clone(), self);
        low.chance *= share;
        high.chance *= 1. - share;
        low.rolls.insert(roll, Roll { to: at, ..rolled });
        high.rolls.insert(roll, Roll { from: at, ..rolled });
        (low, high)
    }
}
