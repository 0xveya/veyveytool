//! Which attacks the calculation of distances is often wrong about.
use super::Fought;
use crate::fights::book::Entry;
use std::collections::{HashMap, HashSet};
use veyveytool_fights::share::Share;

/// An animation of the boss with these NPC parameters.
type Animation = (u32, u32);

/// Whether this many of its strokes are too many that the game said something else about.
fn is_doubtful(unclear: Share) -> bool {
    /// A single one can happen to any attack.
    const FEWEST: usize = 2;
    const MOST: usize = 10;
    unclear.some >= FEWEST && unclear.some * MOST > unclear.all
}

/// The animations that say nothing about how close they came.
pub(crate) fn doubtful<'a>(entries: impl Iterator<Item = &'a Entry>) -> HashSet<Animation> {
    let mut unclear: HashMap<Animation, Share> = HashMap::new();
    for entry in entries {
        let params: HashMap<u32, u32> = entry.story.bosses().collect();
        for stroke in entry.strokes.iter() {
            if let Some(param) = params.get(&stroke.thing) {
                let animation = (*param, stroke.animation);
                unclear
                    .entry(animation)
                    .or_default()
                    .add(!stroke.is_clear());
            }
        }
    }
    unclear.retain(|_, unclear| is_doubtful(*unclear));
    unclear.into_keys().collect()
}

/// Forgets how close those came.
pub(super) fn leave_out(fights: &mut [Fought]) {
    let doubtful = doubtful(fights.iter().map(|fight| fight.entry));
    if doubtful.is_empty() {
        return;
    }
    for fight in fights {
        let story = &fight.entry.story;
        let params: HashMap<u32, u32> = story.bosses().collect();
        for (one, tried) in story.uses.iter().zip(&mut fight.tried) {
            for threat in &mut tried.threats {
                let played = one.attacks().nth(threat.attack);
                let animation = played.and_then(|played| u32::try_from(played.id).ok());
                let animation = params.get(&one.thing).copied().zip(animation);
                if animation.is_some_and(|animation| doubtful.contains(&animation)) {
                    threat.passing = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fights::attacks::{
        self, Form,
        tests::{Does, ONE, TENTH, book_of},
    };
    use crate::fights::scope::Scope;
    use std::sync::Arc;
    use veyveytool_fights::{
        attacks::{Moves, Window},
        gaps::{Near, Passed, Stroke},
    };

    /// How close attack 3000 came each time, which can hit after 0.5 s: `gaps` are what was
    /// worked out for each, and those in `hits` hit the player.
    fn near(gaps: &[f32], hits: &[usize], is_melee: bool) -> Vec<Option<Near>> {
        let begins = |nth: usize| 10 + 20 * nth as u64;
        let mut fight = Vec::new();
        for nth in 0..gaps.len() {
            let at = begins(nth);
            fight.extend([(at, Does::Pick(1, 7)), (at, Does::Plays(1, 3000))]);
            if hits.contains(&nth) {
                fight.push((at + 6, Does::Hits(1, 900)));
            }
        }
        fight.push((begins(gaps.len()), Does::Plays(1, 0)));
        let mut book = book_of(&[&fight]);
        let passed = gaps.iter().enumerate().map(|(nth, gap)| Passed {
            thing: 1,
            from: (begins(nth) + 5) * TENTH,
            until: (begins(nth) + 7) * TENTH,
            animation: 3000,
            attack: 1,
            gap: Some(*gap),
            gap_to_all: *gap,
            gap_undodged: *gap,
            angle: 0.,
        });
        let entry = &mut book.entries[0];
        let strokes = Stroke::all(&passed.collect::<Vec<_>>(), &entry.story.events);
        entry.strokes = Arc::new(strokes);
        let window = Window {
            from: 0.5,
            until: 0.7,
            attacks: vec![1],
            reach: Vec::new(),
            is_melee,
        };
        let form = Form {
            moves: Some(Moves::new([(3000, vec![window])])),
            ..Form::default()
        };
        let forms = HashMap::from([(ONE, Arc::new(form))]);
        let scope = Scope {
            fights: vec![true],
            ..Scope::default()
        };
        let (lists, _) = attacks::list(&book, &scope, &forms, &[]);
        let uses = lists[0].met[0].uses.iter();
        let passing = uses.map(|one| one.tried.threats[0].passing);
        passing.map(|one| Some(one?.near)).collect()
    }

    #[test]
    fn an_attack_that_is_often_unclear_says_nothing() {
        // One of three disagrees, which can happen, and then two of four.
        let missed = |metres| Some(Near::Missed(metres));
        assert_eq!(
            near(&[0.5, -0.1, 0.3], &[], true),
            [missed(0.5), Some(Near::Unclear), missed(0.3)]
        );
        assert_eq!(near(&[0.5, -0.1, 0.3, 0.2], &[3], true), [None; 4]);
        // Two of twenty are few enough.
        let mut gaps = [0.5; 20];
        (gaps[4], gaps[9]) = (-0.1, -0.1);
        assert_eq!(near(&gaps, &[], true)[0], missed(0.5));
        assert_eq!(near(&gaps[..19], &[], true)[0], None);
    }

    #[test]
    fn what_was_shot_has_no_distance() {
        assert_eq!(near(&[0.5], &[], false), [None]);
    }
}
