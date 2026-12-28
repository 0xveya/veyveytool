//! What the swings of a recorded fight did.
use crate::{
    body::Protection,
    swings::{self, Figure, Files, Frame},
    turning::Turning,
};
use glam::Vec3;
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
}
