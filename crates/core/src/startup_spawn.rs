//! Spawn an item when a new character first loads (a "startup spawn").
//!
//! The setting lives in its own file, separate from every other preference.
//! It is read from disk each time a new character loads and written with
//! load-modify-save. That keeps the file the only source of truth, so an
//! older in-memory copy (another window, the CLI, a settings save for an
//! unrelated toggle) can never switch a disabled spawn back on.
use crate::{config, route};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use veyveytool_games::Game;

pub(crate) const FILE: &str = "startup-spawn.toml";
/// CLI and resident command name: `veyveytool command run --game ds1 startup-spawn off`.
pub const COMMAND: &str = "startup-spawn";
/// Argument forms accepted by [`COMMAND`], for `command list` and copy buttons.
pub const ARGUMENT: &str = "on|off|toggle|clear|<id>";

/// Games that report when a new character first loads. Only these can run a
/// startup spawn. Every game has the setting and the switch; this says which
/// ones can act on it. So far only Dark Souls
/// Remastered exposes a new-game signal (`darksouls1::state::StateTracker`).
/// Elden Ring detects new games internally but keeps it private, and DS2,
/// DS3 and Bloodborne read no in-game time at all.
pub fn supported(game: Game) -> bool {
    matches!(game, Game::DarkSouls1)
}

/// Why a game has no startup spawn yet, for the disabled switch.
pub fn unsupported_reason(game: Game) -> Option<String> {
    (!supported(game)).then(|| {
        format!("{game} does not report new games to veyveytool yet, so nothing can spawn there")
    })
}

/// What a game can spawn on new game, for labels ("weapon").
pub fn noun(game: Game) -> &'static str {
    match game {
        Game::DarkSouls1 => "weapon",
        _ => "item",
    }
}

/// [`noun`] with its article ("a weapon", "an item").
pub fn a_noun(game: Game) -> &'static str {
    match game {
        Game::DarkSouls1 => "a weapon",
        _ => "an item",
    }
}

/// The catalog name of a startup item, or `None` if the game cannot spawn it.
pub fn item_name(game: Game, id: u32) -> Option<&'static str> {
    use veyveytool_games::darksouls1::resources::{ITEMS, ItemGroup};
    match game {
        Game::DarkSouls1 => ITEMS
            .iter()
            .find(|item| item.id == id && item.group == ItemGroup::Weapons)
            .map(|item| item.name),
        _ => None,
    }
}

/// The startup spawn for one game.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(default)]
pub struct Entry {
    /// The checkbox. Off means nothing spawns, whatever `item` holds.
    pub enabled: bool,
    /// The chosen item, kept while disabled so turning it back on is one click.
    pub item: Option<u32>,
}

impl Entry {
    /// The item to spawn on the next new game, if any.
    pub fn active(self) -> Option<u32> {
        self.item.filter(|_| self.enabled)
    }
}

/// A change to one game's startup spawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Enabled(bool),
    Toggle,
    /// Choose an item and turn the spawn on.
    Item(u32),
    /// Forget the item and turn the spawn off.
    Clear,
}

impl Change {
    /// Parse a CLI argument: `on`, `off`, `toggle`, `clear` or an item id.
    pub fn parse(value: Option<&str>) -> Result<Self> {
        let value = value.map(str::trim).unwrap_or_default();
        Ok(match value.to_ascii_lowercase().as_str() {
            "on" | "true" | "1" => Self::Enabled(true),
            "off" | "false" | "0" => Self::Enabled(false),
            "toggle" => Self::Toggle,
            "clear" | "none" => Self::Clear,
            "" => bail!("Supply {ARGUMENT}"),
            id => Self::Item(
                id.parse()
                    .map_err(|_| anyhow::anyhow!("Supply {ARGUMENT}, not {value:?}"))?,
            ),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Settings {
    /// Keyed by [`route::game_id`].
    #[schemars(schema_with = "crate::settings::by_game::<Entry>")]
    games: BTreeMap<String, Entry>,
}

impl Settings {
    pub fn load() -> Result<Self> {
        config::load(FILE)
    }

    fn save(&self) -> Result<()> {
        config::save(FILE, self)
    }

    /// When the file last changed, to pick up edits from other processes.
    pub fn modified() -> Option<std::time::SystemTime> {
        config::modified(FILE)
    }

    pub fn get(&self, game: Game) -> Entry {
        self.games
            .get(route::game_id(game))
            .copied()
            .unwrap_or_default()
    }

    /// Apply `change` in memory. Fails, changing nothing, when the game has no
    /// startup spawn, the item is not spawnable, or there is no item to enable.
    pub fn apply(&mut self, game: Game, change: Change) -> Result<Entry> {
        // Switching off is always allowed, so no game can ever get stuck on.
        if let (Some(reason), Change::Enabled(true) | Change::Toggle | Change::Item(_)) =
            (unsupported_reason(game), change)
        {
            bail!("{reason}");
        }
        let mut entry = self.get(game);
        match change {
            Change::Enabled(enabled) => entry.enabled = enabled,
            Change::Toggle => entry.enabled = !entry.enabled,
            Change::Item(id) => {
                ensure!(
                    item_name(game, id).is_some(),
                    "{id} is not {} that {game} can spawn",
                    a_noun(game)
                );
                entry = Entry {
                    enabled: true,
                    item: Some(id),
                };
            }
            Change::Clear => entry = Entry::default(),
        }
        ensure!(
            !entry.enabled || entry.item.is_some(),
            "Choose {} in Items first",
            a_noun(game)
        );
        if entry == Entry::default() {
            self.games.remove(route::game_id(game));
        } else {
            self.games.insert(route::game_id(game).into(), entry);
        }
        Ok(entry)
    }

    /// Adopt a spawn saved by an older build. The old builds had no switch:
    /// a saved item always spawned, so it stays enabled, now visibly. Returns
    /// whether anything changed; an existing entry always wins.
    fn adopt_legacy(&mut self, game: Game, item: u32) -> bool {
        if self.games.contains_key(route::game_id(game)) || item_name(game, item).is_none() {
            return false;
        }
        self.games.insert(
            route::game_id(game).into(),
            Entry {
                enabled: true,
                item: Some(item),
            },
        );
        true
    }
}

/// Load, change and save one game's startup spawn. Returns the saved settings.
pub fn update(game: Game, change: Change) -> Result<Settings> {
    let mut settings = Settings::load()?;
    settings.apply(game, change)?;
    settings.save()?;
    Ok(settings)
}

/// Move an older build's `auto_weapon` into this file.
pub(crate) fn migrate_legacy(game: Game, item: u32) -> Result<()> {
    let mut settings = Settings::load()?;
    if settings.adopt_legacy(game, item) {
        settings.save()?;
    }
    Ok(())
}

/// A one-line description, e.g. "Dark Souls Remastered: off (Zweihander)".
pub fn describe(game: Game, entry: Entry) -> String {
    let state = if entry.enabled { "on" } else { "off" };
    match entry
        .item
        .map(|id| item_name(game, id).unwrap_or("unknown item"))
    {
        Some(name) => format!("Startup spawn for {game}: {state} ({name})"),
        None => format!("Startup spawn for {game}: {state}"),
    }
}

/// `veyveytool command run --game <game> startup-spawn <on|off|toggle|clear|id>`.
///
/// Edits the settings file directly: it needs neither the game nor an open
/// window. A running window reloads the file within a second, and the game
/// worker reads it again on every new game.
pub fn run_cli(game: Game, value: Option<&str>) -> Result<()> {
    let change = Change::parse(value)?;
    let settings = update(game, change)?;
    println!("{}", describe(game, settings.get(game)));
    Ok(())
}

/// Spawn the startup item into the attached game.
pub(crate) fn spawn(game: Game, id: u32) -> Result<()> {
    use veyveytool_games::darksouls1::{item::Infusion, resources};
    match game {
        Game::DarkSouls1 => resources::ITEMS
            .iter()
            .find(|item| item.id == id && item.group == resources::ItemGroup::Weapons)
            .ok_or_else(|| anyhow::anyhow!("The startup weapon is no longer in the catalog"))?
            .spawn_request(1, 0, Infusion::Normal)?
            .spawn(),
        _ => bail!("{game} has no startup spawn"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weapon() -> u32 {
        use veyveytool_games::darksouls1::resources::{ITEMS, ItemGroup};
        ITEMS
            .iter()
            .find(|item| item.group == ItemGroup::Weapons)
            .unwrap()
            .id
    }

    fn round_trip(settings: &Settings) -> Settings {
        toml::from_str(&toml::to_string_pretty(settings).unwrap()).unwrap()
    }

    #[test]
    fn unchecking_stops_the_spawn_and_survives_a_restart() {
        let game = Game::DarkSouls1;
        let mut settings = Settings::default();
        settings.apply(game, Change::Item(weapon())).unwrap();
        assert_eq!(round_trip(&settings).get(game).active(), Some(weapon()));
        settings.apply(game, Change::Enabled(false)).unwrap();
        let restored = round_trip(&settings);
        assert_eq!(restored.get(game).active(), None);
        // The choice is remembered, so re-checking needs no new pick.
        assert_eq!(restored.get(game).item, Some(weapon()));
        let mut restored = restored;
        restored.apply(game, Change::Toggle).unwrap();
        assert_eq!(restored.get(game).active(), Some(weapon()));
        restored.apply(game, Change::Clear).unwrap();
        assert_eq!(restored, Settings::default());
    }

    #[test]
    fn invalid_changes_leave_the_settings_untouched() {
        let mut settings = Settings::default();
        assert!(settings.apply(Game::DarkSouls1, Change::Toggle).is_err());
        assert!(settings.apply(Game::DarkSouls1, Change::Item(1)).is_err());
        for game in [
            Game::DarkSouls2,
            Game::DarkSouls3,
            Game::Bloodborne,
            Game::EldenRing,
        ] {
            assert!(!supported(game));
            assert!(settings.apply(game, Change::Enabled(true)).is_err());
            assert!(settings.apply(game, Change::Toggle).is_err());
            assert!(settings.apply(game, Change::Item(weapon())).is_err());
            // Turning off never fails, whatever the game supports.
            assert!(settings.apply(game, Change::Enabled(false)).is_ok());
            assert!(settings.apply(game, Change::Clear).is_ok());
        }
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn legacy_auto_weapon_is_adopted_once_and_never_overrides() {
        let game = Game::DarkSouls1;
        let mut settings = Settings::default();
        assert!(settings.adopt_legacy(game, weapon()));
        assert_eq!(settings.get(game).active(), Some(weapon()));
        settings.apply(game, Change::Enabled(false)).unwrap();
        // A stale legacy value must not switch a disabled spawn back on.
        assert!(!settings.adopt_legacy(game, weapon()));
        assert_eq!(settings.get(game).active(), None);
        assert!(!Settings::default().adopt_legacy(game, 1));
    }

    #[test]
    fn cli_arguments_parse() {
        assert_eq!(Change::parse(Some("off")).unwrap(), Change::Enabled(false));
        assert_eq!(Change::parse(Some(" ON ")).unwrap(), Change::Enabled(true));
        assert_eq!(Change::parse(Some("toggle")).unwrap(), Change::Toggle);
        assert_eq!(Change::parse(Some("clear")).unwrap(), Change::Clear);
        assert_eq!(Change::parse(Some("42")).unwrap(), Change::Item(42));
        assert!(Change::parse(None).is_err());
        assert!(Change::parse(Some("sword")).is_err());
    }
}
