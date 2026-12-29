//! What a boss's attacks could do to the player, and what they did.
use crate::{
    Ticks,
    contact::PLAYER,
    gaps::{self, Near, Passing, Stroke},
    player::{Did, History},
    record::{Event, Timed},
    track::Track,
    uses::{Played, Use, attack, can_be_link, during},
};
use std::collections::HashMap;

const SECOND: f32 = 10_000_000.;
/// Stretches in which an attack can hit belong to the same part when they begin
/// this close together, in seconds. Mostly one dodge avoids all of them. A flurry
/// is one part as well, even when it goes on for longer than a dodge protects. What
/// is shot is never the same part as a swing, because it can land much later.
pub const SAME_PART: f32 = 0.4;
/// Those that begin this close together are one swing, such as with both hands.
const SAME_SWING: f32 = 0.1;
/// A projectile hits at most this long after the act that shot it.
const IN_THE_AIR: Ticks = 15 * 10_000_000;
/// A hit can be noted this much before the part that did it, because hits have
/// the time their frame began and animations the time it ended.
const EARLY: Ticks = 500_000;
/// Some hits are noted even earlier, in recorded fights by up to 0.08 s.
const EARLIEST: Ticks = 900_000;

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

    /// How long after `from` it can hit first. Something that was left behind can wait before
    /// it erupts.
    fn waits(&self) -> Ticks {
        let first = self.reach.iter().position(|metres| *metres > 0.);
        (first.unwrap_or(0) as f32 / REACH_RATE * SECOND) as Ticks
    }

    /// Whether it still can hit once the boss does something else.
    fn flies_on(&self) -> bool {
        self.reach.len() as f32 > (self.until - self.from) * REACH_RATE + 2.
    }

    fn add(&mut self, other: Self) {
        let later = ((other.from - self.from) * REACH_RATE).round().max(0.) as usize;
        if self.reach.is_empty() || other.reach.is_empty() {
            self.reach.clear();
        } else {
            let all = self.reach.len().max(later + other.reach.len());
            self.reach.resize(all, 0.);
            for (mine, other) in self.reach[later..].iter_mut().zip(&other.reach) {
                *mine = mine.max(*other);
            }
        }
        self.until = self.until.max(other.until);
        self.attacks.extend(other.attacks);
    }
}

/// Which swing of a part it was that hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Swing {
    /// Counted from 1.
    pub nth: usize,
    /// How many the part has.
    pub of: usize,
}

/// One swing of a part: when it can hit first, in seconds into the animation, and
/// what it hits with.
#[derive(Clone, Debug, PartialEq)]
struct Start {
    at: f32,
    attacks: Vec<u32>,
}

/// When every animation of a boss can hit, from the game's files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moves {
    parts: HashMap<i32, Vec<Window>>,
    /// The swings of each part.
    swings: HashMap<i32, Vec<Vec<Start>>>,
    /// When the boss can begin something else, in seconds.
    over: HashMap<i32, f32>,
}

impl Moves {
    /// `windows` is every animation with all stretches in which it can hit.
    pub fn new(windows: impl IntoIterator<Item = (i32, Vec<Window>)>) -> Self {
        let mut moves = Self::default();
        for (animation, windows) in windows {
            let (parts, swings) = join(windows).into_iter().unzip();
            moves.parts.insert(animation, parts);
            moves.swings.insert(animation, swings);
        }
        moves
    }

    /// `over` is from when on the boss can pick another act in each animation, in
    /// seconds.
    pub fn with_ends(mut self, over: impl IntoIterator<Item = (i32, f32)>) -> Self {
        self.over.extend(over);
        self
    }

    /// Seconds between the last part of an animation and when the boss can go on
    /// with another act. `None` when it can't hit.
    pub fn rest(&self, animation: i32) -> Option<f32> {
        let parts = self.parts(animation)?.iter();
        let last = parts.map(|part| part.until).max_by(f32::total_cmp)?;
        let over = of(&self.over, animation)?;
        Some((over - last).max(0.))
    }

    /// The parts of an animation: separate threats, each with something to avoid.
    /// `None` when it isn't in the game's files.
    pub fn parts(&self, animation: i32) -> Option<&[Window]> {
        of(&self.parts, animation).map(Vec::as_slice)
    }

    /// Whether an animation is only there to link two attacks, because it can't hit.
    pub fn is_link(&self, animation: i32) -> bool {
        can_be_link(animation) && self.parts(animation).is_some_and(<[_]>::is_empty)
    }

    /// Which swing of a part hit with `attack` that many seconds into the animation, the
    /// first one that can if it was too early for all of them.
    /// `None` when the part is a single swing, and for what is shot, which can still
    /// be on its way when the next one follows.
    fn swing(&self, animation: i32, part: usize, attack: u32, seconds: f32) -> Option<Swing> {
        if self.parts(animation)?.get(part)?.flies_on() {
            return None;
        }
        let swings = of(&self.swings, animation)?.get(part)?;
        let has = |swing: &Start| swing.attacks.contains(&attack);
        let hit = |swing: &Start| swing.at <= seconds && has(swing);
        let last = swings.iter().rposition(hit);
        let nth = last.or_else(|| swings.iter().position(has))? + 1;
        let of = swings.len();
        (of > 1).then_some(Swing { nth, of })
    }
}

/// What is known about an animation. Another phase often only has some animations of
/// its own.
fn of<T>(known: &HashMap<i32, T>, animation: i32) -> Option<&T> {
    known
        .get(&animation)
        .or_else(|| known.get(&attack(animation)?))
}

/// The parts of an animation in order, each with its swings.
fn join(windows: Vec<Window>) -> Vec<(Window, Vec<Start>)> {
    let (swung, shot) = windows.into_iter().partition(|window| window.is_melee);
    let mut parts = join_alike(swung);
    parts.extend(join_alike(shot));
    parts.sort_by(|(a, _), (b, _)| a.from.total_cmp(&b.from));
    parts
}

/// The parts of what is all swung or all shot.
fn join_alike(mut windows: Vec<Window>) -> Vec<(Window, Vec<Start>)> {
    windows.sort_by(|a, b| a.from.total_cmp(&b.from));
    let mut parts: Vec<(Window, Vec<Start>)> = Vec::new();
    let mut last = f32::NEG_INFINITY;
    for window in windows {
        let same = window.from - last <= SAME_PART;
        last = window.from;
        let start = Start {
            at: window.from,
            attacks: window.attacks.clone(),
        };
        match parts.last_mut() {
            Some((part, swings)) if same || window.from <= part.until => {
                part.add(window);
                match swings.last_mut() {
                    Some(swing) if start.at - swing.at <= SAME_SWING => {
                        swing.attacks.extend(start.attacks);
                    }
                    _ => swings.push(start),
                }
            }
            _ => parts.push((window, vec![start])),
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

    /// For how long the player had been doing what they did when it came, in
    /// seconds. Negative when they only began afterwards.
    pub fn lead(&self) -> Option<f32> {
        let (Some(did), Came::Close { at, .. }) = (self.answer, self.came) else {
            return None;
        };
        Some((at as f32 - did.at as f32) / SECOND)
    }

    /// Whether it would have missed anyway if the player hadn't rolled, backstepped or
    /// jumped.
    pub fn was_dodged_for_nothing(&self) -> bool {
        /// Someone who is that close to being hit can't tell that they aren't, in metres.
        const CLOSE: f32 = 0.2;
        let dodged = self.answer.is_some_and(|did| did.doing.is_dodge());
        let clear = self.passing.filter(|one| one.near != Near::Unclear);
        let far = clear.is_some_and(|one| one.undodged > CLOSE);
        self.hit.is_none() && dodged && far
    }

    /// How long after it came out it hit, if it wasn't what came out that hit but
    /// something that it shot or left behind.
    pub fn delay(&self) -> Option<Ticks> {
        let hit = self.hit?.at;
        (!self.is_melee && hit > self.until + EARLY).then(|| hit - self.from)
    }

    /// Notes what other uses told about it, unless it hit: that it can hit as far
    /// as `metres`, and that it does so some time after it came out.
    pub fn learn(
        &mut self,
        metres: f32,
        delay: Option<Ticks>,
        player: &History,
        away: impl Fn(Ticks) -> Option<f32>,
    ) {
        if self.hit.is_some() {
            return;
        }
        // In another phase the same attack can shoot something.
        let delay = delay.filter(|_| !self.is_melee);
        let (at, distance, close) = match (self.came, delay) {
            (Came::Unknown, _) => return,
            (Came::Close { distance, .. }, Some(delay)) => {
                let at = self.from + delay;
                (at, away(at).or(distance), true)
            }
            (Came::Close { .. }, None) => return,
            (Came::Short { at, distance }, delay) => {
                let at = delay.map_or(at, |delay| self.from + delay);
                let distance = delay.and_then(|_| away(at)).unwrap_or(distance);
                (at, Some(distance), distance <= metres)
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
    /// Which swing hit first, if the part has several and that can be told.
    pub swing: Option<Swing>,
}

impl Hit {
    fn add(hit: &mut Option<Self>, at: Ticks, damage: i32, swing: Option<Swing>) {
        let hit = hit.get_or_insert(Self {
            at,
            damage: 0,
            swing,
        });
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
    /// Hits that none of the parts explains.
    pub other: Option<Hit>,
    /// All of its hits, as places among all contacts of the fight that hit the player, with
    /// the place of the part that did it.
    pub struck: Vec<(usize, Option<usize>)>,
    /// Whether something else began before the last attack was over with its parts.
    pub cut: bool,
}

impl Tried {
    pub fn hit(&self) -> bool {
        self.other.is_some() || self.threats.iter().any(|threat| threat.hit.is_some())
    }

    /// Whether anything came out that could have hit the player.
    pub fn could_hit(&self) -> bool {
        self.other.is_some() || self.threats.iter().any(Threat::could_hit)
    }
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
                                    && threat.from + window.waits() <= *at + EARLIEST
                            },
                        )
                })?;
                Some((one, place))
            });
        let swing = named.and_then(|(one, place)| {
            let threat = &tried[one].threats[place];
            let played = tried[one].attacks[threat.attack];
            let since = (*at + EARLY).saturating_sub(played.at) as f32 / SECOND;
            moves(attacker)?.swing(played.id, threat.part, contact.attack, played.from + since)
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
        let hit = match part {
            Some(place) => &mut one.threats[place].hit,
            None => &mut one.other,
        };
        Hit::add(hit, caught.unwrap_or(*at), contact.damage, swing);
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

/// When a part with one of these attacks first touched the player, also without doing
/// damage.
fn touched(events: &[Timed], thing: u32, threat: &Threat, attacks: &[u32]) -> Option<Ticks> {
    let during = threat.from.saturating_sub(EARLY)..=threat.until + EARLY;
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
        let at = from + (step as f32 / REACH_RATE * SECOND) as Ticks;
        if at >= ends && !window.flies_on() {
            break;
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
        None => Came::Close {
            at: from,
            distance: distances.at(thing, from),
        },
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
        let begins = |seconds: f32| played.at + ((seconds - played.from).max(0.) * SECOND) as Ticks;
        match moves.and_then(|moves| moves.parts(played.id)) {
            Some(parts) => {
                cut = parts.iter().any(|window| begins(window.from) >= ends);
                threats.extend(
                    parts
                        .iter()
                        .enumerate()
                        .map(|(part, window)| {
                            let from = begins(window.from);
                            Threat {
                                attack: place,
                                part,
                                from,
                                until: begins(window.until).min(ends),
                                is_melee: window.is_melee,
                                hit: None,
                                passing: None,
                                came: comes(window, one.thing, from, ends, distances),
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
        assert!(!tried[1].could_hit());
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
        let moves = moves();
        // The boss does the same again after a stagger, without having picked an act.
        let animations = [(0, -1), (0, 3000), (20, 8000), (30, 3000)];
        let (events, uses) = events(&animations, &[(40, 10)]);
        let tried = tried(fight(&events, &uses), |_| Some(&moves));
        assert!(!tried[0].hit());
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
        // Nothing caught them.
        events.retain(|timed| timed.at != 10 * TENTH);
        assert_eq!(hit(&events), Some((40, 100)));
    }

    #[test]
    fn a_hit_of_a_flurry_tells_which_swing_it_was() {
        let flurry = vec![
            window(0.1, 0.2, 20),
            // Both hands at once.
            window(0.4, 0.9, 20),
            window(0.4, 0.9, 21),
            window(0.7, 0.8, 22),
        ];
        // The second of two shots can come before the first one lands.
        let shots = [0.1, 0.4].map(|from| Window {
            reach: vec![9.; 60],
            is_melee: true,
            ..window(from, from, 30)
        });
        let moves = Moves::new([
            (3000, flurry),
            (3001, vec![window(0.1, 0.2, 40)]),
            (3002, shots.into()),
        ]);
        let swing = |animation: i32, after: Ticks, attack: u32| {
            let (events, uses) = events(&[(10, -1), (10, animation)], &[(10 + after, attack)]);
            let tried = tried(fight(&events, &uses), |_| Some(&moves));
            let hit = tried[0].threats[0].hit.unwrap();
            hit.swing.map(|swing| (swing.nth, swing.of))
        };
        assert_eq!(swing(3000, 1, 20), Some((1, 3)));
        assert_eq!(swing(3000, 5, 21), Some((2, 3)));
        assert_eq!(swing(3000, 7, 22), Some((3, 3)));
        assert_eq!(
            swing(3000, 8, 20),
            Some((2, 3)),
            "it goes on under the third"
        );
        assert_eq!(swing(3001, 1, 40), None);
        assert_eq!(swing(3002, 5, 30), None);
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
        let swing = tried[0].threats[1].hit.unwrap().swing;
        assert_eq!(swing, Some(Swing { nth: 1, of: 2 }));
    }

    #[test]
    fn an_attack_that_no_part_has_goes_to_what_was_going_on() {
        let moves = moves();
        let animations = [(0, -1), (0, 3001)];
        let (events, uses) = events(&animations, &[(5, 99), (15, 99)]);
        let known = tried(fight(&events, &uses), |_| Some(&moves));
        // Before anything of the attack could hit, then after its first swing.
        assert!(known[0].other.is_some());
        assert_eq!(hits(&known), [[(0, 0, 100)]]);
        // Without the game's files the attack is one part from its start.
        let unknown = tried(fight(&events, &uses), |_| None);
        assert_eq!(hits(&unknown), [[(0, 0, 200)]]);
        assert!(unknown[0].other.is_none());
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
        assert!((threat.lead().unwrap() + 0.1).abs() < 0.001);
    }
}
