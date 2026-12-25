//! What the player did with the time of a fight.
use super::{behavior::RINGS, book::Entry};
use veyveytool_fights::{Ticks, player::Doing};

/// Where the time of a fight went, without cutscenes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spent {
    /// Attacking, whether that hit or not.
    pub hitting: Ticks,
    /// Walking or running up to the nearest boss from outside of the first ring.
    pub chasing: Ticks,
    /// Everything else.
    pub waiting: Ticks,
}

/// How often to look at what the player does.
const STEP: Ticks = 1_000_000;
/// Until when the player has to have got closer, which leaves out a boss that turns or
/// sways.
const SOON: Ticks = 3 * STEP;

impl Entry {
    /// `None` when it isn't known what the player did.
    pub fn spent(&self) -> Option<Spent> {
        let story = &self.story;
        let end = story.events.last()?.at;
        story.player.all().first()?;
        let whole = self.time();
        let mut spent = Spent::default();
        for at in (self.summary.start..end).step_by(STEP as usize) {
            let from = self.played(at);
            if from >= whole {
                break;
            }
            let step = self.played(at + STEP).min(whole) - from;
            let doing = story.player.at(at).map(|did| did.doing);
            let to = match doing {
                Some(Doing::Attacking) => &mut spent.hitting,
                Some(Doing::Walking | Doing::Sprinting | Doing::Riding) if self.nears(at) => {
                    &mut spent.chasing
                }
                _ => &mut spent.waiting,
            };
            *to += step;
        }
        Some(spent)
    }

    /// Whether the nearest boss is far away and gets closer.
    fn nears(&self, at: Ticks) -> bool {
        let story = &self.story;
        let away = story.alive_at(at).filter_map(|boss| {
            let distance = story.distances.at(boss, at)?;
            Some((boss, distance))
        });
        let nearest = away.min_by(|(_, a), (_, b)| a.total_cmp(b));
        nearest.is_some_and(|(boss, distance)| {
            let soon = story.distances.at(boss, at + SOON);
            distance > RINGS[0] && soon.is_some_and(|soon| soon < distance)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Spent;
    use crate::fights::attacks::tests::{
        Does::{Away, Falls, Moves},
        TENTH, book_of,
    };

    const WALKS: i32 = 20_100;
    const ATTACKS: i32 = 30_000;
    const ROLLS: i32 = 27_100;

    #[test]
    fn time_is_spent_hitting_chasing_or_waiting() {
        let mut fight = vec![
            (0, Moves(WALKS)),
            (0, Away(1, 1000)),
            (0, Away(2, 2000)),
            (150, Moves(ATTACKS)),
            (170, Moves(ROLLS)),
            (180, Moves(WALKS)),
            (300, Falls(1)),
        ];
        // Up to the first one, away from it, and then to the only one that is left.
        fight.extend((0..=40).map(|step| (100 + step, Away(1, 1000 - step as i64 * 20))));
        fight.extend((0..=40).map(|step| (200 + step, Away(1, 200 + step as i64 * 20))));
        fight.extend((0..=100).map(|step| (300 + step, Away(2, 2000 - step as i64 * 10))));
        let book = book_of(&[&fight]);
        let spent = book.entries[0].spent().unwrap();
        let tenths = |ticks| (ticks as f64 / TENTH as f64).round() as i64;
        let Spent {
            hitting,
            chasing,
            waiting,
        } = spent;
        assert_eq!(tenths(hitting), 20);
        // From 10 m until 3 m, and all of the way to the other one.
        let chasing = tenths(chasing);
        assert!((130..=140).contains(&chasing), "{chasing}");
        assert_eq!(tenths(hitting + waiting) + chasing, 500);
        assert_eq!(hitting + waiting + spent.chasing, book.entries[0].time());
    }

    #[test]
    fn nothing_is_said_about_a_player_who_was_not_seen() {
        let book = book_of(&[&[(0, Away(1, 1000))]]);
        assert_eq!(book.entries[0].spent(), None);
    }
}
