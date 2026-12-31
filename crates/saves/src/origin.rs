//! Which save a recorded fight was played from.
use crate::{
    Organizer, StoredEntryId,
    characters::Characters,
    games,
    meta::{self, Meta},
};
use anyhow::Result;
use bawa_core::EntryId;
use std::{sync::Arc, time::SystemTime};

/// What is known of a fight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Played {
    /// What the asker calls it.
    pub fight: i64,
    pub boss: String,
    pub character: String,
    /// The character's play time when it began, in milliseconds.
    pub play_time: u32,
    /// Unix time in milliseconds.
    pub began_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub fight: i64,
    pub save: StoredEntryId,
    /// Its path in the profile.
    pub name: String,
}

/// A save is for the boss that's fought this soon after it, in milliseconds of
/// play time.
const SOON: u32 = 10 * 60 * 1000;
/// Clocks and what the game counts as playing differ by a bit.
const SLACK: i64 = 5000;

/// The save among these it was played from, by the play time of its character
/// in each. That's the last one before the fight, unless the one that was
/// `loaded` at a time explains it.
fn choose(
    fight: &Played,
    saves: &[(EntryId, u32)],
    loaded: Option<(EntryId, i64)>,
) -> Option<(EntryId, u32)> {
    let since = |play_time: u32| fight.play_time.checked_sub(play_time.saturating_mul(1000));
    let before = || (saves.iter()).filter_map(|(save, at)| Some((*save, since(*at)?)));
    let is_loaded = |(save, since): &(EntryId, u32)| {
        loaded.is_some_and(|(loaded, at)| {
            let passed = fight.began_at - at;
            loaded == *save && passed >= 0 && i64::from(*since) <= passed + SLACK
        })
    };
    before()
        .find(is_loaded)
        .or_else(|| before().min_by_key(|(_, since)| *since))
}

impl Organizer {
    /// Finds the saves of a game that these fights were played from, and keeps
    /// the boss with those that are right before one. Fights nothing is known
    /// about are left out.
    pub fn origins(&mut self, game: &str, fights: &[Played]) -> Result<Vec<Origin>> {
        let saves = self.characters_of(game);
        let mut found = Vec::new();
        for fight in fights {
            let with: Vec<_> = (saves.iter())
                .filter_map(|(id, all)| Some((*id, all.named(&fight.character)?.play_time)))
                .collect();
            let Some((save, since)) = choose(fight, &with, self.last_load(game)) else {
                continue;
            };
            let entries = self.library().entries(save.profile())?;
            let Some(entry) = entries.get(save) else {
                continue;
            };
            let name = entries.relative_path(save).unwrap_or_default();
            let is_new =
                since <= SOON && !Meta::parse(entry.metadata()).fought.contains(&fight.boss);
            let save = match entry.stored_id().filter(|_| !is_new) {
                Some(id) => id,
                None => self.update_metadata(save, |map| {
                    if is_new {
                        meta::add_fought(map, &fight.boss);
                    }
                })?,
            };
            let fight = fight.fight;
            found.push(Origin { fight, save, name });
        }
        Ok(found)
    }

    /// Every save of a game that says who is in it.
    fn characters_of(&self, game: &str) -> Vec<(EntryId, Arc<Characters>)> {
        let library = self.library();
        let is_its = |row: &&bawa_core::Game| {
            games::identify(&row.name().to_string_lossy(), row.save_file_path())
                .is_some_and(|known| known.game == Some(game))
        };
        let profiles =
            (library.games().filter(is_its)).flat_map(|row| row.profiles().into_iter().flatten());
        profiles
            .filter_map(|profile| library.entries(profile.id()).ok())
            .flat_map(|entries| {
                (entries.walk(|_| true))
                    .filter(|item| entries.get(item.id).is_some_and(|entry| entry.is_file()))
                    .filter_map(|item| {
                        let file = entries.path(item.id)?;
                        Some((item.id, self.characters().read(game, &file)?))
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}

pub(crate) fn now() -> i64 {
    (SystemTime::now().duration_since(SystemTime::UNIX_EPOCH))
        .map_or(0, |time| time.as_millis() as i64)
}
