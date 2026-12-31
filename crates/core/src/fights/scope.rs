//! Which of the recorded fights the numbers are about, and what in them.
use super::book::{Book, Entry};
use veyveytool_fights::{Ticks, record::Mode, weapons::Wielded};

/// What the reader leaves out. At first that is nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filters {
    /// Only what happened while the player held this in a hand, and only their attacks with
    /// it.
    pub weapon: Option<i64>,
    /// Only fights from the save with this number, see [`Book::saves`].
    pub save: Option<i64>,
    /// Only what the player did until an attempt failed, so nothing of practice. What
    /// the boss does by itself counts from everything.
    pub before_failing: bool,
    /// Leaves out fights in which No Death was on.
    pub no_death: bool,
    /// Leaves out fights in which hits may be missing.
    pub missing: bool,
}

/// What the numbers are about.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scope {
    /// Whether each fight of the book was chosen in another way, such as by its
    /// category.
    pub fights: Vec<bool>,
    pub filters: Filters,
    /// Only what happened in this phase, the first one is 0.
    pub phase: Option<usize>,
    pub company: Company,
}

/// Which attacks count of a boss that fights together with others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Company {
    #[default]
    Any,
    /// Those that began while another one was alive.
    Together,
    Alone,
}

impl Filters {
    /// Whether anything of a fight counts.
    pub fn has(&self, entry: &Entry) -> bool {
        let story = &entry.story;
        let held = |weapon: i64| story.weapons.contains(&weapon);
        !(self.no_death && story.no_death || self.missing && story.missing)
            && self.weapon.is_none_or(held)
            && (self.save.is_none() || self.save == entry.save)
    }

    /// Until when it counts what the player did in a fight, if anything of that does.
    pub fn until(&self, entry: &Entry) -> Option<Ticks> {
        if !self.has(entry) {
            return None;
        }
        let failed = entry.summary.verdict.failed;
        match (self.before_failing, entry.mode) {
            (true, Mode::Practice) => None,
            (true, Mode::Attempt) => Some(failed.map_or(Ticks::MAX, |(at, _)| at)),
            (false, _) => Some(Ticks::MAX),
        }
    }

    /// Whether something counts that the boss did at `at`.
    pub(super) fn has_use(&self, entry: &Entry, at: Ticks) -> bool {
        let is_held = |weapon| entry.story.held(at).weapons().any(|one| one == weapon);
        self.has(entry) && self.weapon.is_none_or(is_held)
    }

    /// Whether attacks with this count.
    pub(super) fn has_wielded(&self, wielded: Wielded) -> bool {
        self.weapon.is_none_or(|weapon| wielded.has(weapon))
    }
}

impl Scope {
    /// Whether what a boss began at `at` counts in one of the fights.
    pub(super) fn has(&self, place: usize, entry: &Entry, thing: u32, at: Ticks) -> bool {
        self.fights.get(place) == Some(&true)
            && self.filters.has_use(entry, at)
            && self.phase.is_none_or(|phase| phase == entry.phase(at))
            && match self.company {
                Company::Any => true,
                Company::Together => entry.story.has_company(thing, at),
                Company::Alone => !entry.story.has_company(thing, at),
            }
    }

    /// Whether being hit at `at` counts in one of the fights.
    pub(super) fn has_hit(&self, place: usize, entry: &Entry, at: Ticks) -> bool {
        self.fights.get(place) == Some(&true)
            && self.filters.until(entry).is_some_and(|until| at <= until)
            && self.filters.has_use(entry, at)
            && self.phase.is_none_or(|phase| phase == entry.phase(at))
    }

    /// How many attacks there are for which it counts what the player did.
    pub fn uses(&self, book: &Book) -> usize {
        let chosen = book.entries.iter().zip(&self.fights);
        let chosen = chosen.filter_map(|(entry, chosen)| chosen.then_some(entry));
        chosen
            .filter_map(|entry| Some((entry, self.filters.until(entry)?)))
            .map(|(entry, until)| {
                let uses = entry.story.uses.iter();
                uses.filter(|one| one.at <= until && self.filters.has_use(entry, one.at))
                    .count()
            })
            .sum()
    }
}
