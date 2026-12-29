//! What the swings of a recorded fight did, and where everything was.
use crate::{
    body::{PARTS, Protection},
    capsule::Capsule,
    courses::{Seen, together},
    swings::{self, Figure, Files, Frame, Strike, striking, turn_on},
    turning::{Turn, Turning},
};
use glam::{Mat4, Vec3};
use std::ops::RangeInclusive;
use veyveytool_fights::{
    Ticks,
    contact::PLAYER,
    gaps::Passed,
    movement::{Field, Movement, Row},
    player::History,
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
        let Seen {
            at,
            boss,
            player,
            moved,
        } = seen;
        let now = (at, [boss, player]);
        // How it is turned depends on everything before.
        turn_on(&mut turning, files, last.replace(now), now);
        if at < *during.start() {
            return None;
        }
        let place = boss.placed(files, &player);
        let turns = turning.turns();
        let (wait, strikes) = wielded(files.strikes(boss.animation), boss.time);
        let weapons = strikes.into_iter().map(|strike| {
            let shape = files.hitboxes(boss.animation, strike, boss.time, &turns);
            Weapon {
                strike,
                wait,
                shape: shape.into_iter().map(|one| one.placed(&place)).collect(),
            }
        });
        let weapons: Vec<Weapon> = weapons.collect();
        let rows = recorded.find(|frame| frame.at == at).map(|one| &one.rows);
        let others = rows.into_iter().flatten();
        let others = others.filter(|row| row.thing != thing && row.thing != PLAYER);
        Some(Posed {
            at,
            boss,
            place,
            turns,
            weapons,
            player: player.body(files),
            others: others
                .map(|row| (row.thing, figure(row).place - moved))
                .collect(),
        })
    });
    frames.collect()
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
