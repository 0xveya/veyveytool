//! What the swings of a recorded fight did, and where everything was.
use crate::{
    body::{PARTS, Protection},
    capsule::Capsule,
    courses::{self, ORIGIN_STEP, Seen, together},
    moving::Stand,
    swings::{self, Figure, Files, Frame, Strike, Swing, striking, turn_on, unseen},
    turning::{Turn, Turning},
};
use glam::{Mat4, Vec2, Vec3};
use std::{
    collections::{HashMap, HashSet},
    ops::{Range, RangeInclusive},
};
use veyveytool_fights::{
    Ticks,
    attacks::EARLIEST,
    contact::PLAYER,
    gaps::Passed,
    movement::{Field, Movement, Row},
    player::History,
    uses,
};

pub(crate) fn figure(row: &Row) -> Figure {
    Figure {
        place: Vec3::from([Field::X, Field::Y, Field::Z].map(|field| row.get_f32(field))),
        facing: row.get_f32(Field::Angle),
        animation: row.get(Field::Animation),
        time: row.get_f32(Field::AnimationTime),
    }
}

/// How the player was in the last frame before the dodge that goes on at `at`, if one does.
fn undodged(movement: &Movement, history: &History, at: Ticks, block: u32) -> Option<Figure> {
    let dodge = history.at(at).filter(|did| did.doing.is_dodge())?;
    let begun = movement.frames.partition_point(|frame| frame.at < dodge.at);
    let before = &movement.frames[begun.checked_sub(1)?];
    let mut rows = before.rows.iter();
    let player = rows.find(|row| row.thing == PLAYER && row.get(Field::Block) == block)?;
    Some(figure(player))
}

/// Every swing of someone in a fight that could have come close to the player.
pub fn passed(
    movement: &Movement,
    thing: u32,
    files: &impl Files,
    turning: Turning,
    history: &History,
) -> Vec<Passed> {
    let frames = movement.frames.iter().filter_map(|frame| {
        let of = |thing| frame.rows.iter().find(|row| row.thing == thing);
        let (boss, player) = (of(thing)?, of(PLAYER)?);
        // Places can only be compared in the same part of the map.
        let block = player.get(Field::Block);
        (boss.get(Field::Block) == block).then(|| Frame {
            at: frame.at,
            boss: figure(boss),
            player: figure(player),
            protection: Protection(player.get(Field::ActionLow)),
            undodged: undodged(movement, history, frame.at, block),
        })
    });
    let frames: Vec<Frame> = frames.collect();
    let swings = swings::swings(&frames, files, turning).into_iter();
    let passed = swings.map(|swing| Passed {
        thing,
        from: swing.from,
        until: swing.until,
        animation: swing.animation,
        attack: swing.attack,
        gap: swing.gap,
        gap_to_all: swing.gap_to_all,
        gap_undodged: swing.gap_undodged,
        angle: swing.angle,
    });
    passed.collect()
}

/// Both bodies at one moment of a recorded fight, as far as they can be drawn. Places are in
/// the coordinates that the fight began with.
#[derive(Clone, Debug)]
pub struct Posed {
    pub at: Ticks,
    pub boss: Figure,
    /// From the space of its model to the world.
    pub place: Mat4,
    pub turns: Vec<Turn>,
    /// What it hits with, or will hit with next in its animation.
    pub weapons: Vec<Weapon>,
    pub player: [Capsule; PARTS.len()],
    /// Where the player stands.
    pub feet: Vec3,
    /// Everyone and everything else, by their numbers.
    pub others: Vec<(u32, Vec3)>,
}

/// What a boss hits with in one strike.
#[derive(Clone, Debug, PartialEq)]
pub struct Weapon {
    /// The place of the strike in the animation.
    pub strike: usize,
    /// Seconds of the animation until it can hit, or 0 while it can.
    pub wait: f32,
    pub shape: Vec<Capsule>,
}

/// The strikes that can hit at `time`, or else the next ones and how long they take.
fn wielded(strikes: &[Strike], time: f32) -> (f32, Vec<usize>) {
    let at = |time: f32| {
        let mut found = striking(strikes, time, time);
        // The others only keep a slot.
        found.retain(|place| strikes[*place].attack != 0);
        found
    };
    let now = at(time);
    if !now.is_empty() {
        return (0., now);
    }
    let later = strikes.iter().filter(|strike| strike.attack != 0);
    let later = later.map(|strike| strike.from).filter(|from| *from > time);
    let next = later.reduce(f32::min);
    next.map_or((0., Vec::new()), |next| (next - time, at(next)))
}

/// Both in a frame in which the boss is turned like this, without anyone else.
fn pose(seen: &Seen, turns: Vec<Turn>, files: &impl Files) -> Posed {
    let Seen {
        at, boss, player, ..
    } = *seen;
    let place = boss.placed(files, &player);
    let (wait, strikes) = wielded(files.strikes(boss.animation), boss.time);
    let weapons = strikes.into_iter().map(|strike| {
        let shape = files.hitboxes(boss.animation, strike, boss.time, &turns);
        Weapon {
            strike,
            wait,
            shape: shape.into_iter().map(|one| one.placed(&place)).collect(),
        }
    });
    Posed {
        at,
        boss,
        place,
        weapons: weapons.collect(),
        turns,
        player: player.body(files),
        feet: player.place,
        others: Vec::new(),
    }
}

/// Every frame from one moment until another in which someone and the player were seen.
/// `turning` is how the boss was before the fight.
pub fn posed(
    movement: &Movement,
    thing: u32,
    files: &impl Files,
    mut turning: Turning,
    during: &RangeInclusive<Ticks>,
) -> Vec<Posed> {
    let mut recorded = movement.frames.iter();
    let mut last = None;
    let frames = together(movement, thing).into_iter();
    let frames = frames.take_while(|seen| seen.at <= *during.end());
    let frames = frames.filter_map(|seen| {
        let Seen { at, moved, .. } = seen;
        let now = (at, [seen.boss, seen.player]);
        // How it is turned depends on everything before.
        turn_on(&mut turning, files, last.replace(now), now);
        if at < *during.start() {
            return None;
        }
        let rows = recorded.find(|frame| frame.at == at).map(|one| &one.rows);
        let others = rows.into_iter().flatten();
        let others = others.filter(|row| row.thing != thing && row.thing != PLAYER);
        Some(Posed {
            others: others
                .map(|row| (row.thing, figure(row).place - moved))
                .collect(),
            ..pose(&seen, turning.turns(), files)
        })
    });
    frames.collect()
}

/// An attack as it would have gone if the boss had done another version of it from the same
/// place, while the player did the same.
#[derive(Clone, Debug)]
pub struct Instead {
    pub frames: Vec<Posed>,
    /// How close its swings would have come to the player.
    pub swings: Vec<Swing>,
}

/// The attack that someone did from one moment until another, with `animation` instead of its
/// own version. `turning` is how the boss was before the fight. `None` when it wasn't seen or
/// the files don't have that version.
pub fn instead(
    movement: &Movement,
    thing: u32,
    files: &(impl Files + courses::Files),
    mut turning: Turning,
    (during, animation): (Range<Ticks>, u32),
) -> Option<Instead> {
    let seen = together(movement, thing);
    let number = |animation: u32| uses::attack(animation as i32);
    let is_it = |seen: &Seen| number(seen.boss.animation) == number(animation);
    let from = seen.partition_point(|seen| seen.at < during.start);
    let from = from + seen[from..].iter().position(is_it)?;
    let (before, frames) = seen.split_at(from);
    let own = frames[0].boss.animation;
    let goes_on = |seen: &&Seen| seen.at < during.end && seen.boss.animation == own;
    let count = frames.iter().take_while(goes_on).count();
    let frames = courses::instead(before.last(), &frames[..count], animation, files)?;

    let both = |seen: &Seen| (seen.at, [seen.boss, seen.player]);
    let mut last = None;
    for seen in before {
        turn_on(&mut turning, files, last.replace(both(seen)), both(seen));
    }
    let mut recorded = movement.frames.iter();
    let safe = frames.iter().map(|seen| {
        let mut rows = recorded.find(|frame| frame.at == seen.at)?.rows.iter();
        let player = rows.find(|row| row.thing == PLAYER)?;
        Some(Frame {
            at: seen.at,
            boss: seen.boss,
            player: seen.player,
            protection: Protection(player.get(Field::ActionLow)),
            undodged: None,
        })
    });
    let safe: Vec<Frame> = safe.flatten().collect();
    let swings = swings::swings(&safe, files, turning.clone());
    let posed = frames.iter().map(|seen| {
        turn_on(&mut turning, files, last.replace(both(seen)), both(seen));
        pose(seen, turning.turns(), files)
    });
    Some(Instead {
        frames: posed.collect(),
        swings,
    })
}

/// How often a [`Track`] has a place: as often as the game has a frame of an animation.
const STEPS: f32 = 30.;
const SECOND: f32 = 10_000_000.;

/// Where the player was during an attack, seen by the boss: how far to its right and how far
/// ahead of it, in metres. It goes by the time of the animation. After the attack it is seen
/// from where the boss was at the end of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// When it begins, in steps of the animation.
    first: usize,
    places: Vec<Vec2>,
    /// How the boss stood at each of them until the end of the attack.
    boss: Vec<Stand>,
    /// Each time that something hit the player, with the time of the animation and where
    /// they were.
    hits: Vec<(Ticks, f32, Vec2)>,
}

/// An attack to follow the player in.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub animation: u32,
    pub from: Ticks,
    /// When the boss did something else.
    pub until: Ticks,
    /// How long to go on, as something that was shot can still fly.
    pub over: Ticks,
}

impl Track {
    /// `frames` are all of the fight, and `hits` is when the player was hit in it.
    pub fn new(frames: &[Seen], span: Span, hits: &[Ticks]) -> Option<Self> {
        let begun = frames.partition_point(|seen| seen.at < span.from);
        let frames = &frames[begun..];
        let is_it = |seen: &&Seen| seen.at < span.until && seen.boss.animation == span.animation;
        let begun = frames.iter().position(|seen| is_it(&seen))?;
        let frames = &frames[begun..];
        let count = frames.iter().take_while(is_it).count();
        let last = &frames[count - 1];
        let later = frames[count..].iter().map(|seen| {
            let time = last.boss.time + (seen.at - last.at) as f32 / SECOND;
            (seen, time, &last.boss)
        });
        let during = frames[..count].iter();
        let during = during.map(|seen| (seen, seen.boss.time, &seen.boss));
        let all = during.chain(later);
        let all = all.take_while(|(seen, ..)| seen.at <= span.over);
        let all = all.map(|(seen, time, boss)| (seen.at, time, boss.sees(seen.player.place)));
        let all: Vec<(Ticks, f32, Vec2)> = all.collect();

        let first = (all[0].1 * STEPS).ceil() as usize;
        let mut places: Vec<Vec2> = Vec::new();
        let mut boss: Vec<Stand> = Vec::new();
        let mut before = 0;
        for now in 0..all.len() {
            let ((_, from, last), (_, until, place)) = (all[before], all[now]);
            loop {
                let next = (first + places.len()) as f32 / STEPS;
                if next > until {
                    break;
                }
                let long = until - from;
                let part = if long > 0. { (next - from) / long } else { 1. };
                let part = part.clamp(0., 1.);
                places.push(last.lerp(place, part));
                if now < count {
                    let [last, now] = [before, now].map(|nth| frames[nth].boss.stand());
                    boss.push(last.between(now, part));
                }
            }
            before = now;
        }
        // A hit is noted a bit before the frame in which it shows, which can be the first one.
        let hits = hits
            .iter()
            .filter(|hit| (span.from.saturating_sub(EARLIEST)..=span.over).contains(*hit));
        let hits = hits.filter_map(|&hit| {
            let (_, time, place) = all.iter().find(|(at, ..)| *at >= hit)?;
            Some((hit, *time, *place))
        });
        Some(Self {
            first,
            places,
            boss,
            hits: hits.collect(),
        })
    }

    /// The steps from the beginning of the attack until some time of it, or its end if that is
    /// earlier. Each has how the boss stood and where the player was.
    fn steps(&self, until: f32) -> impl Iterator<Item = (usize, Stand, Vec2)> {
        let steps = self.boss.iter().zip(&self.places).enumerate();
        let steps = steps.map(|(nth, (boss, place))| (self.first + nth, *boss, *place));
        steps.take_while(move |(step, ..)| *step as f32 <= until * STEPS)
    }

    /// The steps that both have until some time of the attack, first of this one and then of the
    /// other.
    fn shared(&self, other: &Self, until: f32) -> impl Iterator<Item = [(Stand, Vec2); 2]> {
        let mut others = other.steps(until).peekable();
        self.steps(until).filter_map(move |(step, boss, place)| {
            while others.next_if(|(other, ..)| *other < step).is_some() {}
            let (_, other, there) = others.next_if(|(other, ..)| *other == step)?;
            Some([(boss, place), (other, there)])
        })
    }

    /// How far the ways in two tries of an attack are apart until some time of it, in metres on
    /// average: those of the player as the boss sees them, and those of the boss itself.
    /// `None` when they never go on at the same time.
    pub fn apart(&self, other: &Self, until: f32) -> Option<f32> {
        let mut shared = self.shared(other, until).peekable();
        // As if the boss was at the same place in both at first.
        let [(own, _), (there, _)] = shared.peek()?;
        let joined = own.matrix() * there.matrix().inverse();
        let both = shared.map(|[(boss, place), (other, there)]| {
            let way = joined.transform_point3(other.place) - boss.place;
            place.distance(there) + way.x.hypot(way.z)
        });
        let (count, all) = both.fold((0, 0.), |(count, all), one| (count + 1, all + one));
        (count > 0).then_some(all / count as f32)
    }

    /// Whether the player could have stood to the boss here as in `other` all the time: whether
    /// `is_known` says of each of these places that they once were there.
    pub fn fits(&self, other: &Self, is_known: impl Fn(Vec3) -> bool) -> bool {
        let mut shared = self.shared(other, f32::INFINITY).peekable();
        shared.peek().is_some()
            && shared.all(|[(boss, _), (_, place)]| {
                is_known(boss.matrix().transform_point3(unseen(place)))
            })
    }

    /// Where the player was at some time of the animation. `None` before and after all that
    /// was recorded of it.
    pub fn at(&self, time: f32) -> Option<Vec2> {
        /// Seconds until an animation is seen for the first time.
        const LATE: f32 = 0.1;
        let first = self.first as f32 / STEPS;
        if time < first {
            return self
                .places
                .first()
                .filter(|_| first - time <= LATE)
                .copied();
        }
        let step = time * STEPS - self.first as f32;
        let place = self.places.get(step as usize)?;
        let next = self.places.get(step as usize + 1).unwrap_or(place);
        Some(place.lerp(*next, step.fract()))
    }

    /// The time of the animation at which a hit shows, with where the player was.
    pub fn hit(&self, at: Ticks) -> Option<(f32, Vec2)> {
        let hit = self.hits.iter().find(|(hit, ..)| *hit == at);
        hit.map(|&(_, time, place)| (time, place))
    }
}

/// The ground on which someone was.
#[derive(Clone, Debug, Default)]
pub struct Walked {
    /// The squares that are close to it.
    squares: HashSet<[i32; 2]>,
    last: Option<[i32; 2]>,
}

impl Walked {
    /// How long the sides of a square are, in metres.
    const SIDE: f32 = 0.5;
    /// How many squares from where someone was are close to that, about a metre.
    const NEAR: i32 = 2;

    fn square(place: Vec3) -> [i32; 2] {
        [place.x, place.z].map(|along| (along / Self::SIDE).floor() as i32)
    }

    pub fn add(&mut self, place: Vec3) {
        let square = Self::square(place);
        if self.last.replace(square) == Some(square) {
            return;
        }
        let near = -Self::NEAR..=Self::NEAR;
        for x in near.clone() {
            let along = near.clone().map(|z| [square[0] + x, square[1] + z]);
            self.squares.extend(along);
        }
    }

    /// Whether a place that has to be moved by so many squares is close to it.
    fn is_near(&self, place: Vec3, by: [i32; 2]) -> bool {
        let [x, z] = Self::square(place);
        self.squares.contains(&[x + by[0], z + by[1]])
    }
}

/// Where a boss began something before it attacked first, by its NPC parameter and the
/// animation. It enters most fights the same way.
pub type Marks = HashMap<(u32, u32), Vec3>;

/// The marks of a boss with this NPC parameter in `frames`, up to its first attack.
pub fn marks(frames: &[Seen], param: u32, attacks: Ticks) -> Marks {
    let mut marks = Marks::new();
    for seen in frames.iter().take_while(|seen| seen.at <= attacks) {
        let mark = marks.entry((param, seen.boss.animation));
        mark.or_insert(seen.boss.place);
    }
    marks
}

/// The ground on which the player was in several fights in the same arena. The coordinates of
/// each can begin somewhere else.
#[derive(Clone, Debug, Default)]
pub struct Arena {
    /// Those of fights that are known to belong together.
    grounds: Vec<(Marks, Walked)>,
    /// Which of them a fight is in, and by how many squares it is moved there.
    fights: HashMap<i64, (usize, [i32; 2])>,
}

impl Arena {
    /// How far everything is moved from `marks` to `others`.
    fn moved(marks: &Marks, others: &Marks) -> Option<Vec3> {
        /// A boss is at most this far from where it was the other time, in metres.
        const SAME: f32 = 0.05;
        let mut both = marks.iter().filter_map(|(what, place)| {
            let way = *others.get(what)? - *place;
            let moved = (way / ORIGIN_STEP).round() * ORIGIN_STEP;
            ((way - moved).abs().max_element() < SAME).then_some(moved)
        });
        both.next()
    }

    pub fn add(&mut self, fight: i64, marks: &Marks, walked: &Walked) {
        let mut grounds = self.grounds.iter().enumerate();
        let found = grounds.find_map(|(nth, (others, _))| Some((nth, Self::moved(marks, others)?)));
        let (nth, moved) = found.unwrap_or_else(|| {
            self.grounds.push(Default::default());
            (self.grounds.len() - 1, Vec3::ZERO)
        });
        let by = [moved.x, moved.z].map(|along| (along / Walked::SIDE).round() as i32);
        let (others, all) = &mut self.grounds[nth];
        for (what, place) in marks {
            others.entry(*what).or_insert(*place + moved);
        }
        let squares = walked.squares.iter();
        let squares = squares.map(|square| [square[0] + by[0], square[1] + by[1]]);
        all.squares.extend(squares);
        self.fights.insert(fight, (nth, by));
    }

    /// Whether the player was close to a place of one of the fights, in any of them.
    pub fn is_near(&self, fight: i64, place: Vec3) -> bool {
        let found = self.fights.get(&fight);
        found.is_some_and(|(nth, by)| self.grounds[*nth].1.is_near(place, *by))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_fights::{
        player::{Doing, Motion},
        record::{Event, Timed},
    };

    #[test]
    fn a_dodge_begins_where_the_player_was_a_frame_before() {
        // They walk along `x` for four frames and roll twice, in the third and the fourth.
        let row = |x: f32, block| {
            let mut row = Row::new(PLAYER);
            row.set_f32(Field::X, x);
            row.set(Field::Block, block);
            row
        };
        let frames = [1., 2., 3., 4.].into_iter().enumerate();
        let frames = frames.map(|(nth, x)| veyveytool_fights::movement::Frame {
            at: 10 * nth as Ticks,
            skipped: 0,
            rows: vec![row(x, 7)],
        });
        let movement = Movement {
            frames: frames.collect(),
            damaged: 0,
            cut_off: false,
        };
        let plays = |at, id| Timed {
            at,
            event: Event::Animation {
                thing: PLAYER,
                id,
                from: 0.,
                length: 1.,
                over: false,
            },
        };
        let events = [plays(0, 0), plays(20, 1), plays(30, 1)];
        let history = History::new(&events, |id| {
            Some(Motion {
                doing: [Doing::Walking, Doing::Rolling][id as usize],
                name: None,
                goes_on: false,
            })
        });
        let from = |at, block| {
            let before = undodged(&movement, &history, at, block);
            before.map(|figure| figure.place.x)
        };
        assert_eq!(
            [10, 20, 30, 40].map(|at| from(at, 7)),
            [None, Some(2.), Some(3.), Some(3.)]
        );
        // It can't be compared with places in another part of the map.
        assert_eq!(from(20, 8), None);
    }

    #[test]
    fn a_track_is_what_the_boss_sees_of_the_player() {
        use std::f32::consts::PI;
        const ATTACK: u32 = 3000;
        let seen = |at: Ticks, animation, boss: [f32; 3], player: [f32; 2]| {
            let [x, z, facing] = boss;
            let figure = |x, z| Figure {
                place: Vec3::new(x, 0., z),
                ..Figure::default()
            };
            Seen {
                at: at * 1_000_000,
                boss: Figure {
                    facing,
                    animation,
                    // It was somewhere else in the animation before when it began.
                    time: at as f32 / 10. - 0.1,
                    ..figure(x, z)
                },
                player: figure(player[0], player[1]),
                moved: Vec3::ZERO,
            }
        };
        let frames = [
            seen(0, 0, [0., 0., 0.], [9., 9.]),
            // It looks along `z`, where `x` is to the right as the coordinates are
            // left-handed. The player walks past it on that side.
            seen(1, ATTACK, [0., 0., 0.], [2., 3.]),
            seen(2, ATTACK, [0., 0., 0.], [2., 1.]),
            // It turns towards them.
            seen(3, ATTACK, [0., 0., PI / 2.], [2., 1.]),
            // The next attack takes it somewhere else.
            seen(4, 3001, [50., 0., 0.], [3., 1.]),
            seen(5, 3001, [60., 0., 0.], [4., 1.]),
        ];
        let span = Span {
            animation: ATTACK,
            from: 0,
            until: 4_000_000,
            over: 4_500_000,
        };
        // Noted right before the third frame of the attack, in which they are ahead.
        let hit = 2_900_000;
        // Another one was noted before the first frame of the attack.
        let early = 500_000;
        let span = Span {
            from: 1_000_000,
            ..span
        };
        let track = Track::new(&frames, span, &[early, hit, 6_000_000]).unwrap();
        let is = |place: Option<Vec2>, x: f32, y: f32| {
            assert!(
                place.is_some_and(|place| place.distance(Vec2::new(x, y)) < 1e-4),
                "{place:?} isn't at {x} {y}"
            );
        };
        is(track.at(0.), 2., 3.);
        is(track.at(0.05), 2., 2.);
        is(track.at(0.1), 2., 1.);
        is(track.at(0.2), -1., 2.);
        is(track.at(0.3), -1., 3.);
        assert_eq!(track.at(0.4), None);
        let (time, place) = track.hit(hit).unwrap();
        assert!((time - 0.2).abs() < 1e-5);
        is(Some(place), -1., 2.);
        let (time, place) = track.hit(early).unwrap();
        assert_eq!(time, 0.);
        is(Some(place), 2., 3.);
        assert_eq!(track.hit(6_000_000), None);
    }

    #[test]
    fn two_tries_are_compared_as_if_the_boss_began_at_the_same_place() {
        use std::f32::consts::PI;
        // The boss goes 1 m ahead in each of three steps, and the player stands in the world.
        // Everything can be somewhere else and turned around.
        let track = |player: [f32; 2], faster: f32, turned: bool| {
            let around = |x: f32, z: f32| match turned {
                true => Vec3::new(50. - x, 0., 70. - z),
                false => Vec3::new(x, 0., z),
            };
            let frames = (0..4).map(|nth| {
                let time = nth as f32 / STEPS;
                Seen {
                    at: nth * 333_334,
                    boss: Figure {
                        place: around(0., nth as f32 * faster),
                        facing: if turned { PI } else { 0. },
                        animation: 3000,
                        time,
                    },
                    player: Figure {
                        place: around(player[0], player[1]),
                        ..Figure::default()
                    },
                    moved: Vec3::ZERO,
                }
            });
            let span = Span {
                animation: 3000,
                from: 0,
                until: 2_000_000,
                over: 2_000_000,
            };
            Track::new(&frames.collect::<Vec<_>>(), span, &[]).unwrap()
        };
        let one = track([2., 5.], 1., false);
        let apart = |other: &Track, until: f32| one.apart(other, until).unwrap();
        assert!(apart(&track([2., 5.], 1., true), 9.) < 1e-3);
        // 3 m further to the right all the time.
        assert!((apart(&track([5., 5.], 1., true), 9.) - 3.).abs() < 1e-3);
        // A boss that goes twice as far is 0, 1, 2 and 3 m away, and as much closer to them.
        let faster = track([2., 5.], 2., true);
        assert!((apart(&faster, 9.) - 3.).abs() < 1e-3);
        assert!((apart(&faster, 1.1 / STEPS) - 1.).abs() < 1e-3);

        // They stood at (5, 5) there, which is (5, 5) here as well when it began at once.
        let mut known = Walked::default();
        known.add(Vec3::new(5., 0., 4.2));
        assert!(one.fits(&track([5., 5.], 1., true), |place| {
            known.is_near(place, [0; 2])
        }));
        assert!(!one.fits(&track([2., 5.], 1., true), |place| {
            known.is_near(place, [0; 2])
        }));
        // The boss came 3 m closer to them there than here, where they had to go to (2, 2).
        let mut known = Walked::default();
        known.add(Vec3::new(2., 0., 5.));
        assert!(!one.fits(&faster, |place| known.is_near(place, [0; 2])));
        (2..5).for_each(|z| known.add(Vec3::new(2., 0., z as f32)));
        assert!(one.fits(&faster, |place| known.is_near(place, [0; 2])));
        // Another one that is seen only later began where the boss is by then.
        let late = Track {
            first: 1,
            places: one.places[1..].to_vec(),
            boss: one.boss[1..].to_vec(),
            hits: Vec::new(),
        };
        assert!(apart(&late, 9.) < 1e-3);
    }

    #[test]
    fn fights_share_their_ground_wherever_their_coordinates_begin() {
        const ENTERS: u32 = 20_000;
        let fight = |animation, boss: [f32; 2], player: [f32; 2]| {
            let place = |[x, z]: [f32; 2]| Vec3::new(x, 1., z);
            let seen = |at, animation, boss| Seen {
                at,
                boss: Figure {
                    place: place(boss),
                    animation,
                    ..Figure::default()
                },
                player: Figure::default(),
                moved: Vec3::ZERO,
            };
            // It attacks from where the player is, which is somewhere else each time.
            let frames = [seen(0, animation, boss), seen(5, 3000, player)];
            let mut walked = Walked::default();
            walked.add(place(player));
            (marks(&frames, 1, 4), walked)
        };
        let mut arena = Arena::default();
        let all = [
            fight(ENTERS, [8.57, -12.46], [0.7, -2.2]),
            // The same place in coordinates that begin 32 m and 40 m away.
            fight(ENTERS, [40.56, -52.47], [42., -60.]),
            // Here the boss was somewhere else already.
            fight(ENTERS, [3., 4.], [0.7, -2.2]),
            // Nothing tells where this was.
            fight(2002, [8.57, -12.46], [20., 20.]),
        ];
        for (id, (marks, walked)) in (0..).zip(&all) {
            arena.add(id, marks, walked);
        }
        let is_near = |fight, x, z| arena.is_near(fight, Vec3::new(x, 0., z));
        // Where they were in the first two, as each of them has it.
        assert_eq!([is_near(0, 0.7, -2.2), is_near(1, 32.7, -42.2)], [true; 2]);
        assert_eq!([is_near(0, 10., -20.), is_near(1, 42., -60.)], [true; 2]);
        assert_eq!([is_near(1, 0.7, -2.2), is_near(0, 42., -60.)], [false; 2]);
        assert_eq!(
            [is_near(2, 0.7, -2.2), is_near(2, 10., -20.)],
            [true, false]
        );
        assert_eq!([is_near(3, 20., 20.), is_near(0, 20., 20.)], [true, false]);
        assert!(!is_near(9, 0.7, -2.2));
    }

    /// A boss that hits with a ball at its feet from 0.1 s on, and swings again at 0.5 s.
    struct Ball;

    const BALL: Capsule = Capsule {
        ends: [Vec3::ZERO; 2],
        radius: 1.,
    };

    impl Files for Ball {
        fn strikes(&self, _: u32) -> &[Strike] {
            const fn strike(from: f32, until: f32, attack: u32) -> Strike {
                Strike {
                    from,
                    until,
                    slot: None,
                    state: 0,
                    attack,
                    ignores_dodges: false,
                    spares_jumps: false,
                }
            }
            // The second one hurts nobody.
            const ALL: [Strike; 3] = [
                strike(0.5, 0.6, 1),
                strike(0.3, 0.4, 0),
                strike(0.1, 0.2, 1),
            ];
            &ALL
        }
        fn turning(&self, _: u32) -> &[crate::turning::Event] {
            &[]
        }
        fn hitboxes(&self, _: u32, _: usize, _: f32, _: &[Turn]) -> Vec<Capsule> {
            vec![BALL]
        }
        fn body(&self, _: u32, _: f32) -> [Capsule; PARTS.len()] {
            [BALL; PARTS.len()]
        }
    }

    #[test]
    fn everyone_stays_together_when_the_origin_moves() {
        const SHOT: u32 = 5;
        const BOSS: u32 = 1;
        // Nobody goes anywhere, but the origin moves by 16 m in the third frame.
        let frames = [0_f32, 0., 16., 16., 16.].into_iter().enumerate();
        let frames = frames.map(|(nth, moved)| {
            let row = |thing, x| {
                let mut row = Row::new(thing);
                row.set_f32(Field::X, x + moved);
                row.set_f32(Field::AnimationTime, nth as f32 * 0.15);
                row
            };
            veyveytool_fights::movement::Frame {
                at: nth as Ticks * 160_000,
                skipped: 0,
                rows: vec![row(SHOT, 3.), row(PLAYER, 2.), row(BOSS, 1.)],
            }
        });
        let movement = Movement {
            frames: frames.collect(),
            damaged: 0,
            cut_off: false,
        };
        let during = 160_000..=640_000;
        let found = posed(&movement, BOSS, &Ball, Turning::default(), &during);
        assert_eq!(found.len(), 4);
        for one in &found {
            assert_eq!(one.player[0].ends[0].x, 2., "{one:?}");
            assert_eq!(one.others, [(SHOT, Vec3::X * 3.)]);
            let weapon = one.weapons.first().map(|weapon| weapon.shape[0].ends[0].x);
            assert!(weapon.is_none_or(|x| x == 1.), "{one:?}");
        }
        // At 0.15, 0.3, 0.45 and 0.6 s of the animation.
        let weapons = found.iter().map(|one| {
            let weapons = one.weapons.iter();
            weapons
                .map(|one| (one.strike, one.wait == 0.))
                .collect::<Vec<_>>()
        });
        assert_eq!(
            weapons.collect::<Vec<_>>(),
            [vec![(2, true)], vec![(0, false)], vec![(0, false)], vec![]]
        );
    }
}
