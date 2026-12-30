//! The ways that a boss and the player went in a recorded fight, and the same ones
//! calculated from where they began.
use crate::{
    boss::{Boss, Build},
    moving::{Moves, PLAYER as PLAYER_ROOM, Playing, Stand, eased, wrapped},
    player::{Clip, Hands, Kind, Player},
    recorded::figure,
    swings::Figure,
    touch::{Limb, Moved, Push, Throw, carried},
};
use glam::Vec3;
use std::{collections::HashMap, f32::consts::PI, mem, ops::Range, sync::Arc};
use veyveytool_fights::{
    Ticks,
    contact::PLAYER,
    movement::Movement,
    record::{Event, Timed, Value},
};

/// Frames further apart than this, 0.1 s, don't follow each other.
const GAP: Ticks = 1_000_000;
const SECOND: f32 = 10_000_000.;

/// A boss and the player at the same time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub at: Ticks,
    pub boss: Figure,
    pub player: Figure,
    /// How far the origin of the recorded coordinates was from where it was at first.
    pub moved: Vec3,
}

impl Figure {
    pub fn stand(&self) -> Stand {
        Stand {
            place: self.place,
            facing: self.facing,
        }
    }
}

/// The frames in which both were seen. In long arenas the game moves the origin of its
/// coordinates now and then, which is taken back here.
pub fn together(movement: &Movement, thing: u32) -> Vec<Seen> {
    let mut moved = Vec3::ZERO;
    let mut before: Option<Seen> = None;
    let frames = movement.frames.iter().filter_map(|frame| {
        let of = |thing| frame.rows.iter().find(|row| row.thing == thing);
        let (boss, player) = (of(thing)?, of(PLAYER)?);
        let seen = Seen {
            at: frame.at,
            boss: figure(boss),
            player: figure(player),
            moved: Vec3::ZERO,
        };
        if let Some(before) = before.replace(seen)
            && seen.at - before.at < GAP
        {
            moved += origin(
                seen.boss.place - before.boss.place,
                seen.player.place - before.player.place,
            );
        }
        let still = |figure: Figure| Figure {
            place: figure.place - moved,
            ..figure
        };
        Some(Seen {
            boss: still(seen.boss),
            player: still(seen.player),
            moved,
            ..seen
        })
    });
    frames.collect()
}

/// The origin always moves by a multiple of this, in metres.
pub(crate) const ORIGIN_STEP: f32 = 8.;

/// How far the origin moved in a frame, in which these are the ways that the coordinates of
/// both went.
fn origin(boss: Vec3, player: Vec3) -> Vec3 {
    /// Nobody goes further than this in a frame.
    const FAR: f32 = 2.;
    let moved = ((boss + player) / 2. / ORIGIN_STEP).round() * ORIGIN_STEP;
    let is_moved = [boss, player].iter().all(|way| {
        let own = (way - moved).abs();
        own.x < FAR && own.z < FAR
    });
    match is_moved {
        true => moved,
        false => Vec3::ZERO,
    }
}

/// Each time that someone played an animation, as places in the frames.
fn plays(frames: &[Seen], of: impl Fn(&Seen) -> Figure) -> Vec<Range<usize>> {
    let mut plays: Vec<Range<usize>> = Vec::new();
    for (nth, frame) in frames.iter().enumerate() {
        let now = of(frame);
        let goes_on = nth.checked_sub(1).is_some_and(|before| {
            let earlier = of(&frames[before]);
            earlier.animation == now.animation
                && earlier.time <= now.time
                && follows(frames, before)
        });
        match plays.last_mut() {
            Some(play) if goes_on => play.end = nth + 1,
            _ => plays.push(nth..nth + 1),
        }
    }
    plays
}

/// Whether a frame has the next one right after it.
fn follows(frames: &[Seen], nth: usize) -> bool {
    frames[nth + 1].at - frames[nth].at <= GAP
}

/// What the game's files have about the ways of a boss and the player.
pub trait Files {
    fn build(&self) -> Build;

    /// `None` for an animation that the files don't have.
    fn boss(&self, animation: u32) -> Option<Arc<Moves>>;

    fn player(&self, animation: u32) -> Option<Arc<Clip>>;

    /// The point of the boss that the camera locks on to, in the space of its model.
    fn lock_point(&self, animation: u32, time: f32) -> Vec3;

    /// The parts of the boss that others touch, if it isn't one body as a whole. It has the
    /// same ones in every animation.
    fn limbs(&self, animation: u32, time: f32) -> Vec<Limb>;

    /// How an attack of the boss throws the player.
    fn throw(&self, attack: u32) -> Option<Throw>;

    /// How far an attack of the player pushes them back from the boss, in metres.
    fn recoil(&self, attack: u32) -> Option<f32>;
}

/// A hit of the player or the boss on the other one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Blow {
    at: Ticks,
    by_player: bool,
    /// In the game's attack parameters.
    attack: u32,
}

fn blows(events: &[Timed], thing: u32) -> Vec<Blow> {
    let blows = events.iter().filter_map(|Timed { at, event }| {
        let Event::Contact(contact) = event else {
            return None;
        };
        let by_player = match (contact.attacker?, contact.victim) {
            (PLAYER, victim) if victim == thing => true,
            (attacker, PLAYER) if attacker == thing => false,
            _ => return None,
        };
        (contact.player_table == by_player).then_some(Blow {
            at: *at,
            by_player,
            attack: contact.attack,
        })
    });
    blows.collect()
}

/// Whether the player was locked on to the boss at some time.
fn locks(events: &[Timed], thing: u32) -> impl Fn(Ticks) -> bool {
    let locks = events.iter().filter_map(|Timed { at, event }| match event {
        Event::Changed {
            thing: PLAYER,
            value: Value::LockedOn,
            now,
            ..
        } => Some((*at, *now == i64::from(thing))),
        _ => None,
    });
    let locks: Vec<(Ticks, bool)> = locks.collect();
    move |at| {
        let after = locks.partition_point(|(since, _)| *since <= at);
        after.checked_sub(1).is_some_and(|last| locks[last].1)
    }
}

/// One attack of the boss, with where both were in each of its frames by calculation.
#[derive(Clone, Debug, PartialEq)]
pub struct Course {
    /// Its frames. In the first one both were where they were recorded.
    pub frames: Range<usize>,
    pub boss: Vec<Stand>,
    pub player: Vec<Stand>,
}

/// Every attack of a boss in a fight, of which these are the events. What both did and when comes from the recording, as do
/// the way the stick was held, the hits and the height of the ground.
pub fn courses(frames: &[Seen], thing: u32, events: &[Timed], files: &impl Files) -> Vec<Course> {
    let is_locked_on = locks(events, thing);
    // Both need the same pose of the boss, which the files keep until the next one.
    let mut posing = Posing::default();
    let posed = frames.iter().enumerate().map(|(nth, seen)| {
        let point = match is_locked_on(seen.at) {
            true => files.lock_point(seen.boss.animation, seen.boss.time),
            false => Vec3::ZERO,
        };
        (point, posing.step(frames, nth, files))
    });
    let (points, limbs): (Vec<Vec3>, Vec<_>) = posed.unzip();
    let fight = Fight {
        frames,
        held: held(frames, &points, files, &is_locked_on),
        limbs,
        pushes: pushes(frames, files, &blows(events, thing)),
        points,
        files,
    };
    let attacks = plays(frames, |seen| seen.boss).into_iter();
    let attacks = attacks.filter_map(|play| fight.attack(play));
    let mut attacks = attacks.peekable();
    let mut courses = Vec::new();
    let mut both: Option<Both> = None;
    for nth in 0..frames.len() {
        both = match both.filter(|_| nth > 0 && follows(frames, nth - 1)) {
            Some(mut both) => fight.goes_on(&mut both, nth).then_some(both),
            None => None,
        };
        both = both.or_else(|| fight.begins(nth));
        let Some(both) = &mut both else { continue };
        // What was calculated so far only says what fades out under the next animation.
        both.boss.at = frames[nth].boss.stand();
        both.before = match nth > 0 && follows(frames, nth - 1) {
            true => frames[nth - 1].boss.stand(),
            false => both.boss.at,
        };
        both.player.at = frames[nth].player.stand();
        while let Some(attack) = attacks.next_if(|attack| attack.start <= nth) {
            if attack.start == nth {
                courses.extend(fight.course(both.clone(), attack));
            }
        }
    }
    courses
}

/// The frames of an attack as if the boss had done another `animation` from its first one on,
/// after what it did in the frame `before` that. Everything else stays as it was recorded.
/// `None` for an animation that the files don't have.
pub(crate) fn instead(
    before: Option<&Seen>,
    frames: &[Seen],
    animation: u32,
    files: &impl Files,
) -> Option<Vec<Seen>> {
    let first = frames.first()?;
    let begins = |boss: &Figure| {
        let playing = Playing::new(files.boss(boss.animation)?, boss.time);
        Some(Boss::new(files.build(), boss.stand(), playing))
    };
    let other = |seen: &Seen, stand: Stand| Seen {
        boss: Figure {
            place: stand.place.with_y(seen.boss.place.y),
            facing: stand.facing,
            animation,
            time: seen.boss.time,
        },
        ..*seen
    };
    let begun = other(first, first.boss.stand());
    // What it did before fades out under the animation.
    let before = before.filter(|before| first.at - before.at <= GAP);
    let mut boss = match before.and_then(|before| begins(&before.boss)) {
        Some(earlier) => earlier.play(files.boss(animation)?, first.boss.time),
        None => begins(&begun.boss)?,
    };
    boss.at = first.boss.stand();
    let later = frames.windows(2).map(|pair| {
        let [last, now] = pair else { unreachable!() };
        boss.step(now.boss.time, last.player.place);
        other(now, boss.at)
    });
    Some([begun].into_iter().chain(later).collect())
}

/// How the player held the stick in the step to a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    /// The way it pointed, from the way to the target while the player was locked on.
    stick: Option<f32>,
    is_locked_on: bool,
    pace: Pace,
}

/// How the player walks.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pace {
    /// How fast the animation runs, as a share of its usual speed.
    rate: f32,
    /// See [`Hands::stride`].
    stride: f32,
}

impl Pace {
    const FULL: Self = Self {
        rate: 1.,
        stride: 1.,
    };
}

/// Both at some moment of a fight.
#[derive(Clone, Debug)]
struct Both {
    boss: Boss,
    player: Player,
    /// Where the boss was a frame ago.
    before: Stand,
    /// The last hit that throws the player.
    push: Option<Push>,
}

/// Follows the limbs of a boss through a fight.
#[derive(Default)]
struct Posing {
    now: Vec<Limb>,
    /// How they were as the animation before ended, which fades out.
    under: Vec<Limb>,
}

impl Posing {
    /// Those that block in a frame.
    fn step(&mut self, frames: &[Seen], nth: usize, files: &impl Files) -> Vec<Moved> {
        let figure = frames[nth].boss;
        let mut limbs = files.limbs(figure.animation, figure.time);
        let earlier = nth.checked_sub(1).filter(|before| follows(frames, *before));
        let earlier = earlier.map(|before| frames[before].boss);
        let goes_on = earlier.is_some_and(|earlier| {
            earlier.animation == figure.animation && earlier.time <= figure.time
        });
        if !goes_on {
            self.under = match earlier {
                Some(_) => self.now.clone(),
                None => Vec::new(),
            };
        }
        let fades_in = files
            .boss(figure.animation)
            .map_or(0., |moves| moves.fades_in);
        if figure.time < fades_in && self.under.len() == limbs.len() {
            let share = eased(figure.time / fades_in);
            for (limb, under) in limbs.iter_mut().zip(&self.under) {
                for (end, under) in limb.shape.ends.iter_mut().zip(under.shape.ends) {
                    *end = under.lerp(*end, share);
                }
            }
        }
        let before = mem::replace(&mut self.now, limbs);
        if earlier.is_none() || before.len() != self.now.len() {
            return Vec::new();
        }
        let both = before.iter().zip(&self.now);
        let blocking = both.filter(|(_, now)| now.blocks);
        let moved = blocking.map(|(before, now)| Moved {
            before: before.shape,
            now: now.shape,
        });
        moved.collect()
    }
}

/// A hit that throws the player.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Thrown {
    by_player: bool,
    throw: Throw,
    /// How many seconds after the frame it is worked out in it begins.
    waits: f32,
}

/// The hits that throw the player, by the frames in which the game works out where to.
fn pushes(frames: &[Seen], files: &impl Files, blows: &[Blow]) -> HashMap<usize, Thrown> {
    /// The frames that a hit of the player takes until it is worked out, and the seconds
    /// after that.
    const LATE: usize = 2;
    const WAITS: f32 = 0.027;
    /// A boss that staggers within so many frames pushes nobody back.
    const STAGGERS: u32 = 8700;
    const SOON: usize = 9;
    /// The player reels at most this many frames after the hit, or one before it.
    const REELS_AFTER: usize = 7;
    const REELS_BEFORE: usize = 1;
    let frame_of = |blow: &Blow| {
        let after = frames.partition_point(|seen| seen.at <= blow.at);
        after.checked_sub(1)
    };
    let own = blows.iter().filter(|blow| blow.by_player);
    let own = own.filter_map(|blow| {
        let nth = frame_of(blow)?;
        let distance = files.recoil(blow.attack)?;
        let clip = files.player(frames[nth].player.animation)?;
        let recoils = clip.recoils.first()?;
        let staggers = (frames.iter().skip(nth).take(SOON))
            .any(|seen| seen.boss.animation % 100_000 == STAGGERS);
        if staggers || frames.get(nth + 1)?.player.time >= recoils.until {
            return None;
        }
        let share = clip.shares.first().map_or(1., |share| share.does);
        let thrown = Thrown {
            by_player: true,
            throw: Throw {
                distance: distance * share,
                holds: recoils.does,
                slows: 0.,
            },
            waits: WAITS,
        };
        Some((nth + LATE, thrown))
    });
    let reactions = plays(frames, |seen| seen.player).into_iter();
    let reactions = reactions.map(|play| play.start);
    let reactions =
        reactions.filter(|start| Kind::of(frames[*start].player.animation) == Kind::Reels);
    let taken = reactions.filter_map(|start| {
        let around = start.saturating_sub(REELS_AFTER)..=start + REELS_BEFORE;
        let blows = blows.iter().filter(|blow| !blow.by_player);
        let mut thrown = blows.filter_map(|blow| {
            let nth = frame_of(blow).filter(|nth| around.contains(nth))?;
            Some((nth.min(start), files.throw(blow.attack)?))
        });
        let (nth, throw) = thrown.next_back()?;
        let clip = files.player(frames[start].player.animation)?;
        let share = clip.shares.first().filter(|share| share.from <= 0.02);
        let thrown = Thrown {
            by_player: false,
            throw: Throw {
                distance: throw.distance * share.map_or(1., |share| share.does),
                ..throw
            },
            // It begins with the first whole frame of the reaction.
            waits: (frames[start].at - frames[nth].at) as f32 / SECOND + 1e-3,
        };
        Some((nth, thrown))
    });
    own.chain(taken).collect()
}

struct Fight<'a, F> {
    frames: &'a [Seen],
    held: Vec<Held>,
    /// The limbs of the boss that block.
    limbs: Vec<Vec<Moved>>,
    pushes: HashMap<usize, Thrown>,
    /// Where the camera was locked on to, in the space of the boss's model.
    points: Vec<Vec3>,
    files: &'a F,
}

impl<F: Files> Fight<'_, F> {
    /// The part of an animation of the boss that is an attack and wasn't cut short.
    fn attack(&self, play: Range<usize>) -> Option<Range<usize>> {
        const ATTACKS: Range<u32> = 3000..4000;
        const SHORTEST: usize = 10;
        /// In these, a grab or a critical hit puts the player somewhere.
        const PLACED: Range<u32> = 70_000..80_000;
        /// Nobody goes as far in a frame.
        const FAR: f32 = 2.;
        let frames = &self.frames[play.clone()];
        let first = frames[0].boss;
        let placed = (frames.iter()).position(|seen| PLACED.contains(&seen.player.animation));
        let until = play.start + placed.unwrap_or(frames.len());
        let is_whole = ATTACKS.contains(&(first.animation % 1_000_000))
            && first.time <= 0.1
            && until - play.start >= SHORTEST;
        let frames = &self.frames[play.start..until];
        let is_moved = frames.windows(2).any(|pair| {
            let way = pair[1].player.place - pair[0].player.place;
            way.with_y(0.).length() > FAR
        });
        (is_whole && !is_moved).then_some(play.start..until)
    }

    fn begins(&self, nth: usize) -> Option<Both> {
        let Seen { boss, player, .. } = self.frames[nth];
        let moves = self.files.boss(boss.animation)?;
        let clip = self.files.player(player.animation)?;
        let playing = Playing::new(moves, boss.time);
        Some(Both {
            before: boss.stand(),
            push: None,
            boss: Boss::new(self.files.build(), boss.stand(), playing),
            player: Player::new(player.stand(), clip, player.time),
        })
    }

    /// Goes on from the frame before. False when the files don't have what someone does.
    fn goes_on(&self, both: &mut Both, nth: usize) -> bool {
        let (before, now) = (&self.frames[nth - 1], &self.frames[nth]);
        let places = (both.boss.at, both.player.at.place);
        let (Some(next), true) = (
            self.next_clip(&both.player, before, now),
            self.boss_goes_on(&mut both.boss, before, now, places.1),
        ) else {
            return false;
        };
        both.boss.at.place.y = now.boss.place.y;

        let held = self.held[nth];
        let point = places.0.turned(self.points[nth - 1]);
        let target = (held.is_locked_on).then_some(places.0.place + point);
        let ahead = target.map_or(0., |target| both.player.at.facing_to(target));
        let hands = Hands {
            stick: held.stick.map(|stick| stick + ahead),
            target,
            stride: held.pace.stride,
        };
        // The time of an animation stands still while a hit is felt, but walking has none.
        let kind = Kind::of(before.player.animation);
        let seconds = match next.is_none() && !kind.is_on_foot() {
            true => now.player.time - before.player.time,
            false => (now.at - before.at) as f32 / SECOND * held.pace.rate,
        };
        let passed = (now.at - before.at) as f32 / SECOND;
        let mut way = both.player.go(seconds, hands, next);
        way += (both.push.as_mut()).map_or(Vec3::ZERO, |push| push.step(passed));
        if !both.boss.passes(passed) {
            way = self.blocked(nth, places, both.before, way);
        }
        both.before = places.0;
        both.player.at.place += way;
        if !both.player.kind().is_in_the_air() {
            both.player.at.place.y = now.player.place.y;
        }
        if both.player.kind() == Kind::Reels {
            both.player.at.facing = now.player.facing;
        }
        if let Some(Thrown {
            by_player,
            throw,
            waits,
        }) = self.pushes.get(&nth).copied()
        {
            let (boss, player) = (both.boss.at, both.player.at);
            both.push = Some(match by_player {
                true => Push::away(throw, player, boss.place, waits).back(),
                false => Push::away(throw, boss, player.place, waits),
            });
        }
        true
    }

    /// The part of the player's step to a frame that the boss lets them take. It goes by
    /// where both were in the frame before, and where the boss was in the one before that.
    fn blocked(
        &self,
        nth: usize,
        (boss, player): (Stand, Vec3),
        earlier: Stand,
        way: Vec3,
    ) -> Vec3 {
        let build = self.files.build();
        if build.is_one_body {
            return PLAYER_ROOM.stopped(player, way, build.room, boss.place);
        }
        let at = |nth: usize| self.frames[nth].at;
        let before = nth
            .checked_sub(2)
            .filter(|before| follows(self.frames, *before));
        let Some(before) = before else {
            return way;
        };
        let lasts = (at(nth) - at(nth - 1)) as f32 / (at(nth - 1) - at(before)).max(1) as f32;
        let limbs = self.limbs[nth - 1].iter();
        let limbs = limbs.map(|limb| limb.placed(&earlier, &boss));
        carried(player, way, limbs, lasts)
    }

    /// What the player goes over to, if anything. `None` when the files don't have it.
    fn next_clip(
        &self,
        player: &Player,
        before: &Seen,
        now: &Seen,
    ) -> Option<Option<(Arc<Clip>, f32)>> {
        let (old, new) = (before.player, now.player);
        let is_same = player.animation() == new.animation
            && (old.time <= new.time || player.kind().is_on_foot());
        if is_same {
            return Some(None);
        }
        let clip = self.files.player(new.animation)?;
        Some(Some((clip, new.time)))
    }

    fn boss_goes_on(&self, boss: &mut Boss, before: &Seen, now: &Seen, player: Vec3) -> bool {
        let (old, new) = (before.boss, now.boss);
        if (old.animation, true) == (new.animation, old.time <= new.time) {
            boss.step(new.time, player);
            return true;
        }
        let Some(moves) = self.files.boss(new.animation) else {
            return false;
        };
        *boss = boss.clone().play(moves, new.time);
        true
    }

    fn course(&self, mut both: Both, frames: Range<usize>) -> Option<Course> {
        let mut course = Course {
            frames: frames.clone(),
            boss: vec![both.boss.at],
            player: vec![both.player.at],
        };
        for nth in frames.skip(1) {
            if !self.goes_on(&mut both, nth) {
                return None;
            }
            course.boss.push(both.boss.at);
            course.player.push(both.player.at);
        }
        Some(course)
    }
}

/// How the stick was held, as far as the way that the player went and looked says it.
fn held(
    frames: &[Seen],
    points: &[Vec3],
    files: &impl Files,
    is_locked_on: impl Fn(Ticks) -> bool,
) -> Vec<Held> {
    const NOTHING: Held = Held {
        stick: None,
        is_locked_on: false,
        pace: Pace::FULL,
    };
    let mut held = vec![NOTHING; frames.len()];
    let mut side: Option<f32> = None;
    for play in plays(frames, |seen| seen.player) {
        let first = &frames[play.start];
        let kind = Kind::of(first.player.animation);
        // The step to the first frame after it still belongs to it.
        let steps = play.start + 1..(play.end + 1).min(frames.len());
        let to_target = |nth: usize| {
            let Seen { boss, player, .. } = &frames[nth];
            let target = boss.place + boss.stand().turned(points[nth]);
            player.stand().facing_to(target)
        };
        if kind.is_on_foot() {
            // What they do on foot decides the step to its first frame already.
            let from = (play.start.checked_sub(1)).filter(|before| follows(frames, *before));
            let steps = from.map_or(steps.start, |_| play.start)..steps.end;
            for nth in steps {
                let before = nth - 1;
                let locked_on = is_locked_on(frames[before].at) && kind != Kind::Sprints;
                let sideways = own_side(first.player.animation).filter(|_| locked_on);
                let stick = match sideways {
                    Some(own) => {
                        let near = |side: &f32| wrapped(side - own).abs() < SIDE;
                        let seen = went(frames, files, before).filter(near);
                        side = seen.or(side.filter(near)).or(Some(own));
                        let way = frames[before].player.facing + side.unwrap_or(own);
                        way - to_target(before)
                    }
                    None => {
                        side = None;
                        let facing = frames[nth].player.facing;
                        let from = if locked_on { to_target(before) } else { 0. };
                        facing - from
                    }
                };
                held[nth] = Held {
                    stick: Some(stick),
                    is_locked_on: locked_on,
                    pace: match stood(frames, files, nth) {
                        true => Pace {
                            rate: 1.,
                            stride: 0.,
                        },
                        false => pace(frames, files, &play, nth),
                    },
                };
            }
            continue;
        }
        side = None;
        let Some(clip) = files.player(first.player.animation) else {
            continue;
        };
        let is_locked_on = is_locked_on(first.at);
        // The first way shows once they could turn, and the later one at the end.
        let turned = play.clone().skip(1).find(|nth| {
            let time = frames[*nth].player.time;
            time >= clip.starts_until() + 0.02
        });
        let facing = |nth: usize| frames[nth].player.facing;
        let begun = facing(turned.unwrap_or(play.end - 1));
        let later = facing((play.end - 1).max(play.start + 1) - 1);
        for nth in steps {
            let is_beginning = frames[nth - 1].player.time < clip.starts_until() + 1e-3;
            let way = if is_beginning { begun } else { later };
            let from = if is_locked_on { to_target(nth - 1) } else { 0. };
            held[nth] = Held {
                stick: Some(way - from),
                is_locked_on,
                pace: Pace::FULL,
            };
        }
    }
    held
}

/// Someone who walks to a side goes at most this far beside it, in radians.
const SIDE: f32 = 65. * std::f32::consts::PI / 180.;

/// The side that an animation walks to, from the way the player looks.
fn own_side(animation: u32) -> Option<f32> {
    let is_walk = Kind::of(animation) == Kind::Walks;
    let sides = [0., PI, -PI / 2., PI / 2.];
    sides
        .get(animation as usize % 100)
        .copied()
        .filter(|_| is_walk)
}

/// Whether the player was so close to the boss that it could have been in the way.
fn is_near(seen: &Seen, files: &impl Files) -> bool {
    let reach = files.build().room.radius + PLAYER_ROOM.radius;
    let way = seen.boss.place - seen.player.place;
    way.with_y(0.).length() < reach + 0.2
}

/// The side that the player went to in the step from a frame, from the way they looked.
/// `None` where it can't be told.
fn went(frames: &[Seen], files: &impl Files, nth: usize) -> Option<f32> {
    /// Slower than this, in metres per second, is no walk to a side.
    const SLOW: f32 = 0.5;
    let (from, to) = (&frames[nth], &frames[nth + 1]);
    if is_near(from, files) || is_near(to, files) {
        return None;
    }
    let way = to.player.place - from.player.place;
    let seconds = (to.at - from.at) as f32 / SECOND;
    let is_walk = way.with_y(0.).length() > SLOW * seconds;
    is_walk.then(|| wrapped(way.x.atan2(way.z) - from.player.facing))
}

/// How the player walked around a frame of an animation. The game mixes a slow and a fast
/// animation by how far the stick is pushed: both the length of the steps and the time that
/// they take.
fn pace(frames: &[Seen], files: &impl Files, play: &Range<usize>, nth: usize) -> Pace {
    const AROUND: usize = 4;
    /// A pace this close to the usual one can't be told from it.
    const USUAL: f32 = 0.97;
    /// The number of a fast animation is this much higher.
    const FASTER: u32 = 100;
    let around = (nth - play.start).min((play.end - 1).saturating_sub(nth));
    let around = around.clamp(1, AROUND);
    let first = nth.saturating_sub(around).max(play.start);
    let last = (nth + around).min(play.end - 1);
    let animation = frames[play.start].player.animation;
    if last <= first || Kind::of(animation) != Kind::Walks {
        return Pace::FULL;
    }
    let time = frames[last].player.time - frames[first].player.time;
    let rate = time * SECOND / (frames[last].at - frames[first].at) as f32;
    // The steps of an animation: how far they go and how long they take.
    let steps = |animation| {
        let clip = files.player(animation)?;
        let motion = clip.moves.motion.as_ref()?;
        let way = clip.moves.step(0., motion.duration).way.length();
        Some((way, motion.duration))
    };
    let slow = match animation % 1000 >= FASTER {
        true => animation - FASTER,
        false => animation,
    };
    let (Some(own), Some(slow), Some(fast)) = (steps(animation), steps(slow), steps(slow + FASTER))
    else {
        return Pace::FULL;
    };
    let is_fast = animation % 1000 >= FASTER;
    if rate <= 0. || (is_fast && rate > USUAL) || slow.1 <= fast.1 {
        return Pace::FULL;
    }
    let part = ((slow.1 - own.1 / rate) / (slow.1 - fast.1)).clamp(0., 1.);
    Pace {
        rate,
        stride: (slow.0 + (fast.0 - slow.0) * part) / own.0,
    }
}

/// Whether the player stood still by themselves in the step to a frame.
fn stood(frames: &[Seen], files: &impl Files, nth: usize) -> bool {
    const STILL: f32 = 0.005;
    let way = frames[nth].player.place - frames[nth - 1].player.place;
    way.with_y(0.).length() < STILL && !is_near(&frames[nth], files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{capsule::Capsule, moving::Room};
    use glam::Vec4;
    use veyveytool_fights::{
        contact::Contact,
        movement::{Field, Frame, Row},
    };
    use veyveytool_havok::RootMotion;

    const BOSS: u32 = 3;
    const STANDS: u32 = 0;
    const WALKS: u32 = 20_000;
    const RUNS: u32 = 20_100;
    const STRIKES: u32 = 30_000;
    const REELS: u32 = 5_000;
    const ATTACKS: u32 = 3_000;
    const STAGGERS: u32 = 8_700;
    /// Another version of the attack, in which the boss turns 4° in a frame.
    const TURNS: u32 = 1_003_000;
    /// 0.02 s.
    const FRAME: Ticks = 200_000;

    /// A boss that stands still, with one limb around its middle.
    struct Still;

    fn ahead(way: f32, duration: f32) -> Moves {
        Moves {
            motion: Some(RootMotion {
                duration,
                samples: vec![Vec4::ZERO, Vec4::new(0., 0., -way, 0.)],
            }),
            ..Moves::default()
        }
    }

    impl Files for Still {
        fn build(&self) -> Build {
            Build {
                turns: 0.,
                room: Room {
                    radius: 0.5,
                    height: 2.,
                },
                is_one_body: false,
            }
        }

        fn boss(&self, animation: u32) -> Option<Arc<Moves>> {
            let turns = crate::moving::During {
                from: 0.,
                until: 9.,
                does: 200.,
            };
            let moves = match animation {
                TURNS => Moves {
                    turns: vec![turns],
                    ..Moves::default()
                },
                _ => Moves::default(),
            };
            Some(Arc::new(moves))
        }

        fn player(&self, animation: u32) -> Option<Arc<Clip>> {
            // A walk goes 1 m in 1 s, and a run 2 m in 0.5 s.
            let mut moves = match animation {
                WALKS => ahead(1., 1.),
                RUNS => ahead(2., 0.5),
                _ => Moves::default(),
            };
            moves.repeats = Kind::of(animation).repeats();
            let always = |does| crate::moving::During {
                from: 0.,
                until: 9.,
                does,
            };
            Some(Arc::new(Clip {
                animation,
                moves: Arc::new(moves),
                recoils: vec![always(0.1)],
                shares: vec![always(0.5)],
                ..Clip::default()
            }))
        }

        fn lock_point(&self, _: u32, _: f32) -> Vec3 {
            Vec3::ZERO
        }

        fn limbs(&self, _: u32, _: f32) -> Vec<Limb> {
            let shape = Capsule {
                ends: [Vec3::ZERO, Vec3::Y * 2.],
                radius: 0.5,
            };
            vec![Limb {
                shape,
                blocks: true,
            }]
        }

        fn throw(&self, _: u32) -> Option<Throw> {
            Some(Throw {
                distance: 2.,
                holds: 0.1,
                slows: 0.,
            })
        }

        fn recoil(&self, _: u32) -> Option<f32> {
            Some(2.)
        }
    }

    /// The player 3 m in front of a boss that attacks, looking at it, for 0.6 s. Both play
    /// an animation from each of some frames on.
    fn fight(boss: &[(usize, u32)], player: &[(usize, u32)]) -> Vec<Seen> {
        let figure = |plays: &[(usize, u32)], nth: usize, place, facing| {
            let play = plays.iter().rfind(|(from, _)| *from <= nth);
            let (from, animation) = *play.unwrap();
            Figure {
                place,
                facing,
                animation,
                time: (nth - from) as f32 * 0.02,
            }
        };
        let frames = (0..30).map(|nth| Seen {
            at: nth as Ticks * FRAME,
            boss: figure(boss, nth, Vec3::ZERO, 0.),
            player: figure(player, nth, Vec3::Z * 3., PI),
            moved: Vec3::ZERO,
        });
        frames.collect()
    }

    fn contact(nth: Ticks, attacker: u32, victim: u32) -> Timed {
        Timed {
            at: nth * FRAME,
            event: Event::Contact(Contact {
                attacker: Some(attacker),
                victim,
                attack: 1,
                player_table: attacker == PLAYER,
                landed: true,
                damage: 1,
                stamina_damage: 0,
                stagger: 0,
                hp_before: None,
                caller: 0,
                switches: 0,
                record: Vec::new(),
            }),
        }
    }

    /// How far from the boss the player is at the end of its only attack.
    fn ends(frames: &[Seen], events: &[Timed]) -> f32 {
        let courses = courses(frames, BOSS, events, &Still);
        assert_eq!(courses.len(), 1);
        courses[0].player.last().unwrap().place.z
    }

    #[test]
    fn hits_push_both_ways() {
        let near = |found: f32, expected: f32| {
            assert!((found - expected).abs() < 1e-3, "{found} isn't {expected}");
        };
        // Half of the 2 m that the attack of the player has take effect.
        let strikes = [(0, STRIKES)];
        let own = [contact(10, PLAYER, BOSS)];
        near(ends(&fight(&[(0, ATTACKS)], &strikes), &own), 4.);
        // A boss that staggers from it pushes nobody back. Its attack ends there.
        let staggers = fight(&[(0, ATTACKS), (15, STAGGERS)], &strikes);
        near(ends(&staggers, &own), 3.);
        // The boss throws the player as soon as they reel, and half as far for the same reason.
        let reels = fight(&[(0, ATTACKS)], &[(0, STANDS), (12, REELS)]);
        near(ends(&reels, &[contact(10, BOSS, PLAYER)]), 4.);
        // Someone else's hits don't count.
        near(ends(&reels, &[contact(10, 7, PLAYER)]), 3.);
    }

    #[test]
    fn another_version_goes_after_where_the_player_was_recorded() {
        // They stand to its right for ten frames of the attack, and to its left after that.
        let mut frames = fight(&[(0, STANDS), (10, ATTACKS)], &[(0, STANDS)]);
        for (nth, seen) in frames.iter_mut().enumerate() {
            seen.boss.place = Vec3::X * 5.;
            seen.boss.facing = 0.;
            let side = if nth < 20 { 1. } else { -1. };
            seen.player.place = seen.boss.place + seen.boss.stand().turned(Vec3::X * 3. * side);
        }
        let (before, attack) = frames.split_at(10);
        let other = instead(before.last(), attack, TURNS, &Still).unwrap();
        assert_eq!(other[0].boss.stand(), attack[0].boss.stand());
        for (nth, wanted) in [(5, 20.), (10, 40.), (15, 20.)] {
            let turned = other[nth].boss.facing.to_degrees().abs();
            assert!((turned - wanted).abs() < 5., "{turned} at {nth}");
        }
        let still = |seen: &Seen| (seen.at, seen.player, seen.boss.place, seen.boss.time);
        assert!(other.iter().map(still).eq(attack.iter().map(still)));
        assert!(other.iter().all(|seen| seen.boss.animation == TURNS));
    }

    #[test]
    fn a_limb_stops_a_player_who_runs() {
        // 0.6 s at 4 m/s would take them into the boss. It is as thick as they are together
        // away: 0.5 m and 0.45 m.
        let frames = fight(&[(0, ATTACKS)], &[(0, RUNS)]);
        let frames: Vec<Seen> = frames
            .into_iter()
            .map(|mut seen| {
                let gone = seen.at as f32 / SECOND * 4. * 0.981;
                seen.player.place.z = (3. - gone).max(0.95);
                seen
            })
            .collect();
        let end = ends(&frames, &[]);
        assert!((end - 0.95).abs() < 1e-3, "{end}");
    }

    #[test]
    fn the_rate_tells_how_far_the_stick_is_pushed() {
        // The run plays at 0.8 times its speed, so a step takes 0.5 / 0.8 = 0.625 s. That is
        // three quarters of the way from the 1 s of a walk to the 0.5 s of a run, and so the
        // step is 1.75 m long instead of 2 m.
        let mut frames = fight(&[(0, ATTACKS)], &[(0, RUNS)]);
        for seen in &mut frames {
            seen.player.time *= 0.8;
        }
        let pace = pace(&frames, &Still, &(0..20), 10);
        assert!((pace.rate - 0.8).abs() < 1e-3, "{pace:?}");
        assert!((pace.stride - 0.875).abs() < 1e-3, "{pace:?}");
    }

    #[test]
    fn a_moved_origin_moves_nobody() {
        // Both walk 0.1 m a frame. The origin moves by 16 m along `x`, and later the player
        // alone is put somewhere else.
        let places = [(1., 2.), (1.1, 2.1), (17.2, 18.2), (17.3, 26.3)];
        let frames = places.iter().enumerate().map(|(nth, (boss, player))| {
            let row = |thing, x| {
                let mut row = Row::new(thing);
                row.set_f32(Field::X, x);
                row
            };
            Frame {
                at: nth as Ticks * 160_000,
                skipped: 0,
                rows: vec![row(PLAYER, *player), row(BOSS, *boss)],
            }
        });
        let movement = Movement {
            frames: frames.collect(),
            damaged: 0,
            cut_off: false,
        };
        let seen = together(&movement, BOSS);
        let near = |found: f32, expected: f32| (found - expected).abs() < 1e-3;
        for (seen, (boss, player)) in
            seen.iter()
                .zip([(1., 2.), (1.1, 2.1), (1.2, 2.2), (1.3, 10.3)])
        {
            assert!(
                near(seen.boss.place.x, boss) && near(seen.player.place.x, player),
                "{seen:?}"
            );
        }
    }
}
