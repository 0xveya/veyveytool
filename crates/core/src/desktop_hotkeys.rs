//! Global hotkeys for any game, stored in `global-hotkeys.toml` and
//! registered with the desktop through [`veyveytool_hotkeys`].

use crate::{config, route::game_id};
use anyhow::Result;
use gubtool_bindings::Game;
use serde::{Deserialize, Serialize};
use std::path::Path;
pub use veyveytool_hotkeys::{Binding, Desktop, open_settings};

const FILE: &str = "global-hotkeys.toml";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hotkey {
    /// Game the command was picked for.
    pub game: String,
    /// Games the hotkey runs in; empty means only `game`. The command runs
    /// in whichever listed game is running and is skipped where missing.
    #[serde(default)]
    pub games: Vec<String>,
    pub command: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub combo: String,
}

impl Hotkey {
    pub fn game(&self) -> Option<Game> {
        crate::custom::GAMES
            .into_iter()
            .find(|game| game_id(*game) == self.game)
    }

    /// Every game this hotkey targets.
    pub fn targets(&self) -> Vec<String> {
        if self.games.is_empty() {
            vec![self.game.clone()]
        } else {
            self.games.clone()
        }
    }

    fn binding(&self, program: &Path) -> Binding {
        let mut args = vec![
            "command".into(),
            "run".into(),
            "--game".into(),
            self.targets().join(","),
            self.command.clone(),
        ];
        args.extend(self.value.clone());
        Binding {
            combo: self.combo.clone(),
            label: format!("veyveytool: {}", self.command),
            program: program.into(),
            args,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hotkeys {
    #[serde(default)]
    pub entries: Vec<Hotkey>,
    /// Flash the matching control in the workspace when a hotkey runs.
    #[serde(default = "yes")]
    pub flash: bool,
}

fn yes() -> bool {
    true
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            flash: true,
        }
    }
}

/// Games (route IDs) that have the command `name`.
pub fn games_with(name: &str) -> Vec<String> {
    crate::custom::GAMES
        .into_iter()
        .filter(|game| {
            gubtool_bindings::commands(*game)
                .get_command(name)
                .is_some()
        })
        .map(|game| game_id(game).to_owned())
        .collect()
}

/// Commands that can be bound for a game: (name, default value, description).
pub fn commands(game: Game) -> Vec<(String, Option<String>, String)> {
    let mut list: Vec<_> = gubtool_bindings::commands(game)
        .entries()
        .iter()
        .filter(|entry| crate::action::argument(entry.command).is_some())
        .map(|entry| {
            (
                entry.name.to_string(),
                crate::action::template_value(entry.command).map(str::to_owned),
                entry.command.to_string(),
            )
        })
        .collect();
    list.sort();
    list
}

impl Hotkeys {
    pub fn load() -> Result<Self> {
        config::load(FILE)
    }

    pub fn save(&self) -> Result<()> {
        config::save(FILE, self)
    }

    /// Bindings that have a combination, running `program`.
    pub fn bindings(&self, program: &Path) -> Vec<Binding> {
        self.entries
            .iter()
            .filter(|h| !h.combo.trim().is_empty())
            .map(|h| h.binding(program))
            .collect()
    }

    /// `combination<TAB>command` lines for manual desktop configuration.
    pub fn commands_text(&self, program: &Path) -> String {
        self.bindings(program)
            .iter()
            .map(|b| format!("{}\t{}", b.combo, b.shell_line()))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Register (or with `remove`, unregister) the bindings with `desktop`.
    pub fn apply(&self, desktop: Desktop, remove: bool) -> Result<String> {
        let program = std::env::current_exe()?;
        veyveytool_hotkeys::apply(desktop, &self.bindings(&program), remove, &config::dir()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkeys_map_to_command_run_bindings() {
        let all = Hotkeys {
            entries: vec![
                Hotkey {
                    game: "elden-ring".into(),
                    games: vec!["dark-souls-3".into(), "elden-ring".into()],
                    command: "no-death".into(),
                    value: Some("toggle".into()),
                    combo: "Ctrl+Alt+F1".into(),
                },
                Hotkey {
                    game: "elden-ring".into(),
                    games: Vec::new(),
                    command: "unbound".into(),
                    value: None,
                    combo: String::new(),
                },
            ],
            flash: true,
        };
        let bindings = all.bindings(Path::new("/bin/v"));
        assert_eq!(bindings.len(), 1);
        assert_eq!(
            bindings[0].shell_line(),
            "/bin/v command run --game dark-souls-3,elden-ring no-death toggle"
        );
        assert_eq!(all.entries[0].game(), Some(Game::EldenRing));
    }
}
