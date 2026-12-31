//! Per-game remembered launch settings, stored as plain TOML (`launch.toml`).

use crate::LaunchGame;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

/// File name inside veyveytool's configuration directory.
pub const FILE: &str = "launch.toml";

fn games_schema(generator: &mut SchemaGenerator) -> Schema {
    let value = generator.subschema_for::<GameLaunchOptions>();
    let properties: serde_json::Map<_, _> = LaunchGame::ALL
        .into_iter()
        .map(|game| (game.id().to_owned(), value.clone().to_value()))
        .collect();
    json_schema!({
        "type": "object",
        "properties": properties,
        "additionalProperties": false
    })
}

/// Persisted per-game launch choices.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct LaunchConfig {
    /// Remembered options keyed by game id (`dark-souls-1`, `elden-ring`, …).
    #[schemars(schema_with = "games_schema")]
    pub games: BTreeMap<LaunchGame, GameLaunchOptions>,
}

impl LaunchConfig {
    /// Remembered options for `game`, or sensible defaults if never configured.
    pub fn for_game(&self, game: LaunchGame) -> GameLaunchOptions {
        self.games
            .get(&game)
            .cloned()
            .unwrap_or_else(|| GameLaunchOptions::default_for(game))
    }

    /// Update the stored options for `game`.
    pub fn set_game(&mut self, game: LaunchGame, options: GameLaunchOptions) {
        self.games.insert(game, options);
    }

    /// Copy for the export to Lua, without what only the app sets.
    pub fn portable(&self) -> Self {
        let mut copy = self.clone();
        copy.games.retain(|&game, opts| {
            opts.executable = None;
            opts.env.clear();
            opts.gamescope_args.clear();
            *opts != GameLaunchOptions::default_for(game) && *opts != GameLaunchOptions::default()
        });
        copy
    }
}

fn default_true() -> bool {
    true
}

/// Launch options remembered per game. What could start another program isn't in
/// the schema, so that an `init.lua` from somebody else can't set it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct GameLaunchOptions {
    /// Manually selected executable (for non-Steam installs, or an explicit override).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub executable: Option<PathBuf>,
    /// Start offline and without Easy Anti-Cheat (when the game has EAC).
    #[serde(default = "default_true")]
    pub offline_no_eac: bool,
    /// Automatically attach veyveytool after starting (when the game supports it).
    #[serde(default = "default_true")]
    pub auto_attach: bool,
    /// Skip intro/title logos on start (when veyveytool has a patch for the game).
    #[serde(default = "default_true")]
    pub skip_logos: bool,
    /// Optional custom workspace ID to open when starting this game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<u64>,
    /// Apply env vars and wrappers parsed from Steam's existing launch options
    /// (read-only; Steam's configuration is never edited).
    #[serde(default)]
    pub use_steam_launch_options: bool,
    /// Extra arguments passed to the game executable.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub args: String,
    /// Extra environment variables (`KEY=VALUE`, newline or whitespace separated).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[schemars(skip)]
    pub env: String,
    /// Linux: enable MangoHud overlay.
    #[serde(default)]
    pub mangohud: bool,
    /// Linux: wrap launch with `gamemoderun`.
    #[serde(default)]
    pub gamemode: bool,
    /// Linux: wrap launch with `gamescope`.
    #[serde(default)]
    pub gamescope: bool,
    /// Linux: arguments passed to `gamescope` before `--`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[schemars(skip)]
    pub gamescope_args: String,
    /// Linux: enable Proton/DXVK HDR environment variables.
    #[serde(default)]
    pub hdr: bool,
    /// Linux: chosen Proton tool id (`None` = use Steam's default for this game).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proton: Option<String>,
}

impl Default for GameLaunchOptions {
    fn default() -> Self {
        Self {
            executable: None,
            offline_no_eac: true,
            auto_attach: true,
            skip_logos: true,
            workspace_id: None,
            use_steam_launch_options: false,
            args: String::new(),
            env: String::new(),
            mangohud: false,
            gamemode: false,
            gamescope: false,
            gamescope_args: String::new(),
            hdr: false,
            proton: None,
        }
    }
}

impl GameLaunchOptions {
    /// Protected launches must never trigger practice hooks or logo patches.
    pub fn can_attach(&self, game: LaunchGame) -> bool {
        game.practice_game().is_some() && (!game.has_eac() || self.offline_no_eac)
    }

    /// Sensible defaults tailored to `game`.
    pub fn default_for(game: LaunchGame) -> Self {
        Self {
            offline_no_eac: game.has_eac(),
            auto_attach: game.practice_game().is_some(),
            skip_logos: game.supports_logo_skip(),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_round_trip_preserves_every_choice() {
        let mut cfg = LaunchConfig::default();
        let opts = GameLaunchOptions {
            executable: Some(PathBuf::from("/games/eldenring.exe")),
            offline_no_eac: true,
            auto_attach: true,
            skip_logos: false,
            workspace_id: Some(7),
            use_steam_launch_options: true,
            args: "-windowed".into(),
            env: "DXVK_HUD=fps".into(),
            mangohud: true,
            gamemode: true,
            gamescope: false,
            gamescope_args: "-W 1920 -H 1080 -f".into(),
            hdr: true,
            proton: Some("GE-Proton11-6-x86_64".into()),
        };
        cfg.set_game(LaunchGame::EldenRing, opts.clone());
        let text = toml::to_string_pretty(&cfg).unwrap();
        let back: LaunchConfig = toml::from_str(&text).unwrap();
        assert_eq!(back.for_game(LaunchGame::EldenRing), opts);
    }

    #[test]
    fn empty_toml_gives_sensible_defaults() {
        let cfg: LaunchConfig = toml::from_str("").unwrap();
        let er = cfg.for_game(LaunchGame::EldenRing);
        assert!(er.offline_no_eac);
        assert!(er.auto_attach);
        assert!(er.skip_logos);
        assert!(!er.use_steam_launch_options);

        let sekiro = cfg.for_game(LaunchGame::Sekiro);
        assert!(!sekiro.offline_no_eac);
        assert!(!sekiro.auto_attach);
        assert!(!sekiro.skip_logos);
    }
}
