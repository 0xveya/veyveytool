//! What the map shows of a recorded try.
use super::{
    super::map::{Ground, Leg, Print, Step},
    scene::{Shots, between},
};
use veyveytool_core::fights::attacks::recap::{Recap, Section};
use veyveytool_fights::Ticks;
use veyveytool_inspector::model::{Mat4, Vec3};
use veyveytool_simulation::{recorded::Posed, swings::seen};

const SECOND: f32 = 10_000_000.;

fn seconds(from: Ticks, until: Ticks) -> f32 {
    (until as f64 - from as f64) as f32 / SECOND
}

/// Both during each attack of the combo, until the next one begins. `home` goes from the world
/// to the space of the `shots`. When it `follows` the boss, all is seen from where that is at
/// each moment.
pub(super) fn legs(
    frames: &[Posed],
    (shots, home): (&Shots, &Mat4),
    recap: &Recap,
    follows: bool,
) -> Vec<Leg> {
    let attacks = recap.attacks.iter().enumerate();
    let legs = attacks.filter_map(|(nth, attack)| {
        // What was before the first one belongs to it, and so does all after the last one.
        let from = if nth == 0 { recap.from } else { attack.from };
        let next = recap.attacks.get(nth + 1);
        let until = next.map_or(Ticks::MAX, |next| next.from);
        let first = frames.partition_point(|frame| frame.at < from);
        let last = frames.partition_point(|frame| frame.at < until);
        leg(&frames[first..last], attack, (shots, home), recap, follows)
    });
    legs.collect()
}

fn leg(
    frames: &[Posed],
    attack: &Section,
    (shots, home): (&Shots, &Mat4),
    recap: &Recap,
    follows: bool,
) -> Option<Leg> {
    let (first, last) = (frames.first()?.at, frames.last()?.at);
    // A hit is noted a bit before the frame in which it shows.
    let shows = |at: Ticks| frames.iter().find(|frame| frame.at >= at);
    let hits = recap.hits.iter().filter(|at| **at >= first && **at <= last);
    let hits: Vec<&Posed> = hits.filter_map(|at| shows(*at)).collect();
    // Otherwise it is seen from where the boss was when it hit, or when it could have.
    let blow = attack.blows.iter().map(|(from, _)| *from).min();
    let seen_from = hits.first().copied();
    let seen_from = seen_from.or_else(|| shows(blow.unwrap_or(attack.from)));
    let there = seen_from.or(frames.last())?.boss.matrix().inverse();
    let inside = |frame: &Posed| match follows {
        true => frame.boss.matrix().inverse(),
        false => there,
    };
    let time = |at: Ticks| seconds(recap.from, at);
    let boss = frames.iter().map(|frame| {
        let inside = inside(frame);
        let place = seen(&inside, frame.boss.place);
        let front = frame.boss.matrix().transform_point3(Vec3::NEG_Z);
        Step {
            at: time(frame.at),
            boss: place,
            front: seen(&inside, front) - place,
            player: seen(&inside, frame.feet),
        }
    });
    let mut prints: Vec<Print> = Vec::new();
    let back = home.inverse();
    for (nth, frame) in frames.iter().enumerate() {
        let inside = inside(frame);
        let print = |at: f32, ends: [Vec3; 2], radius: f32| {
            let ends = ends.map(|end| (seen(&inside, end), end.y - frame.feet.y));
            Print::new(at, ends, radius)
        };
        for weapon in frame.weapons.iter().filter(|weapon| weapon.wait <= 0.) {
            for (place, shape) in weapon.shape.iter().enumerate() {
                let way = between(frames, nth, weapon.strike, place);
                let way = way.filter(|way| way.is_hitting);
                let Some(way) = way else {
                    prints.extend(print(time(frame.at), shape.ends, shape.radius));
                    continue;
                };
                let before = time(frames[nth - 1].at);
                let steps = way.steps(shape.radius);
                prints.extend(way.parts(steps).filter_map(|(part, ends)| {
                    let at = before + (time(frame.at) - before) * part;
                    print(at, ends, shape.radius)
                }));
            }
        }
        for shot in shots.passed(frame.at) {
            let ends = shot.ends.map(|end| back.transform_point3(end));
            prints.extend(print(time(frame.at), ends, shot.radius));
        }
    }
    let hits = hits.into_iter().map(|frame| {
        let place = seen(&inside(frame), frame.feet);
        (time(frame.at), place)
    });
    Some(Leg {
        steps: boss.collect(),
        ground: Ground::new(prints).map(Into::into),
        hits: hits.collect(),
        begun: attack.from,
        is_it: attack.is_it,
    })
}
