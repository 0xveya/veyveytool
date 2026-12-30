//! What a boss's attacks could do to the player, and what they did.
use crate::{
    Ticks,
    contact::PLAYER,
    gaps::{self, Passing, Stroke},
    player::{Did, History},
    record::{Event, Timed},
    track::Track,
    uses::{Played, Use, attack, can_be_link, during},
};
use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
};

const SECOND: f32 = 10_000_000.;
/// Stretches in which an attack can hit belong to the same part when they start to
/// hit this close together, in seconds. Mostly one dodge avoids all of them. A flurry
/// is one part as well, even when it goes on for longer than a dodge protects. What
/// is shot is never the same part as a swing, because it can land much later.
pub const SAME_PART: f32 = 0.4;
/// A projectile hits at most this long after the act that shot it.
pub const IN_THE_AIR: Ticks = 15 * 10_000_000;
/// A hit can be noted this much before the part that did it, because hits have
/// the time their frame began and animations the time it ended.
const EARLY: Ticks = 500_000;
/// Some hits are noted even earlier, in recorded fights by up to 0.08 s.
pub const EARLIEST: Ticks = 900_000;

/// A weapon or a body doesn't hit anymore this long after its swing.
const SWUNG: Ticks = 1_000_000;

/// Entries of [`Window::reach`] in a second.
pub const REACH_RATE: f32 = 30.;
/// What an attack reaches ends this far from the middle of the player. Recorded
/// hits were at most this much farther away, apart from a few whose attack isn't
/// known.
const BODY: f32 = 0.5;
/// How long something that was shot is dangerous where it lands.
const LANDING: Ticks = 1_000_000;
/// A dodge that began at most this long after an attack got to the player can
/// still be why it missed.
const LATE: Ticks = 3_000_000;

/// A stretch of an animation in which it can hit, or in which it shoots
/// something that can.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    /// Seconds into the animation.
    pub from: f32,
    pub until: f32,
    /// What it hits with, in the game's attack parameters.
    pub attacks: Vec<u32>,
    /// How far from the boss it can hit, in metres, at each [`REACH_RATE`]th of a
    /// second after `from`. What is shot flies on after `until`. Empty when it
    /// isn't known.
    pub reach: Vec<f32>,
    /// Whether it is the body or the weapon of the boss, not something it shot.
    pub is_melee: bool,
}

impl Window {
    /// Seconds into the animation at which its first swing can be seen.
    pub fn pose(&self) -> f32 {
        const SWINGING: f32 = 0.08;
        self.from + SWINGING.min((self.until - self.from) / 2.)
    }

    /// How many seconds after `from` it can hit first. Something that was left behind can wait
    /// before it erupts.
    fn waits(&self) -> f32 {
        let first = self.reach.iter().position(|metres| *metres > 0.);
        first.unwrap_or(0) as f32 / REACH_RATE
    }

    /// When it can hit first, in seconds of the animation.
    fn begins(&self) -> f32 {
        self.from + self.waits()
    }

    /// Whether it still can hit once the boss does something else.
    fn flies_on(&self) -> bool {
        self.reach.len() as f32 > (self.until - self.from) * REACH_RATE + 2.
    }

    fn add(&mut self, other: Self) {
        let from = self.from.min(other.from);
        if self.reach.is_empty() || other.reach.is_empty() {
            self.reach.clear();
        } else {
            let later = |window: &Self| ((window.from - from) * REACH_RATE).round() as usize;
            let (mine, others) = (later(self), later(&other));
            self.reach.splice(..0, std::iter::repeat_n(0., mine));
            let all = self.reach.len().max(others + other.reach.len());
            self.reach.resize(all, 0.);
            for (mine, other) in self.reach[others..].iter_mut().zip(&other.reach) {
                *mine = mine.max(*other);
            }
        }
        self.from = from;
        self.until = self.until.max(other.until);
        self.attacks.extend(other.attacks);
    }
}

/// How an animation lets a boss go after the player, on top of how it moves by itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chase {
    /// How many degrees it can turn in a second, each from this moment on until the next one.
    pub turns: Vec<(f32, f32)>,
    /// When it lunges, and how many metres far at most.
    pub lunges: Vec<(f32, f32)>,
}

/// A swing of an attack, with what the boss can do to get to the player before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swing {
    /// Seconds into the animation.
    pub at: f32,
    /// How many degrees far it can turn from the swing before on. It never needs more than half
    /// a turn.
    pub turns: f32,
    /// How many metres far it can lunge in that time. `None` when it doesn't.
    pub lunges: Option<f32>,
}

/// What makes one version of an attack something else to avoid than another. Swings are told by
/// their place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Differs {
    /// How many swings there are.
    Count,
    /// When a swing comes.
    Time(usize),
    /// How far the boss can turn before a swing.
    Turns(usize),
    /// How far it can lunge before a swing.
    Lunges(usize),
}

impl Differs {
    /// All that is clearly different, each with the first swing at which it is.
    pub fn between(one: &[Swing], other: &[Swing]) -> Vec<Self> {
        const SECONDS: f32 = 0.2;
        const DEGREES: f32 = 30.;
        const METRES: f32 = 0.5;
        if one.len() != other.len() {
            return vec![Self::Count];
        }
        let first = |is_other: fn(&Swing, &Swing) -> bool| {
            let mut both = one.iter().zip(other);
            both.position(|(one, other)| is_other(one, other))
        };
        let time = first(|one, other| (one.at - other.at).abs() > SECONDS);
        let turns = first(|one, other| (one.turns - other.turns).abs() >= DEGREES);
        let lunges = first(|one, other| match (one.lunges, other.lunges) {
            (Some(one), Some(other)) => (one - other).abs() >= METRES,
            (one, other) => one != other,
        });
        let time = time.map(Self::Time);
        let turns = turns.map(Self::Turns);
        let lunges = lunges.map(Self::Lunges);
        time.into_iter().chain(turns).chain(lunges).collect()
    }
}

/// When every animation of a boss can hit, from the game's files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moves {
    parts: HashMap<i32, Vec<Window>>,
    chases: HashMap<i32, Chase>,
    /// The attacks that aren't told by their number, as another version of them has it, with
    /// the first version that is like them.
    apart: HashMap<i32, i32>,
}

impl Chase {
    /// How many degrees it can turn in this time.
    fn turns_in(&self, during: &Range<f32>) -> f32 {
        const HALF: f32 = 180.;
        let ends = self.turns.iter().skip(1).map(|(from, _)| *from);
        let turns = self.turns.iter().zip(ends.chain([f32::INFINITY]));
        let turns = turns.map(|(&(from, speed), until)| {
            let time = until.min(during.end) - from.max(during.start);
            time.max(0.) * speed
        });
        turns.sum::<f32>().min(HALF)
    }

    /// The farthest lunge that begins in this time.
    fn lunges_in(&self, during: &Range<f32>) -> Option<f32> {
        let lunges = self.lunges.iter();
        let lunges = lunges.filter(|(from, _)| during.contains(from));
        lunges.map(|(_, most)| *most).reduce(f32::max)
    }
}

impl Moves {
    /// `windows` is every animation with all stretches in which it can hit.
    pub fn new(windows: impl IntoIterator<Item = (i32, Vec<Window>)>) -> Self {
        let parts = windows.into_iter();
        let parts = parts.map(|(animation, windows)| (animation, join(windows)));
        Self {
            parts: parts.collect(),
            ..Self::default()
        }
        .tell_apart()
    }

    /// The same with how the boss goes after the player in its animations.
    pub fn with_chases(self, chases: impl IntoIterator<Item = (i32, Chase)>) -> Self {
        Self {
            chases: chases.into_iter().collect(),
            ..self
        }
        .tell_apart()
    }

    /// Finds the versions of each attack that are something else to avoid than its first one.
    fn tell_apart(mut self) -> Self {
        let mut versions: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
        for (animation, parts) in &self.parts {
            if let Some(number) = attack(*animation).filter(|_| !parts.is_empty()) {
                versions.entry(number).or_default().push(*animation);
            }
        }
        self.apart.clear();
        for mut all in versions.into_values() {
            all.sort_unstable();
            let mut known: Vec<(i32, Vec<Swing>)> = Vec::new();
            for animation in all {
                let swings = self.swings(animation);
                let is_like =
                    |(_, other): &&(i32, Vec<Swing>)| Differs::between(&swings, other).is_empty();
                let like = known.iter().position(|one| is_like(&one));
                let place = like.unwrap_or_else(|| {
                    known.push((animation, swings));
                    known.len() - 1
                });
                if place > 0 {
                    self.apart.insert(animation, known[place].0);
                }
            }
        }
        self
    }

    /// What an attack is told by among those of the boss: its number, which is the same in every
    /// phase, or an animation of its own if it is something else to avoid than what has that
    /// number. `None` for anything that isn't an attack.
    pub fn told_by(&self, animation: i32) -> Option<i32> {
        let number = attack(animation)?;
        Some(self.apart.get(&animation).copied().unwrap_or(number))
    }

    /// The swings of an animation, or what it shoots if it has none.
    pub fn swings(&self, animation: i32) -> Vec<Swing> {
        let parts = self.parts(animation).unwrap_or_default();
        let has_melee = parts.iter().any(|part| part.is_melee);
        let parts = parts.iter().filter(|part| part.is_melee == has_melee);
        let chase = self.version(animation);
        let chase = chase.and_then(|version| self.chases.get(&version));
        let mut before = 0.;
        let swings = parts.map(|part| {
            let during = before..part.from;
            before = part.from;
            Swing {
                at: part.from,
                turns: chase.map_or(0., |chase| chase.turns_in(&during)),
                lunges: chase.and_then(|chase| chase.lunges_in(&during)),
            }
        });
        swings.collect()
    }

    /// The parts of an animation: separate threats, each with something to avoid.
    /// `None` when it isn't in the game's files.
    pub fn parts(&self, animation: i32) -> Option<&[Window]> {
        // Another phase often only has some animations of its own.
        self.parts.get(&self.version(animation)?).map(Vec::as_slice)
    }

    /// The animation that has the parts of this one: itself, or that of the first phase.
    pub fn version(&self, animation: i32) -> Option<i32> {
        let mut versions = [Some(animation), attack(animation)].into_iter().flatten();
        versions.find(|version| self.parts.contains_key(version))
    }

    /// Whether an animation is only there to link two attacks, because it can't hit.
    pub fn is_link(&self, animation: i32) -> bool {
        can_be_link(animation) && self.parts(animation).is_some_and(<[_]>::is_empty)
    }
}

/// The parts of an animation in order.
fn join(windows: Vec<Window>) -> Vec<Window> {
    let (swung, shot) = windows.into_iter().partition(|window| window.is_melee);
    let mut parts = join_alike(swung);
    parts.extend(join_alike(shot));
    parts.sort_by(|a, b| {
        let order = a.from.total_cmp(&b.from);
        order.then(a.begins().total_cmp(&b.begins()))
    });
    parts
}

/// The parts of what is all swung or all shot.
fn join_alike(mut windows: Vec<Window>) -> Vec<Window> {
    windows.sort_by(|a, b| a.begins().total_cmp(&b.begins()));
    let mut parts: Vec<Window> = Vec::new();
    let mut last = f32::NEG_INFINITY;
    for window in windows {
        let begins = window.begins();
        let same = begins - last <= SAME_PART;
        last = begins;
        match parts.last_mut() {
            Some(part) if same || begins <= part.until => part.add(window),
            _ => parts.push(window),
        }
    }
    parts
}

/// One part of an attack, as it happened in a fight.
#[derive(Clone, Debug, PartialEq)]
pub struct Threat {
    /// Which of [`Tried::attacks`] it belongs to, and which part of that one.
    pub attack: usize,
    pub part: usize,
    /// Whether it is known to be the body or the weapon of the boss.
    pub is_melee: bool,
    pub from: Ticks,
    pub until: Ticks,
    /// When it should get to the player by what is known about its reach, or come closest.
    pub expected: Ticks,
    pub hit: Option<Hit>,
    pub came: Came,
    /// How it passed the player, as far as that was worked out.
    pub passing: Option<Passing>,
    /// What the player did about it. `None` when that isn't known.
    pub answer: Option<Did>,
}

/// How close a part came to the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Came {
    /// It isn't known when it can hit.
    Unknown,
    /// It got to where the player was, whether or not it hit them. `distance` is
    /// between them and the boss, in metres.
    Close { at: Ticks, distance: Option<f32> },
    /// The player was too far away, and closest to the boss at `at`.
    Short { at: Ticks, distance: f32 },
}

impl Threat {
    pub fn could_hit(&self) -> bool {
        self.hit.is_some() || !matches!(self.came, Came::Short { .. })
    }

    /// When it can hit the player: while it comes out, or when what it shot lands.
    pub fn span(&self) -> (Ticks, Ticks) {
        match self.came {
            Came::Close { at, .. } if !self.is_melee && at > self.until => (at, at + LANDING),
            _ => (self.from, self.until),
        }
    }

    /// When it hit or was closest to that, or when it came out if that isn't known.
    pub fn when(&self) -> Ticks {
        match (self.hit, self.came) {
            (Some(hit), _) => hit.at,
            (None, Came::Close { at, .. } | Came::Short { at, .. }) => at,
            (None, Came::Unknown) => self.from,
        }
    }

    /// How much later than expected something that it shot or left behind hit. Negative when
    /// it was earlier.
    pub fn delay(&self) -> Option<i64> {
        let hit = self.hit?.at;
        (!self.is_melee).then(|| hit as i64 - self.expected as i64)
    }

    /// Notes what other uses told about it, unless it hit: that it can hit as far
    /// as `metres`, and how much later than expected it gets to the player.
    pub fn learn(
        &mut self,
        metres: f32,
        delay: Option<i64>,
        player: &History,
        away: impl Fn(Ticks) -> Option<f32>,
    ) {
        if self.hit.is_some() {
            return;
        }
        let delay = delay.filter(|delay| delay.unsigned_abs() > EARLIEST);
        let at = delay.map(|delay| self.expected.saturating_add_signed(delay).max(self.from));
        let (at, distance, close) = match (self.came, at) {
            (Came::Unknown, _) | (Came::Close { .. }, None) => return,
            (Came::Close { distance, .. }, Some(at)) => (at, away(at).or(distance), true),
            (
                Came::Short {
                    at: closest,
                    distance,
                },
                at,
            ) => {
                let distance = at.and_then(away).unwrap_or(distance);
                (at.unwrap_or(closest), Some(distance), distance <= metres)
            }
        };
        if close {
            self.came = Came::Close { at, distance };
            self.answer = self.answered(player);
        }
    }

    /// What the player did about it, when it got to them without a hit.
    fn answered(&self, player: &History) -> Option<Did> {
        let Came::Close { at, .. } = self.came else {
            return None;
        };
        // Once it can't hit anymore, there is nothing left to dodge.
        let late = (at + LATE).min(self.span().1 + EARLY);
        player.answer(at, late).copied()
    }
}

/// What one part did to the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// When it hit first. For a grab that is when it caught the player, not when that hurt
    /// them.
    pub at: Ticks,
    /// All of its hits together.
    pub damage: i64,
}

impl Hit {
    fn add(hit: &mut Option<Self>, at: Ticks, damage: i32) {
        let hit = hit.get_or_insert(Self { at, damage: 0 });
        hit.damage += i64::from(damage);
    }
}

/// What came of one use of an act.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tried {
    /// Its attacks, without what only linked them.
    pub attacks: Vec<Played>,
    /// The parts that came out, in order.
    pub threats: Vec<Threat>,
    /// All of its hits, as places among all contacts of the fight that hit the player, with
    /// the place of the part that did it if any of them explains it.
    pub struck: Vec<(usize, Option<usize>)>,
    /// Whether something else began before the last attack was over with its parts.
    pub cut: bool,
}

/// What there is to know about a fight.
#[derive(Clone, Copy, Debug)]
pub struct Fight<'a> {
    pub events: &'a [Timed],
    pub uses: &'a [Use],
    pub player: &'a History,
    pub distances: &'a Track,
    /// How close the boss came with each stroke. Empty when that wasn't worked out.
    pub strokes: &'a [Stroke],
}

/// What came of each use of a fight. `moves` has the animations of each boss, by
/// its number in the attempt. Where it has none, every attack is one part.
pub fn tried<'a>(fight: Fight, moves: impl Fn(u32) -> Option<&'a Moves>) -> Vec<Tried> {
    let Fight {
        events,
        uses,
        player,
        distances,
        strokes,
    } = fight;
    let mut tried: Vec<Tried> = uses
        .iter()
        .map(|one| threats(one, moves(one.thing), distances))
        .collect();
    let window = |thing: u32, animation: i32, threat: &Threat| -> Option<&'a Window> {
        Some(&moves(thing)?.parts(animation)?[threat.part])
    };
    let hits = events.iter().filter_map(|timed| match &timed.event {
        Event::Contact(contact) if contact.hits_player() => Some((&timed.at, contact)),
        _ => None,
    });
    for (nth, (at, contact)) in hits.enumerate() {
        let Some(attacker) = contact.attacker.filter(|who| *who != PLAYER) else {
            continue;
        };
        let begun = |threat: &Threat| threat.from <= *at + EARLIEST;
        // The game says which attack it was, so what was shot earlier isn't
        // blamed on what the boss does by now.
        let last = uses.partition_point(|one| one.at <= *at + EARLIEST);
        let named = (0..last)
            .rev()
            .filter(|&one| uses[one].thing == attacker)
            .take_while(|&one| at.saturating_sub(uses[one].until) <= IN_THE_AIR)
            .find_map(|one| {
                let Tried {
                    attacks, threats, ..
                } = &tried[one];
                let place = threats.iter().rposition(|threat| {
                    begun(threat)
                        && !(threat.is_melee && *at > threat.until + SWUNG)
                        && window(attacker, attacks[threat.attack].id, threat).is_some_and(
                            |window| {
                                window.attacks.contains(&contact.attack)
                                    && threat.from + ticks(window.waits()) <= *at + EARLIEST
                            },
                        )
                })?;
                Some((one, place))
            });
        let one = named.map(|(one, _)| one);
        let Some(one) = one.or_else(|| during(uses, attacker, *at)) else {
            continue;
        };
        // A grab does its damage long after it caught the player.
        let last = named.or_else(|| Some((one, tried[one].threats.iter().rposition(begun)?)));
        let caught = last.and_then(|(one, place)| {
            let threat = &tried[one].threats[place];
            let is_over = threat.is_melee && *at > threat.until + EARLY;
            let animation = tried[one].attacks[threat.attack].id;
            let window = window(attacker, animation, threat).filter(|_| is_over)?;
            touched(events, attacker, threat, &window.attacks)
        });
        let one = &mut tried[one];
        let part = last.map(|(_, place)| place);
        one.struck.push((nth, part));
        if let Some(place) = part {
            let hit = &mut one.threats[place].hit;
            Hit::add(hit, caught.unwrap_or(*at), contact.damage);
        }
    }
    for (one, tried) in uses.iter().zip(&mut tried) {
        for threat in &mut tried.threats {
            let animation = tried.attacks[threat.attack].id;
            let window = window(one.thing, animation, threat).filter(|_| threat.is_melee);
            threat.passing = window.and_then(|window| {
                gaps::passing(strokes, (one.thing, animation), threat, &window.attacks)
            });
            let Some(hit) = threat.hit else {
                threat.answer = threat.answered(player);
                continue;
            };
            // Whether the others came close isn't known then, so this one can't be
            // compared with them.
            if threat.came != Came::Unknown {
                threat.came = Came::Close {
                    at: hit.at,
                    distance: distances.at(one.thing, hit.at),
                };
            }
            threat.answer = player.at(hit.at).copied();
        }
    }
    tried
}

fn ticks(seconds: f32) -> Ticks {
    (seconds * SECOND) as Ticks
}

/// When a part with one of these attacks first touched the player, also without doing
/// damage.
fn touched(events: &[Timed], thing: u32, threat: &Threat, attacks: &[u32]) -> Option<Ticks> {
    let during = threat.from.saturating_sub(EARLIEST)..=threat.until + EARLY;
    let first = events.partition_point(|timed| timed.at < *during.start());
    let events = events[first..].iter();
    events
        .take_while(|timed| during.contains(&timed.at))
        .find(|timed| match &timed.event {
            Event::Contact(contact) => {
                contact.victim == PLAYER
                    && contact.attacker == Some(thing)
                    && attacks.contains(&contact.attack)
            }
            _ => false,
        })
        .map(|timed| timed.at)
}

/// When a part gets to the player. It can last until `ends`, unless it flies on.
fn comes(window: &Window, thing: u32, from: Ticks, ends: Ticks, distances: &Track) -> Came {
    let mut closest: Option<(f32, Ticks)> = None;
    for (step, reach) in window.reach.iter().enumerate() {
        let at = from + ticks(step as f32 / REACH_RATE);
        if at >= ends && !window.flies_on() {
            break;
        }
        if *reach <= 0. {
            continue;
        }
        let Some(distance) = distances.at(thing, at) else {
            break;
        };
        if reach + BODY >= distance {
            let distance = Some(distance);
            return Came::Close { at, distance };
        }
        if closest.is_none_or(|(least, _)| distance < least) {
            closest = Some((distance, at));
        }
    }
    match closest {
        Some((distance, at)) => Came::Short { at, distance },
        // Without knowing better, it is dangerous as soon as it can hit.
        None => {
            let at = from + ticks(window.waits());
            Came::Close {
                at,
                distance: distances.at(thing, at),
            }
        }
    }
}

/// The attacks of a use with their parts that came out before something else began.
fn threats(one: &Use, moves: Option<&Moves>, distances: &Track) -> Tried {
    let mut attacks = Vec::new();
    let mut threats = Vec::new();
    let mut cut = false;
    for (i, played) in one.animations.iter().enumerate() {
        let is_link = moves.is_some_and(|moves| moves.is_link(played.id));
        if is_link || attack(played.id).is_none() {
            continue;
        }
        let place = attacks.len();
        attacks.push(*played);
        let ends = one.animations.get(i + 1).map_or(one.until, |next| next.at);
        let begins = |seconds: f32| played.at + ticks((seconds - played.from).max(0.));
        match moves.and_then(|moves| moves.parts(played.id)) {
            Some(parts) => {
                cut = parts.iter().any(|window| begins(window.from) >= ends);
                threats.extend(
                    parts
                        .iter()
                        .enumerate()
                        .map(|(part, window)| {
                            let from = begins(window.from);
                            let came = comes(window, one.thing, from, ends, distances);
                            let expected = match came {
                                Came::Close { at, .. } | Came::Short { at, .. } => at,
                                Came::Unknown => from,
                            };
                            Threat {
                                expected,
                                attack: place,
                                part,
                                from,
                                until: begins(window.until).min(ends),
                                is_melee: window.is_melee,
                                hit: None,
                                passing: None,
                                came,
                                answer: None,
                            }
                        })
                        .take_while(|threat| threat.from < ends),
                );
            }
            None => threats.push(Threat {
                attack: place,
                part: 0,
                from: played.at,
                until: ends,
                is_melee: false,
                expected: played.at,
                hit: None,
                passing: None,
                came: Came::Unknown,
                answer: None,
            }),
        }
    }
    Tried {
        attacks,
        threats,
        cut,
        ..Tried::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        contact::{Contact, contact},
        player::{Doing, Motion},
        record::Value,
    };
    use std::sync::LazyLock;

    const TENTH: Ticks = 1_000_000;

    fn window(from: f32, until: f32, attack: u32) -> Window {
        Window {
            from,
            until,
            attacks: vec![attack],
            reach: Vec::new(),
            is_melee: true,
        }
    }

    /// Two swings of a combo, a quick flurry, and a slow projectile.
    fn moves() -> Moves {
        let projectile = Window {
            is_melee: false,
            ..window(0.1, 0.2, 20)
        };
        Moves::new([
            (3000, vec![window(0.9, 1.1, 10)]),
            (3001, vec![window(1., 1.2, 11), window(2., 2.2, 12)]),
            (3002, vec![projectile]),
            (3003, vec![]),
        ])
    }

    #[test]
    fn a_version_that_is_avoided_in_another_way_is_told_apart() {
        let shot = Window {
            is_melee: false,
            ..window(2.5, 2.6, 20)
        };
        let swings = |at: [f32; 2]| at.map(|at| window(at, at + 0.1, 10)).to_vec();
        let chase = |speed, most| Chase {
            turns: vec![(0., 0.), (0.5, speed)],
            lunges: vec![(1., most)],
        };
        let usual = swings([0.5, 1.5]);
        let versions = [
            (usual.clone(), chase(120., 4.)),
            // Almost the same, and something shot after it.
            (
                [&swings([0.6, 1.6])[..], &[shot]].concat(),
                chase(100., 3.8),
            ),
            (swings([0.5, 1.72]), chase(120., 4.)),
            (vec![window(0.5, 0.6, 10)], chase(120., 4.)),
            (usual.clone(), chase(50., 4.)),
            (usual.clone(), chase(120., 3.)),
            // Like the one that turns slowly.
            (usual, chase(60., 4.)),
        ];
        let versions = (0..).map(|phase| 3000 + phase * 1_000_000).zip(versions);
        let (windows, chases): (Vec<_>, Vec<_>) = versions
            .map(|(id, (windows, chase))| ((id, windows), (id, chase)))
            .unzip();
        let moves = Moves::new(windows).with_chases(chases);
        let told = (0..7).map(|phase| moves.told_by(3000 + phase * 1_000_000));
        let own = |phase| Some(3000 + phase * 1_000_000);
        assert_eq!(
            told.collect::<Vec<_>>(),
            [own(0), own(0), own(2), own(3), own(4), own(5), own(4)]
        );
        // What it only has in the first phase is the same in all of them.
        assert_eq!(moves.told_by(9_003_000), Some(3000));
        let between = |phase| {
            let swings = [3000, 3000 + phase * 1_000_000].map(|id| moves.swings(id));
            Differs::between(&swings[0], &swings[1])
        };
        assert_eq!(between(2), [Differs::Time(1)]);
        assert_eq!(between(3), [Differs::Count]);
        assert_eq!(between(4), [Differs::Turns(1)]);
        assert_eq!(between(5), [Differs::Lunges(1)]);
    }

    /// A fight in which the player isn't looked at.
    fn fight<'a>(events: &'a [Timed], uses: &'a [Use]) -> Fight<'a> {
        static NOTHING: LazyLock<(History, Track)> = LazyLock::new(Default::default);
        Fight {
            events,
            uses,
            player: &NOTHING.0,
            distances: &NOTHING.1,
            strokes: &[],
        }
    }

    /// Everyone in these fights is the same boss, and picks act 1 every time.
    fn events(animations: &[(Ticks, i32)], hits: &[(Ticks, u32)]) -> (Vec<Timed>, Vec<Use>) {
        let mut events = Vec::new();
        for &(at, id) in animations {
            if id < 0 {
                events.push((
                    at,
                    Event::Act {
                        thing: 1,
                        act: 1,
                        distance: 0.,
                        angle: 0.,
                        memory: Vec::new(),
                    },
                ));
                continue;
            }
            events.push((
                at,
                Event::Animation {
                    thing: 1,
                    id,
                    from: 0.,
                    length: 5.,
                    over: false,
                },
            ));
        }
        events.extend(hits.iter().map(|&(at, attack)| {
            let hit = Contact {
                attack,
                ..contact(Some(1), PLAYER, 100)
            };
            (at, Event::Contact(hit))
        }));
        events.sort_by_key(|(at, _)| *at);
        let mut events: Vec<Timed> = events
            .into_iter()
            .map(|(at, event)| Timed {
                at: at * TENTH,
                event,
            })
            .collect();
        events.push(Timed {
            at: 100 * TENTH,
            event: Event::Mark(crate::attempt::Mark::Ended),
        });
        let uses = crate::uses::uses(&events);
        (events, uses)
    }

    /// Which part of which attack hit in each use, with the damage.
    fn hits(tried: &[Tried]) -> Vec<Vec<(usize, usize, i64)>> {
        tried
            .iter()
            .map(|one| {
                one.threats
                    .iter()
                    .filter_map(|threat| Some((threat.attack, threat.part, threat.hit?.damage)))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn swings_in_quick_succession_are_one_part() {
        // Morgott's a003_003029 and a003_003035.
        let flurry = [1.27, 1.5, 1.73, 1.97, 2.33].map(|from| window(from, from + 0.17, 1));
        let combo =
            [0.4, 1.1, 1.37, 1.63, 1.83, 2.5, 2.83].map(|from| window(from, from + 0.15, 1));
        let moves = Moves::new([(3029, flurry.to_vec()), (3035, combo.to_vec())]);
        let starts = |animation| -> Vec<f32> {
            let parts = moves.parts(animation).unwrap();
            parts.iter().map(|part| part.from).collect()
        };
        assert_eq!(starts(3029), [1.27]);
        assert_eq!(starts(3035), [0.4, 1.1, 2.5]);
        // Phase 2 has no windows of its own for it.
        assert_eq!(starts(1_003_029), [1.27]);
    }

    #[test]
    fn a_swing_is_apart_from_what_it_shoots() {
        // Morgott's a003_003009 leaves a fire behind each swing that erupts later.
        let fire = |from| Window {
            is_melee: false,
            ..window(from, from + 0.1, 11)
        };
        let moves = Moves::new([(
            3009,
            vec![window(1., 1.13, 10), fire(1.03), window(2., 2.13, 10)],
        )]);
        let hits_at = [(19, 11), (20, 10)];
        let (events, uses) = events(&[(0, -1), (0, 3009)], &hits_at);
        let tried = tried(fight(&events, &uses), |_| Some(&moves)).remove(0);
        let hits: Vec<_> = tried
            .threats
            .iter()
            .map(|threat| (threat.is_melee, threat.hit.map(|hit| hit.at / TENTH)))
            .collect();
        assert_eq!(hits, [(true, None), (false, Some(19)), (true, Some(20))]);
    }

    #[test]
    fn a_mark_that_goes_off_later_is_apart_from_what_hits_at_once() {
        // Morgott's a003_1003007 shoots both at the same time.
        let shot = |attack, reach| Window {
            reach,
            is_melee: false,
            ..window(2., 2.1, attack)
        };
        let mark = shot(21, [vec![0.; 105], vec![4.; 3]].concat());
        let moves = Moves::new([(3007, vec![mark, shot(20, vec![4.; 3])])]);
        let (events, uses) = events(&[(0, -1), (0, 3007)], &[(21, 20), (56, 21)]);
        let tried = tried(fight(&events, &uses), |_| Some(&moves)).remove(0);
        let hits = tried.threats.iter().map(|one| Some(one.hit?.at / TENTH));
        assert_eq!(hits.collect::<Vec<_>>(), [Some(21), Some(56)]);
    }

    #[test]
    fn only_parts_that_came_out_were_tried() {
        let moves = moves();
        // The second attack is cut off before its second swing by the next one.
        let (events, uses) = events(&[(0, -1), (0, 3000), (12, 3001), (30, -1), (30, 3003)], &[]);
        let tried = tried(fight(&events, &uses), |_| Some(&moves));
        let threats: Vec<_> = tried[0]
            .threats
            .iter()
            .map(|threat| (threat.attack, threat.part, threat.from / TENTH))
            .collect();
        assert_eq!(threats, [(0, 0, 9), (1, 0, 22)]);
        assert!(tried[1].threats.is_empty());
    }

    #[test]
    fn a_link_only_counts_when_it_can_hit() {
        let moves = Moves::new([
            (3000, vec![window(0.9, 1.1, 10)]),
            (20_005, vec![]),
            (20_007, vec![window(0.6, 0.7, 30)]),
        ]);
        let animations = [(0, -1), (0, 3000), (20, 20_005), (30, 1_020_007)];
        let (events, uses) = events(&animations, &[(37, 30)]);
        let attacks = |moves: Option<&Moves>| {
            let tried = tried(fight(&events, &uses), |_| moves).remove(0);
            let ids: Vec<i32> = tried.attacks.iter().map(|played| played.id).collect();
            (ids, hits(&[tried]).remove(0))
        };
        assert_eq!(
            attacks(Some(&moves)),
            (vec![3000, 1_020_007], vec![(1, 0, 100)])
        );
        // Without the game's files nobody knows which ones can.
        assert_eq!(attacks(None).0, [3000, 20_005, 1_020_007]);
    }

    #[test]
    fn a_projectile_belongs_to_the_act_that_shot_it() {
        let moves = moves();
        let (events, uses) = events(
            &[(0, -1), (0, 3002), (20, -1), (20, 3000)],
            &[(28, 20), (30, 10)],
        );
        let tried = tried(fight(&events, &uses), |_| Some(&moves));
        assert_eq!(hits(&tried), [vec![(0, 0, 100)], vec![(0, 0, 100)]]);
        assert_eq!(
            [&tried[0].struck, &tried[1].struck],
            [&[(0, Some(0))], &[(1, Some(0))]]
        );
    }

    #[test]
    fn an_explosion_belongs_to_the_attack_that_left_it() {
        // Morgott's a003_1003004 leaves a mark that explodes 3.5 s later, and so does the
        // attack that he does by then.
        let mark = Window {
            reach: [vec![0.; 105], vec![5.; 4]].concat(),
            is_melee: false,
            ..window(1., 1.1, 20)
        };
        let moves = Moves::new([(3004, vec![mark.clone()]), (3035, vec![mark])]);
        let animations = [(0, -1), (0, 3004), (35, -1), (35, 3035)];
        let (events, uses) = events(&animations, &[(45, 20), (80, 20)]);
        let tried = tried(fight(&events, &uses), |_| Some(&moves));
        let hits = tried.iter().map(|one| one.threats[0].hit);
        let hits: Vec<_> = hits.map(|hit| hit.map(|hit| hit.at / TENTH)).collect();
        assert_eq!(hits, [Some(45), Some(80)]);
    }

    #[test]
    fn several_hits_of_one_part_are_one_hit_with_all_their_damage() {
        let moves = moves();
        let (events, uses) = events(&[(0, -1), (0, 3001)], &[(10, 11), (11, 11), (21, 12)]);
        let tried = tried(fight(&events, &uses), |_| Some(&moves));
        assert_eq!(hits(&tried), [[(0, 0, 200), (0, 1, 100)]]);
        assert_eq!(tried[0].threats[0].hit.unwrap().at, 10 * TENTH);
    }

    #[test]
    fn a_weapon_does_not_hit_long_after_its_swing() {
        // The last swing of the second one has the attack of the first one, but isn't known.
        let moves = Moves::new([
            (3000, vec![window(0.9, 1.1, 10)]),
            (3001, vec![window(1., 1.2, 11)]),
        ]);
        let animations = [(0, -1), (0, 3000), (20, -1), (20, 3001)];
        let (events, uses) = events(&animations, &[(35, 10)]);
        let tried = tried(fight(&events, &uses), |_| Some(&moves));
        assert_eq!(hits(&tried), [vec![], vec![(0, 0, 100)]]);
    }

    #[test]
    fn a_grab_hits_when_it_catches_the_player() {
        let moves = moves();
        // It hurts them long after the swing, with an attack that no part has.
        let (mut events, uses) = events(&[(0, -1), (0, 3000)], &[(10, 10), (40, 99)]);
        let mut contacts = events
            .iter_mut()
            .filter_map(|timed| match &mut timed.event {
                Event::Contact(contact) => Some(contact),
                _ => None,
            });
        let grab = contacts.next().unwrap();
        (grab.damage, grab.landed, grab.stagger) = (0, false, 0);
        let hit = |events: &[Timed]| {
            let tried = tried(fight(events, &uses), |_| Some(&moves));
            tried[0].threats[0]
                .hit
                .map(|hit| (hit.at / TENTH, hit.damage))
        };
        assert_eq!(hit(&events), Some((10, 100)));
        // It is noted a little before the swing.
        let caught = events.iter_mut().find(|timed| timed.at == 10 * TENTH);
        caught.unwrap().at = 9 * TENTH - 700_000;
        assert_eq!(hit(&events), Some((8, 100)));
        // Nothing caught them.
        events.retain(|timed| timed.at != 9 * TENTH - 700_000);
        assert_eq!(hit(&events), Some((40, 100)));
    }

    #[test]
    fn a_hit_noted_early_belongs_to_the_part_that_follows() {
        let parts = vec![
            window(0.2, 0.3, 20),
            window(0.98, 1.1, 21),
            window(1.3, 1.4, 21),
        ];
        let moves = Moves::new([(3000, parts)]);
        let (events, uses) = events(&[(0, -1), (0, 3000)], &[(9, 21)]);
        let tried = tried(fight(&events, &uses), |_| Some(&moves));
        assert_eq!(hits(&tried), [[(0, 1, 100)]]);
    }

    #[test]
    fn an_attack_that_no_part_has_goes_to_what_was_going_on() {
        let moves = moves();
        let animations = [(0, -1), (0, 3001)];
        let (events, uses) = events(&animations, &[(5, 99), (15, 99)]);
        let known = tried(fight(&events, &uses), |_| Some(&moves));
        // Before anything of the attack could hit, then after its first swing.
        assert_eq!(known[0].struck, [(0, None), (1, Some(0))]);
        assert_eq!(hits(&known), [[(0, 0, 100)]]);
        // Without the game's files the attack is one part from its start.
        let unknown = tried(fight(&events, &uses), |_| None);
        assert_eq!(hits(&unknown), [[(0, 0, 200)]]);
        // A hit alone doesn't tell when the others came.
        assert_eq!(unknown[0].threats[0].came, Came::Unknown);
    }

    /// The player rolls at 2.0 s and otherwise walks. The boss is `metres` away.
    fn player(metres: i64) -> (History, Track) {
        let rolls = [(0, 1, Doing::Walking), (20, 2, Doing::Rolling)];
        let animations = rolls.map(|(at, id, _)| Timed {
            at: at * TENTH,
            event: Event::Animation {
                thing: PLAYER,
                id,
                from: 0.,
                length: 1.,
                over: false,
            },
        });
        let motion = |animation| {
            let (_, _, doing) = rolls.into_iter().find(|(_, id, _)| *id == animation)?;
            Some(Motion {
                doing,
                name: None,
                goes_on: false,
            })
        };
        let away = Timed {
            at: 0,
            event: Event::Changed {
                thing: 1,
                value: Value::Distance,
                detail: 0,
                now: metres * 100,
            },
        };
        (
            History::new(&animations, motion),
            Track::new(std::slice::from_ref(&away), Value::Distance),
        )
    }

    /// When the only part of an attack at 0 s got to the player, and what they did.
    fn met(window: Window, metres: i64) -> (Came, Option<Doing>) {
        let moves = Moves::new([(3000, vec![window])]);
        let (events, uses) = events(&[(0, -1), (0, 3000), (30, -1), (30, 3000)], &[]);
        let (player, distances) = player(metres);
        let fight = Fight {
            events: &events,
            uses: &uses,
            player: &player,
            distances: &distances,
            strokes: &[],
        };
        let threat = &tried(fight, |_| Some(&moves))[0].threats[0];
        (threat.came, threat.answer.map(|did| did.doing))
    }

    #[test]
    fn an_attack_comes_when_it_gets_as_far_as_the_player() {
        // It sweeps outwards from 1.8 s on, a metre in every tenth.
        let sweep = Window {
            reach: (0..12).map(|step| 1. + step as f32 / 3.).collect(),
            ..window(1.8, 2.2, 10)
        };
        let (came, did) = met(sweep.clone(), 1);
        assert!(matches!(came, Came::Close { at, .. } if at == 18 * TENTH));
        // The roll began 0.2 s after it, soon enough to be why it missed.
        assert_eq!(did, Some(Doing::Rolling));
        // Here it was over by then.
        let quick = Window {
            until: 1.9,
            ..sweep.clone()
        };
        assert_eq!(met(quick, 1).1, Some(Doing::Walking));
        // At 3 m, half a metre of which the body fills, it comes 0.15 s later.
        let (came, did) = met(sweep.clone(), 3);
        let Came::Close { at, .. } = came else {
            panic!("{came:?}");
        };
        assert!((19 * TENTH..20 * TENTH).contains(&at), "{at}");
        assert_eq!(did, Some(Doing::Rolling));
        let (came, did) = met(sweep, 8);
        assert!(matches!(came, Came::Short { distance: 8., .. }));
        assert_eq!(did, None, "nobody dodged it");
    }

    #[test]
    fn a_projectile_comes_when_it_has_flown_to_the_player() {
        let shot = Window {
            // Ten metres a second, and still there when the boss goes on.
            reach: (0..60).map(|step| step as f32 / 3.).collect(),
            ..window(1.5, 1.6, 10)
        };
        let (came, _) = met(shot, 18);
        let Came::Close { at, .. } = came else {
            panic!("{came:?}");
        };
        assert!((32 * TENTH..34 * TENTH).contains(&at), "{at}");
    }

    #[test]
    fn an_eruption_is_no_danger_before_it_goes_off() {
        let mark = Window {
            reach: [vec![0.; 105], vec![5.; 4]].concat(),
            is_melee: false,
            ..window(1., 1.1, 10)
        };
        let comes = |metres| match met(mark.clone(), metres).0 {
            Came::Close { at, .. } => Ok(at / TENTH),
            Came::Short { at, .. } => Err(at / TENTH),
            Came::Unknown => panic!("its reach is known"),
        };
        // Also for someone who stands right at the boss, or too far away.
        assert_eq!([comes(0), comes(3), comes(9)], [Ok(45), Ok(45), Err(45)]);
    }

    #[test]
    fn an_attack_reaches_as_far_as_it_ever_hit() {
        let short = Window {
            reach: vec![2.; 5],
            is_melee: true,
            ..window(1.9, 2., 10)
        };
        let moves = Moves::new([(3000, vec![short])]);
        let (events, uses) = events(&[(0, -1), (0, 3000)], &[]);
        let (player, distances) = player(6);
        let fight = Fight {
            events: &events,
            uses: &uses,
            player: &player,
            distances: &distances,
            strokes: &[],
        };
        let mut tried = tried(fight, |_| Some(&moves));
        let threat = &mut tried[0].threats[0];
        threat.learn(5., None, &player, |_| None);
        assert!(!threat.could_hit());
        threat.learn(6.5, None, &player, |_| None);
        assert!(threat.could_hit());
        assert_eq!(threat.answer.map(|did| did.doing), Some(Doing::Rolling));
    }
}
