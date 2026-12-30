//! How far the calculated ways of a boss and the player are from the recorded ones, for
//! `veyveytool agent paths`.
use super::{Game, gaps::Bodies};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use veyveytool_core::fights::report;
use veyveytool_fights::{Ticks, movement};
use veyveytool_simulation::courses::{Course, Seen, courses, together};

/// The seconds after which both are looked at.
const AFTER: [f64; 3] = [0.5, 1., 2.];
/// An attack is listed when it is further off than this, in metres.
const FAR: f32 = 0.5;

/// How far off a calculated course is after some time, in metres on the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Off {
    /// Which of [`AFTER`].
    after: usize,
    boss: f32,
    player: f32,
    /// The player's place as seen from the boss, which decides whether an attack hits.
    between: f32,
}

/// Every attack in the recorded fights against a boss, calculated from where both were as it
/// began.
pub(crate) fn report(game: Game, boss: &str) -> Result<Value> {
    ensure!(
        game == Game::EldenRing,
        "Only the ways in Elden Ring can be calculated"
    );
    let (fights, book) = report::book(game, boss)?;
    let name = book.boss.as_ref().map_or("", |boss| &boss.name);
    let mut bodies = Bodies::new(crate::tools::catalog("er")?.into(), name);
    let mut all = Vec::new();
    // By the parameters of the form and the animation.
    let mut attacks: BTreeMap<(u32, u32), Vec<Off>> = BTreeMap::new();
    let mut far = Vec::new();
    let mut uses = 0;
    for entry in &book.entries {
        let file = fights.movement_path(entry.id, entry.began_at);
        if !file.exists() {
            continue;
        }
        let movement = movement::read(&std::fs::read(file)?)?;
        let events = fights.events(entry.id)?;
        for (thing, param) in entry.story.bosses() {
            let Some(fighters) = bodies.fighters(param)? else {
                continue;
            };
            let frames = together(&movement, thing);
            for course in courses(&frames, thing, &events, &fighters) {
                uses += 1;
                let first = frames[course.frames.start];
                let animation = first.boss.animation;
                let offs = offs(&frames, &course);
                far.extend(offs.iter().filter(|off| off.between > FAR).map(|off| {
                    json!({
                        "fight": entry.id,
                        "at": report::seconds(first.at),
                        "param": param,
                        "animation": animation,
                        "after": AFTER[off.after],
                        "boss": centimetres(off.boss),
                        "player": centimetres(off.player),
                        "between": centimetres(off.between),
                    })
                }));
                all.extend(&offs);
                attacks.entry((param, animation)).or_default().extend(offs);
            }
        }
    }
    let attacks = attacks.into_iter().map(|((param, animation), offs)| {
        json!({ "param": param, "animation": animation, "off": shares(&offs) })
    });
    Ok(json!({
        "boss": name,
        "attacks": uses,
        "off": shares(&all),
        "by_animation": attacks.collect::<Vec<_>>(),
        "far": far,
    }))
}

fn offs(frames: &[Seen], course: &Course) -> Vec<Off> {
    const SECOND: f64 = 10_000_000.;
    let frames = &frames[course.frames.clone()];
    let offs = AFTER.iter().enumerate().filter_map(|(after, seconds)| {
        let at = frames[0].at + (seconds * SECOND) as Ticks;
        let nth = frames.iter().position(|seen| seen.at >= at)?;
        let boss = course.boss[nth].place - frames[nth].boss.place;
        let player = course.player[nth].place - frames[nth].player.place;
        Some(Off {
            after,
            boss: boss.with_y(0.).length(),
            player: player.with_y(0.).length(),
            between: (player - boss).with_y(0.).length(),
        })
    });
    offs.collect()
}

/// After each time, how far half and nine of ten uses are off at most.
fn shares(offs: &[Off]) -> Vec<Value> {
    let shares = AFTER.iter().enumerate().filter_map(|(after, seconds)| {
        let offs: Vec<&Off> = offs.iter().filter(|off| off.after == after).collect();
        let shares = |of: fn(&Off) -> f32| {
            let mut far: Vec<f32> = offs.iter().map(|off| of(off)).collect();
            far.sort_by(f32::total_cmp);
            let share = |tenths: usize| centimetres(far[(far.len() - 1) * tenths / 10]);
            json!({ "half": share(5), "nine_of_ten": share(9) })
        };
        (!offs.is_empty()).then(|| {
            json!({
                "after": seconds,
                "uses": offs.len(),
                "boss": shares(|off| off.boss),
                "player": shares(|off| off.player),
                "between": shares(|off| off.between),
            })
        })
    });
    shares.collect()
}

/// In metres, to the centimetre.
fn centimetres(metres: f32) -> f64 {
    (f64::from(metres) * 100.).round() / 100.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_are_kept_apart_by_time() {
        // Ten uses that are 0.1 to 1 m off after half a second, and one after two.
        let off = |after, between| Off {
            after,
            boss: 0.,
            player: 0.,
            between,
        };
        let mut offs: Vec<Off> = (1..=10).rev().map(|nth| off(0, nth as f32 / 10.)).collect();
        offs.push(off(2, 3.));
        let shares = shares(&offs);
        let found = shares.iter().map(|share| {
            let between = &share["between"];
            [
                &share["after"],
                &share["uses"],
                &between["half"],
                &between["nine_of_ten"],
            ]
            .map(|number| number.as_f64().unwrap())
        });
        assert_eq!(
            found.collect::<Vec<_>>(),
            [[0.5, 10., 0.5, 0.9], [2., 1., 3., 3.]]
        );
    }
}
