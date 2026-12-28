//! When the player hit a boss over the course of a fight.
use super::book::{Entry, lands};
use std::{collections::HashSet, ops::Range};
use veyveytool_fights::{Ticks, record::Event};

/// A fight from its first health bar until it was over, without cutscenes. All times
/// are counted from then.
#[derive(Clone, Debug, PartialEq)]
pub struct Course {
    pub length: Ticks,
    /// When the player hit a boss, in order.
    pub hits: Vec<Ticks>,
    /// When each phase began, with its place in [`Book::phases`].
    ///
    /// [`Book::phases`]: super::book::Book::phases
    pub phases: Vec<(Ticks, usize)>,
}

impl Course {
    /// The times without a hit: before the first one, between two that follow each
    /// other, and after the last one.
    pub fn gaps(&self) -> impl Iterator<Item = Range<Ticks>> {
        let from = std::iter::once(0).chain(self.hits.iter().copied());
        let until = self.hits.iter().copied().chain([self.length]);
        let gaps = from.zip(until).map(|(from, until)| from..until);
        gaps.filter(|gap| !gap.is_empty())
    }

    /// The first of the longest ones.
    pub fn longest_gap(&self) -> Option<Range<Ticks>> {
        self.gaps()
            .reduce(|longest, gap| match length(&gap) > length(&longest) {
                true => gap,
                false => longest,
            })
    }
}

/// How long a gap is.
pub fn length(gap: &Range<Ticks>) -> Ticks {
    gap.end - gap.start
}

impl Entry {
    pub fn course(&self) -> Course {
        let bosses: HashSet<u32> = self.story.bosses().map(|(thing, _)| thing).collect();
        let length = self.time();
        let hits = self.story.events.iter().filter_map(|timed| {
            let Event::Contact(contact) = &timed.event else {
                return None;
            };
            lands(contact, &bosses).then(|| self.played(timed.at))
        });
        let phases = self.phases.iter();
        Course {
            length,
            hits: hits.take_while(|at| *at <= length).collect(),
            phases: phases
                .map(|phase| (self.played(phase.began), phase.place))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::fights::attacks::tests::{
        Does::{Falls, Hits, Lands},
        TENTH, book_of,
    };

    #[test]
    fn a_gap_is_any_time_without_a_hit_on_a_boss() {
        // The second hit is at the same moment as the first, and the player being hit
        // ends no gap.
        let fight = [
            (20, Lands(1, 100)),
            (20, Lands(2, 100)),
            (100, Hits(1, 900)),
            (170, Lands(2, 100)),
            (200, Falls(1)),
            (200, Lands(1, 100)),
        ];
        let course = book_of(&[&fight]).entries[0].course();
        let tenths = |at| at / TENTH;
        let gaps = course
            .gaps()
            .map(|gap| (tenths(gap.start), tenths(gap.end)));
        // The player left after 50 s.
        assert_eq!(
            gaps.collect::<Vec<_>>(),
            [(0, 20), (20, 170), (170, 200), (200, 500)]
        );
        assert_eq!(course.longest_gap(), Some(200 * TENTH..500 * TENTH));
    }

    #[test]
    fn a_fight_without_a_hit_is_one_gap() {
        let course = book_of(&[&[(100, Hits(1, 900))]]).entries[0].course();
        assert_eq!(course.longest_gap(), Some(0..500 * TENTH));
    }
}
