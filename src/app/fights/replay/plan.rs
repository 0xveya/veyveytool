//! What the map shows of a recorded try.
use super::{
    super::map::{Ground, Leg, Print, Step},
    scene::{Shots, between},
};
use veyveytool_core::fights::attacks::recap::{Recap, Section};
use veyveytool_fights::{Ticks, uses};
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
        // A hit is noted a bit before the frame in which it shows, which can be the first one of
        // the next attack.
        let shows = |hit: &&Ticks| {
            let shows = frames.partition_point(|frame| frame.at < **hit);
            (first..last).contains(&shows)
        };
        let hits: Vec<Ticks> = recap.hits.iter().filter(shows).copied().collect();
        let frames = &frames[first..last];
        leg(frames, &hits, attack, (shots, home), recap, follows)
    });
    legs.collect()
}

/// `hits` are those that show in one of the frames.
fn leg(
    frames: &[Posed],
    hits: &[Ticks],
    attack: &Section,
    (shots, home): (&Shots, &Mat4),
    recap: &Recap,
    follows: bool,
) -> Option<Leg> {
    let shows = |at: Ticks| frames.iter().find(|frame| frame.at >= at);
    let hits: Vec<&Posed> = hits.iter().filter_map(|at| shows(*at)).collect();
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
    let number = uses::attack(attack.number);
    let is_it = |frame: &&Posed| uses::attack(frame.boss.animation as i32) == number;
    let mut played = frames
        .iter()
        .find(is_it)
        .map(|frame| (frame.at, frame.boss.time));
    let boss = frames.iter().map(|frame| {
        if is_it(&frame) {
            played = Some((frame.at, frame.boss.time));
        }
        let (last, clock) = played.unwrap_or((attack.from, 0.));
        let clock = clock + time(frame.at) - time(last);
        step(frame, &inside(frame), time(frame.at), clock)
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
        over: time(attack.until),
        is_it: attack.is_it,
        there,
    })
}

/// Both in a frame. `inside` goes from the world to the map.
fn step(frame: &Posed, inside: &Mat4, at: f32, clock: f32) -> Step {
    let place = seen(inside, frame.boss.place);
    let front = frame.boss.matrix().transform_point3(Vec3::NEG_Z);
    Step {
        at,
        clock,
        boss: place,
        front: seen(inside, front) - place,
        player: seen(inside, frame.feet),
    }
}

impl Leg {
    /// Both in a frame of the attack in which the boss did something else. `from` is when the
    /// replay begins.
    pub(super) fn step(&self, frame: &Posed, from: Ticks) -> Step {
        step(frame, &self.there, seconds(from, frame.at), frame.boss.time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_simulation::{capsule::Capsule, swings::Figure};

    #[test]
    fn a_hit_belongs_to_the_attack_in_which_it_shows() {
        const FRAME: Ticks = 333_333;
        let frames = (0..6).map(|nth| Posed {
            at: nth * FRAME,
            boss: Figure::default(),
            place: Mat4::IDENTITY,
            turns: Vec::new(),
            weapons: Vec::new(),
            player: [Capsule {
                ends: [Vec3::ZERO; 2],
                radius: 0.1,
            }; 18],
            feet: Vec3::X * nth as f32,
            others: Vec::new(),
        });
        let frames: Vec<Posed> = frames.collect();
        let section = |from, until| Section {
            number: 3000,
            from: from * FRAME,
            until: until * FRAME,
            blows: Vec::new(),
            is_it: true,
        };
        let recap = Recap {
            thing: 1,
            from: 0,
            until: 6 * FRAME,
            begun: 0,
            zero: 0,
            attacks: vec![section(0, 3), section(3, 6)],
            moves: Vec::new(),
            // The second one is noted before its attack begins, and shows in the next frame.
            hits: vec![FRAME, 2 * FRAME + 1],
            spare: Vec::new(),
        };
        let home = Mat4::IDENTITY;
        let shots = Shots::default();
        let legs = legs(&frames, (&shots, &home), &recap, true);
        let hits = legs.iter().map(|leg| {
            let frames = leg.hits.iter().map(|(at, _)| (at * 30.).round() as i32);
            frames.collect::<Vec<_>>()
        });
        assert_eq!(hits.collect::<Vec<_>>(), [[1], [3]]);
    }
}
