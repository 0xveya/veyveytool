//! How close the swings of a boss came to the player, as `veyveytool-simulation` works it
//! out from where both were.
//!
//! What the game said about a hit always counts. This only adds how close the others came.
use crate::{
    Ticks,
    attacks::Threat,
    record::{Event, Timed},
    side::Side,
};

/// The version of the rules it is worked out by. It goes up whenever the same fight can get
/// other results, so that they are worked out again.
pub const VERSION: i64 = 5;

/// One swing of a boss, from when it began until it was over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Passed {
    /// Whose it was, as numbered in the fight.
    pub thing: u32,
    pub from: Ticks,
    pub until: Ticks,
    pub animation: u32,
    /// What it hits with, in the game's attack parameters.
    pub attack: u32,
    /// The room between it and what it could have hit, in metres, where they were closest.
    /// Below 0 it hit. `None` when nothing could be hit all the time.
    pub gap: Option<f32>,
    /// The same for the whole body, also while nothing could hit it.
    pub gap_to_all: f32,
    /// The same if the player hadn't dodged, but stayed as they were.
    pub gap_undodged: f32,
    /// Where the player was when it began, in radians from where the boss faces, positive to
    /// its right.
    pub angle: f32,
}

/// Swings that began together, such as those of both hands, with what the game said about
/// them.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub thing: u32,
    pub from: Ticks,
    pub until: Ticks,
    pub animation: u32,
    pub attacks: Vec<u32>,
    /// The least of the swings, see [`Passed`].
    pub gap: Option<f32>,
    pub gap_to_all: f32,
    pub gap_undodged: f32,
    /// Where the player was when the first of them began.
    pub side: Side,
    /// Whether the game said that it hit the player.
    pub hit: bool,
}

/// How a part of an attack passed the player without hitting them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Passing {
    pub near: Near,
    /// How close it would have come if they hadn't dodged, in metres.
    pub undodged: f32,
    /// Where they were when it began.
    pub side: Side,
}

/// How close a part of an attack came to the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Near {
    /// The metres between them where they were closest.
    Missed(f32),
    /// It only touched what it couldn't hit, such as someone who rolls.
    WentThrough,
    /// The game said something else about whether it hit.
    Unclear,
}

/// Those that begin this close together are one stroke. The time of a swing is that of a
/// frame, and the time of an attack can be this far from it, too.
const OFF: Ticks = 500_000;
/// A hit is noted at most this long before or after the stroke that did it.
const EARLY: Ticks = 800_000;
const LATE: Ticks = 1_000_000;

impl Stroke {
    /// Whether the game said the same about it.
    pub fn is_clear(&self) -> bool {
        self.gap.is_some_and(|gap| gap <= 0.) == self.hit
    }

    /// The strokes of a fight by when they began. `passed` has the same order.
    pub fn all(passed: &[Passed], events: &[Timed]) -> Vec<Self> {
        let mut strokes: Vec<Self> = Vec::new();
        for one in passed {
            let same =
                |stroke: &&mut Self| (stroke.thing, stroke.animation) == (one.thing, one.animation);
            let recent = strokes.iter_mut().rev();
            let mut recent = recent.take_while(|stroke| one.from <= stroke.from + OFF);
            let Some(stroke) = recent.find(same) else {
                strokes.push(Self {
                    thing: one.thing,
                    from: one.from,
                    until: one.until,
                    animation: one.animation,
                    attacks: vec![one.attack],
                    gap: one.gap,
                    gap_to_all: one.gap_to_all,
                    gap_undodged: one.gap_undodged,
                    side: Side::at(one.angle),
                    hit: false,
                });
                continue;
            };
            stroke.until = stroke.until.max(one.until);
            stroke.attacks.push(one.attack);
            stroke.gap = [stroke.gap, one.gap].into_iter().flatten().reduce(f32::min);
            stroke.gap_to_all = stroke.gap_to_all.min(one.gap_to_all);
            stroke.gap_undodged = stroke.gap_undodged.min(one.gap_undodged);
        }
        for timed in events {
            let Event::Contact(contact) = &timed.event else {
                continue;
            };
            if !contact.hits_player() {
                continue;
            }
            let did_it = |stroke: &&mut Stroke| {
                let during = stroke.from..=stroke.until + LATE;
                contact.attacker == Some(stroke.thing)
                    && stroke.attacks.contains(&contact.attack)
                    && (during.contains(&timed.at) || during.contains(&(timed.at + EARLY)))
            };
            // Of two that follow each other it was the one that came closer.
            let room = |stroke: &&mut Stroke| stroke.gap.unwrap_or(f32::INFINITY);
            let closest = strokes.iter_mut().filter(did_it);
            if let Some(stroke) = closest.min_by(|a, b| room(a).total_cmp(&room(b))) {
                stroke.hit = true;
            }
        }
        strokes
    }
}

/// How a part with these attacks passed the player, which `animation` of `thing` has, if it
/// didn't hit. `None` when that wasn't worked out.
pub fn passing(
    strokes: &[Stroke],
    (thing, animation): (u32, i32),
    threat: &Threat,
    attacks: &[u32],
) -> Option<Passing> {
    if threat.hit.is_some() {
        return None;
    }
    let first = strokes.partition_point(|one| one.from + OFF < threat.from);
    let during = strokes[first..].iter();
    let during = during.take_while(|one| one.from <= threat.until + OFF);
    let mine = during.filter(|one| {
        let is_its = (one.thing, i32::try_from(one.animation)) == (thing, Ok(animation));
        is_its && one.attacks.iter().any(|attack| attacks.contains(attack))
    });
    let mine: Vec<&Stroke> = mine.collect();
    let side = mine.first()?.side;
    let least = |gap: fn(&Stroke) -> f32| {
        mine.iter()
            .map(|one| gap(one))
            .fold(f32::INFINITY, f32::min)
    };
    let closest = least(|one| one.gap_to_all);
    // The game may have blamed a hit on something else.
    let near = match mine.iter().any(|one| one.hit || !one.is_clear()) {
        true => Near::Unclear,
        false if closest > 0. => Near::Missed(closest),
        false => Near::WentThrough,
    };
    Some(Passing {
        near,
        undodged: least(|one| one.gap_undodged),
        side,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        attacks::Came,
        contact::{PLAYER, contact},
    };

    const SECOND: Ticks = 10_000_000;
    const TENTH: Ticks = SECOND / 10;

    fn swing(from: Ticks, attack: u32, gap: Option<f32>, gap_to_all: f32) -> Passed {
        Passed {
            thing: 1,
            from,
            until: from + TENTH,
            animation: 3000,
            attack,
            gap,
            gap_to_all,
            gap_undodged: gap_to_all,
            angle: 0.,
        }
    }

    fn hit(at: Ticks, attack: u32) -> Timed {
        let mut contact = contact(Some(1), PLAYER, 100);
        contact.attack = attack;
        Timed {
            at,
            event: Event::Contact(contact),
        }
    }

    #[test]
    fn swings_that_begin_together_are_one_stroke() {
        let hands = [
            swing(SECOND, 7, Some(0.4), 0.4),
            swing(SECOND + 1, 8, None, 0.1),
            // Another one with the same attack.
            swing(SECOND + TENTH, 7, Some(0.2), 0.2),
        ];
        let strokes = Stroke::all(&hands, &[]);
        assert_eq!(strokes.len(), 2);
        assert_eq!((strokes[0].gap, strokes[0].gap_to_all), (Some(0.4), 0.1));
        assert_eq!(strokes[0].attacks, [7, 8]);
        assert_eq!(strokes[1].gap, Some(0.2));
    }

    #[test]
    fn a_hit_belongs_to_the_stroke_that_came_closest() {
        let swings = [
            swing(SECOND, 7, Some(0.4), 0.4),
            swing(SECOND + TENTH, 7, Some(-0.1), -0.1),
            swing(SECOND + 2 * TENTH, 7, Some(0.3), 0.3),
        ];
        let hits = |events: &[Timed]| {
            let strokes = Stroke::all(&swings, events);
            strokes
                .iter()
                .map(|one| (one.hit, one.is_clear()))
                .collect::<Vec<_>>()
        };
        let clear = |hit| (hit, true);
        assert_eq!(
            hits(&[hit(SECOND + 2 * TENTH, 7)]),
            [clear(false), clear(true), clear(false)]
        );
        // One that hit without touching, and one that touched without hitting.
        assert_eq!(
            hits(&[hit(SECOND, 7)]),
            [(true, false), (false, false), clear(false)]
        );
        // With something else, or long after it.
        assert_eq!(hits(&[hit(SECOND, 9), hit(2 * SECOND, 7)])[0], clear(false));
    }

    #[test]
    fn a_part_is_as_close_as_the_closest_of_its_strokes() {
        let threat = |hit: bool| Threat {
            attack: 0,
            part: 0,
            from: SECOND,
            until: SECOND + 3 * TENTH,
            is_melee: true,
            hit: hit.then_some(crate::attacks::Hit {
                at: SECOND,
                damage: 1,
                swing: None,
            }),
            came: Came::Unknown,
            passing: None,
            answer: None,
        };
        let near = |swings: &[Passed]| {
            let strokes = Stroke::all(swings, &[]);
            let passing = passing(&strokes, (1, 3000), &threat(false), &[7, 8]);
            passing.map(|passing| passing.near)
        };
        let first = swing(SECOND, 7, Some(0.5), 0.5);
        let second = swing(SECOND + 2 * TENTH, 8, Some(0.2), 0.2);
        assert_eq!(near(&[first, second]), Some(Near::Missed(0.2)));
        // Those before and after it, of someone else or with other attacks aren't its own.
        let close = |at, attack| swing(at, attack, Some(0.1), 0.1);
        let others = [
            close(SECOND - TENTH, 7),
            first,
            Passed {
                thing: 2,
                ..close(SECOND, 7)
            },
            Passed {
                animation: 3001,
                ..close(SECOND, 7)
            },
            close(SECOND + TENTH, 9),
            close(SECOND + 4 * TENTH, 7),
        ];
        assert_eq!(near(&others), Some(Near::Missed(0.5)));
        assert_eq!(near(&others[..1]), None);
        // It touched them, but only while they rolled.
        let through = [
            swing(SECOND, 7, Some(0.3), -0.1),
            swing(SECOND + 2 * TENTH, 7, None, -0.1),
        ];
        assert_eq!(near(&through), Some(Near::WentThrough));
        assert_eq!(
            near(&[first, swing(SECOND + 2 * TENTH, 7, Some(-0.1), -0.1)]),
            Some(Near::Unclear)
        );
        let strokes = Stroke::all(&[first], &[]);
        assert_eq!(passing(&strokes, (1, 3000), &threat(true), &[7]), None);
    }
}
