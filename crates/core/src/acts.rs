//! Persistent, shareable names for enemy AI acts, for every game.
//!
//! Names are keyed by game, then by enemy and act number. Dark Souls
//! Remastered identifies enemies by battle ID; other games use the target's
//! name. Names can be exported as a share code and merged from a friend's.
//! They are stored in `data.sqlite` (earlier versions wrote act-names.toml,
//! which the storage imports once).

use crate::{route::game_id, share};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use veyveytool_games::Game;

const KIND: &str = "acts";

/// enemy key -> act number (as text, for TOML keys) -> name
pub type EnemyActs = BTreeMap<String, BTreeMap<String, String>>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ActBook {
    #[serde(default)]
    pub games: BTreeMap<String, EnemyActs>,
}

#[derive(Serialize, Deserialize)]
struct Shared {
    game: String,
    enemies: EnemyActs,
}

/// Stable enemy key for act names.
pub fn enemy_key(game: Game, target: &crate::target::Target) -> String {
    match (game, target.battle_id) {
        (Game::DarkSouls1, Some(id)) => id.to_string(),
        _ if !target.name.trim().is_empty() => target.name.trim().to_owned(),
        _ => "any".into(),
    }
}

/// Act-name key for an enemy model when no target is locked on, matching
/// [`enemy_key`]: the battle id in Dark Souls Remastered, otherwise the name
/// the target view shows for that model (the game crate's chr name table).
pub fn model_key(game: Game, battle_id: Option<u32>, chr: u32) -> Option<String> {
    use veyveytool_games::{darksouls2, darksouls3, eldenring};
    let name = match game {
        Game::DarkSouls1 => return battle_id.map(|id| id.to_string()),
        Game::DarkSouls2 => darksouls2::resources::chr_names::CHR_NAMES
            .get(&(chr as i32))
            .copied(),
        Game::DarkSouls3 => darksouls3::resources::chr_names::CHR_NAMES
            .get(&chr)
            .copied(),
        Game::EldenRing => eldenring::resources::chr_names::CHR_NAMES
            .get(&(chr as i32))
            .copied(),
        _ => None,
    };
    name.map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
}

fn game_from_id(id: &str) -> Option<Game> {
    [
        Game::DarkSouls1,
        Game::DarkSouls2,
        Game::DarkSouls3,
        Game::Bloodborne,
        Game::EldenRing,
    ]
    .into_iter()
    .find(|game| game_id(*game) == id)
}

impl ActBook {
    /// Read every act name from storage (call off the UI thread).
    pub fn load() -> Result<Self> {
        Ok(Self::from_rows(veyveytool_storage::global()?.act_names()?))
    }

    /// Write changed names to storage (call off the UI thread).
    pub fn save(&self) -> Result<()> {
        veyveytool_storage::global()?.save_act_names(&self.rows())
    }

    pub fn from_rows(rows: Vec<veyveytool_storage::ActName>) -> Self {
        let mut book = Self::default();
        for row in rows {
            book.games
                .entry(row.game)
                .or_default()
                .entry(row.enemy)
                .or_default()
                .insert(row.act.to_string(), row.name);
        }
        book
    }

    pub fn rows(&self) -> Vec<veyveytool_storage::ActName> {
        let mut rows = Vec::with_capacity(
            self.games
                .values()
                .flat_map(|e| e.values())
                .map(BTreeMap::len)
                .sum(),
        );
        for (game, enemies) in &self.games {
            for (enemy, acts) in enemies {
                for (act, name) in acts {
                    if let Ok(act) = act.parse() {
                        rows.push(veyveytool_storage::ActName {
                            game: game.clone(),
                            enemy: enemy.clone(),
                            act,
                            name: name.clone(),
                        });
                    }
                }
            }
        }
        rows
    }

    pub fn name(&self, game: Game, enemy: &str, act: u32) -> Option<&str> {
        self.games
            .get(game_id(game))?
            .get(enemy)?
            .get(&act.to_string())
            .map(String::as_str)
    }

    /// Set or (with an empty name) clear an act name.
    pub fn set(&mut self, game: Game, enemy: &str, act: u32, name: &str) -> Result<()> {
        let name = name.trim();
        ensure!(
            name.chars().count() <= 64 && !name.chars().any(char::is_control),
            "Use up to 64 characters without control characters"
        );
        let enemies = self.games.entry(game_id(game).into()).or_default();
        if name.is_empty() {
            if let Some(acts) = enemies.get_mut(enemy) {
                acts.remove(&act.to_string());
                if acts.is_empty() {
                    enemies.remove(enemy);
                }
            }
        } else {
            enemies
                .entry(enemy.into())
                .or_default()
                .insert(act.to_string(), name.into());
        }
        Ok(())
    }

    pub fn count(&self, game: Game) -> usize {
        self.games
            .get(game_id(game))
            .map(|enemies| enemies.values().map(BTreeMap::len).sum())
            .unwrap_or(0)
    }

    /// Merge legacy Dark Souls Remastered names stored as `battle:act`.
    /// Returns whether anything new was added.
    pub fn merge_legacy_ds1(&mut self, legacy: &BTreeMap<String, String>) -> bool {
        let mut changed = false;
        for (key, name) in legacy {
            let Some((enemy, act)) = key.split_once(':') else {
                continue;
            };
            let acts = self
                .games
                .entry(game_id(Game::DarkSouls1).into())
                .or_default()
                .entry(enemy.into())
                .or_default();
            if !acts.contains_key(act) {
                acts.insert(act.into(), name.clone());
                changed = true;
            }
        }
        changed
    }

    pub fn export(&self, game: Game) -> Result<String> {
        share::encode(
            KIND,
            &Shared {
                game: game_id(game).into(),
                enemies: self.games.get(game_id(game)).cloned().unwrap_or_default(),
            },
        )
    }

    /// Merge names from a share code; existing names are kept.
    /// Returns the game and how many names were added.
    pub fn import(&mut self, code: &str) -> Result<(Game, usize)> {
        let shared: Shared = share::decode(KIND, code)?;
        let game = game_from_id(&shared.game)
            .ok_or_else(|| anyhow::anyhow!("Unknown game {}", shared.game))?;
        let total: usize = shared.enemies.values().map(|acts| acts.len()).sum();
        ensure!(
            total <= 20_000,
            "The share code has too many act names ({total})"
        );
        let mut added = 0;
        for (enemy, acts) in shared.enemies {
            for (act, name) in acts {
                let Ok(act) = act.parse::<u32>() else {
                    continue;
                };
                if self.name(game, &enemy, act).is_none()
                    && self.set(game, &enemy, act, &name).is_ok()
                {
                    added += 1;
                }
            }
        }
        Ok((game, added))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_share_and_merge_without_overwriting() {
        let mut mine = ActBook::default();
        mine.set(Game::EldenRing, "Margit", 3010, "Delayed slam")
            .unwrap();
        let mut friend = ActBook::default();
        friend
            .set(Game::EldenRing, "Margit", 3010, "Other name")
            .unwrap();
        friend
            .set(Game::EldenRing, "Margit", 3020, "Dagger throw")
            .unwrap();
        let (game, added) = mine
            .import(&friend.export(Game::EldenRing).unwrap())
            .unwrap();
        assert_eq!((game, added), (Game::EldenRing, 1));
        assert_eq!(
            mine.name(Game::EldenRing, "Margit", 3010),
            Some("Delayed slam")
        );
        assert_eq!(
            mine.name(Game::EldenRing, "Margit", 3020),
            Some("Dagger throw")
        );
        mine.set(Game::EldenRing, "Margit", 3010, "").unwrap();
        assert_eq!(mine.count(Game::EldenRing), 1);
        let restored: ActBook = toml::from_str(&toml::to_string(&mine).unwrap()).unwrap();
        assert_eq!(restored, mine);
        assert_eq!(ActBook::from_rows(mine.rows()), mine);
    }

    #[test]
    fn legacy_ds1_names_migrate_once() {
        let legacy = BTreeMap::from([("410000:1".to_string(), "Opening slash".to_string())]);
        let mut book = ActBook::default();
        assert!(book.merge_legacy_ds1(&legacy));
        assert!(!book.merge_legacy_ds1(&legacy));
        assert_eq!(
            book.name(Game::DarkSouls1, "410000", 1),
            Some("Opening slash")
        );
    }
}
