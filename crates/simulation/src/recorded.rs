//! What the swings of a recorded fight did.
use crate::{
    body::Protection,
    swings::{self, Figure, Files, Frame},
    turning::Turning,
};
use glam::Vec3;
use veyveytool_fights::{
    contact::PLAYER,
    gaps::Passed,
    movement::{Field, Movement, Row},
};

fn figure(row: &Row) -> Figure {
    Figure {
        place: Vec3::from([Field::X, Field::Y, Field::Z].map(|field| row.get_f32(field))),
        facing: row.get_f32(Field::Angle),
        animation: row.get(Field::Animation),
        time: row.get_f32(Field::AnimationTime),
    }
}

/// Every swing of someone in a fight that could have come close to the player.
pub fn passed(
    movement: &Movement,
    thing: u32,
    files: &impl Files,
    turning: Turning,
) -> Vec<Passed> {
    let frames = movement.frames.iter().filter_map(|frame| {
        let of = |thing| frame.rows.iter().find(|row| row.thing == thing);
        let (boss, player) = (of(thing)?, of(PLAYER)?);
        // Places can only be compared in the same part of the map.
        (boss.get(Field::Block) == player.get(Field::Block)).then(|| Frame {
            at: frame.at,
            boss: figure(boss),
            player: figure(player),
            protection: Protection(player.get(Field::ActionLow)),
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
    });
    passed.collect()
}
