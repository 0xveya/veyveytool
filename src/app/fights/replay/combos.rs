//! Combos that went the same way, replayed one after the other.
use super::*;
use std::sync::Weak;
use veyveytool_core::fights::attacks::combos::{Came, Combos, Path, Went};

/// What is replayed instead of tries of one attack.
pub(in crate::app::fights) struct Played {
    /// The form of the boss, and what its combos are from.
    param: u32,
    lists: Weak<Vec<Attacks>>,
    pub path: Path,
    /// Each of the tries that can be replayed, in the same order.
    went: Vec<Went>,
}

impl Played {
    fn is_of(&self, param: u32, path: &Path) -> bool {
        self.param == param && self.path == *path
    }

    /// What the boss did in each of them.
    pub fn attacks<'a>(&'a self, combos: &'a Combos) -> impl Iterator<Item = &'a [Came]> {
        let went = self.went.iter();
        went.map(|went| combos.attacks(*went, &self.path))
    }

    /// The fight that one of them is from.
    pub fn fight(&self, combos: &Combos, nth: usize) -> i64 {
        combos.all[self.went[nth].combo].fight
    }
}

impl Replay {
    /// The place among the tries of the one that is shown, and what it is.
    pub(in crate::app::fights) fn played(&self) -> Option<(usize, &Recap)> {
        let (which, read) = self.read.as_ref()?;
        let place = self.tries.iter().position(|one| one == which)?;
        Some((place, &read.as_ref().ok()?.recap))
    }
}

impl FightsState {
    /// Replays all that went a path, beginning with the most typical one, unless it does so
    /// already. Says whether there is anything to replay.
    pub(in crate::app::fights) fn replay_path(&mut self, list: &Attacks, path: &Path) -> bool {
        let wanted = self.wanted_try.take();
        let (Some(lists), Some(book)) = (&self.lists, &self.book) else {
            return false;
        };
        let lists = Arc::downgrade(lists);
        let played = self.film.combos.as_ref();
        let is_same = played.is_some_and(|played| played.is_of(list.param, path));
        if !is_same || played.is_some_and(|played| !played.lists.ptr_eq(&lists)) {
            let combos = &list.combos;
            let typical = combos.typical(book, &list.singles, path).into_iter();
            let went = typical.filter(|went| {
                let fight = combos.all[went.combo].fight;
                self.recorded(fight).is_some()
            });
            let went: Vec<Went> = went.collect();
            let tries = went.iter().map(|went| {
                let combo = &combos.all[went.combo];
                Recorded {
                    fight: combo.fight,
                    place: combo.place,
                    nth: went.nth,
                    last: Some(went.nth + path.attacks.len().saturating_sub(1)),
                    until: 0,
                }
            });
            let tries: Vec<Recorded> = tries.collect();
            let before = self.film.replay.take();
            // Another fight can have come in, or another filter.
            let shown = before.as_ref().filter(|_| is_same).map(Replay::wanted);
            let shown = shown.and_then(|shown| tries.iter().position(|one| *one == shown));
            self.film.replay = (!tries.is_empty()).then(|| Replay {
                tries,
                place: shown.unwrap_or(0),
                is_reading: before.as_ref().is_some_and(|before| before.is_reading),
                read: before.and_then(|before| before.read),
                compared: None,
            });
            self.film.combos = Some(Played {
                param: list.param,
                lists,
                path: path.clone(),
                went,
            });
        }
        let Some(replay) = &mut self.film.replay else {
            return false;
        };
        let is_wanted = |one: &Recorded| Some((one.fight, one.place)) == wanted;
        if let Some(place) = replay.tries.iter().position(is_wanted) {
            replay.place = place;
        }
        true
    }
}

impl Film {
    /// Shows one of the tries.
    pub(in crate::app::fights) fn go_to_try(&mut self, place: usize) {
        if let Some(replay) = &mut self.replay {
            replay.place = place.min(replay.tries.len() - 1);
        }
    }
}
