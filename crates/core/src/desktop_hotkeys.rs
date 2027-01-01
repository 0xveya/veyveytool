//! Global hotkeys for any game, stored in `global-hotkeys.toml` and
//! registered with the desktop through [`veyveytool_hotkeys`].

use crate::{config, route::game_id};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;
pub use veyveytool_controller::{Gesture, Recorder, Timing as PadTiming};
use veyveytool_games::{Command, Game};
pub use veyveytool_hotkeys::{
    Binding, Desktop, Rules, Taken, combination, from_keystroke, is_alone, is_applied,
    open_settings, set_game,
};
#[cfg(windows)]
pub use veyveytool_hotkeys::{Listener, listen, set_recording, start_recording};
#[cfg(target_os = "linux")]
pub use veyveytool_hotkeys::{Listener, listen_alone};

pub const FILE: &str = "global-hotkeys.toml";

/// What opens and closes the panel.
const TOGGLE: &str = "toggle";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Hotkey {
    /// Game the command was picked for.
    #[schemars(schema_with = "crate::settings::game")]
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
    /// Controller gesture ("R1+R2", "R1, R1"), recognized while veyveytool
    /// is open; empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pad: String,
}

impl Hotkey {
    pub fn game(&self) -> Option<Game> {
        crate::custom::GAMES
            .into_iter()
            .find(|game| game_id(*game) == self.game)
    }

    fn check(&self) -> Result<()> {
        let targets = self.targets();
        for id in &targets {
            let is_known = crate::custom::GAMES
                .into_iter()
                .any(|game| game_id(game) == *id);
            anyhow::ensure!(is_known, "There's no game {id:?}");
        }
        let is_command = crate::own::get(&self.command).is_some()
            || self.command == crate::startup_spawn::COMMAND
            || (crate::custom::GAMES.into_iter())
                .filter(|game| targets.iter().any(|id| id == game_id(*game)))
                .any(|game| {
                    veyveytool_games::commands(game)
                        .get_command(&self.command)
                        .is_some()
                });
        anyhow::ensure!(is_command, "None of its games has this command");
        combination(&self.combo)?;
        if !self.pad.trim().is_empty() {
            self.pad.parse::<Gesture>().map_err(anyhow::Error::msg)?;
        }
        Ok(())
    }

    /// Every game this hotkey targets.
    pub fn targets(&self) -> Vec<String> {
        if self.games.is_empty() {
            vec![self.game.clone()]
        } else {
            self.games.clone()
        }
    }

    /// Whether it runs this command in the game.
    pub fn runs(&self, game: Game, command: &str) -> bool {
        let id = game_id(game);
        self.command == command
            && match self.games.as_slice() {
                [] => self.game == id,
                games => games.iter().any(|game| game == id),
            }
    }

    /// Whether it opens the panel in the game, with a key.
    pub fn opens_panel(&self) -> bool {
        self.command == crate::own::PANEL.name
            && self.argument().is_none_or(|value| value == TOGGLE)
            && !self.combo.trim().is_empty()
    }

    /// Whether its command runs with a value the user chooses.
    pub fn takes_value(&self) -> bool {
        self.is_any(|command| crate::action::template_value(command).is_some())
    }

    /// Whether that value is a number, which can go up and down as well.
    pub fn takes_number(&self) -> bool {
        self.is_any(crate::step::takes_number)
    }

    fn is_any(&self, is: impl Fn(&Command) -> bool) -> bool {
        // A key of our own isn't a command of a game.
        crate::own::get(&self.command).is_none()
            && (crate::custom::GAMES.into_iter())
                .filter_map(|game| veyveytool_games::commands(game).get_command(&self.command))
                .any(is)
    }

    /// The value to run the command with; none while it is left empty.
    pub fn argument(&self) -> Option<String> {
        let value = self.value.as_deref()?.trim();
        (!value.is_empty()).then(|| value.to_owned())
    }

    /// What it does, in a few words.
    pub fn label(&self) -> String {
        let value = self.value.as_deref().map(str::trim);
        crate::own::get(&self.command).map_or_else(
            || display_name(&self.command),
            |own| own.description(value).to_owned(),
        )
    }

    fn binding(&self, program: &Path) -> Binding {
        let mut args = vec![
            "command".into(),
            "run".into(),
            "--game".into(),
            self.targets().join(","),
            self.command.clone(),
        ];
        args.extend(self.argument());
        Binding {
            combo: self.combo.clone(),
            label: if crate::own::get(&self.command).is_some() {
                format!("veyveytool: {}", self.label())
            } else {
                format!("veyveytool: {}", self.command)
            },
            program: program.into(),
            args,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Hotkeys {
    #[serde(default)]
    pub entries: Vec<Hotkey>,
    /// Flash the matching control in the workspace when a hotkey runs.
    #[serde(default = "yes")]
    pub flash: bool,
    /// Show over the game what a hotkey for recording fights did.
    #[serde(default = "yes")]
    pub on_screen: bool,
    /// Windows: run them only while the attached game has the focus. Elsewhere
    /// they belong to the desktop.
    #[serde(default)]
    pub only_in_game: bool,
    /// Windows: the game gets their keys too.
    #[serde(default)]
    pub share_keys: bool,
    /// The game panel got its key. Whoever takes it away doesn't get it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(extend("x-lua" = false))]
    pub has_panel_key: bool,
}

/// The settings in `file` with the key of the panel, if it still gets one.
pub(crate) fn complete(file: toml::Table) -> toml::Table {
    let with_key = || {
        let hotkeys: Hotkeys = file.clone().try_into().ok()?;
        toml::Table::try_from(hotkeys.with_panel_key()).ok()
    };
    with_key().unwrap_or(file)
}

/// What's wrong with hotkeys, if anything.
pub(crate) fn check(settings: toml::Table) -> Result<(), String> {
    let hotkeys: Hotkeys =
        (settings.try_into()).map_err(|error: toml::de::Error| error.message().to_owned())?;
    (hotkeys.entries.iter()).try_for_each(|hotkey| {
        let wrong = |error| format!("{}: {error:#}", hotkey.command);
        hotkey.check().map_err(wrong)
    })
}

fn yes() -> bool {
    true
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            flash: true,
            on_screen: true,
            only_in_game: false,
            share_keys: false,
            has_panel_key: false,
        }
    }
}

/// Games (route IDs) that have the command `name`.
pub fn games_with(name: &str) -> Vec<String> {
    crate::custom::GAMES
        .into_iter()
        .filter(|game| {
            crate::own::get(name).is_some_and(|own| own.is_for(*game))
                || veyveytool_games::commands(*game)
                    .get_command(name)
                    .is_some()
        })
        .map(|game| game_id(game).to_owned())
        .collect()
}

/// Readable name for a bindable command ("animation-speed" -> "Animation Speed"),
/// taken from the first game that has it; falls back to the raw name.
pub fn display_name(name: &str) -> String {
    if let Some(own) = crate::own::get(name) {
        return own.label.into();
    }
    crate::custom::GAMES
        .into_iter()
        .find_map(|game| {
            veyveytool_games::commands(game)
                .entries()
                .iter()
                .find(|entry| entry.name == name)
                .map(|entry| entry.command.to_string())
        })
        .unwrap_or_else(|| name.to_owned())
}

/// Commands that can be bound for a game: (name, default value, description).
pub fn commands(game: Game) -> Vec<(String, Option<String>, String)> {
    let mut list: Vec<_> = veyveytool_games::commands(game)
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
        .chain(
            crate::own::ALL
                .into_iter()
                .filter(|own| own.is_for(game))
                .flat_map(|own| {
                    (own.forms.iter()).map(|(value, description)| {
                        (
                            own.name.to_owned(),
                            Some((*value).to_owned()),
                            (*description).to_owned(),
                        )
                    })
                }),
        )
        .collect();
    list.sort();
    list
}

impl Hotkeys {
    /// How [`listen`] treats them.
    pub fn rules(&self) -> Rules {
        Rules {
            only_in_game: self.only_in_game,
            share: self.share_keys,
        }
    }

    pub fn load() -> Result<Self> {
        config::load(FILE)
    }

    /// Right Shift opens the game panel, as in many other games' tools, unless
    /// it has a key already or that one is taken.
    fn with_panel_key(mut self) -> Self {
        const KEY: &str = veyveytool_hotkeys::ALONE[0];
        let panel = &crate::own::PANEL;
        if std::mem::replace(&mut self.has_panel_key, true) {
            return self;
        }
        let opens = |hotkey: &Hotkey| {
            hotkey.command == panel.name && hotkey.argument().is_none_or(|value| value == TOGGLE)
        };
        let is_free = (self.entries.iter())
            .filter(|hotkey| !hotkey.combo.trim().is_empty())
            .all(|hotkey| !opens(hotkey) && hotkey.combo != KEY);
        if !is_free {
            return self;
        }
        if let Some(hotkey) = self.entries.iter_mut().find(|hotkey| opens(hotkey)) {
            hotkey.combo = KEY.into();
            return self;
        }
        let games = games_with(panel.name);
        self.entries.push(Hotkey {
            game: games.first().cloned().unwrap_or_default(),
            games,
            command: panel.name.into(),
            value: Some(TOGGLE.into()),
            combo: KEY.into(),
            pad: String::new(),
        });
        self
    }

    /// The combination that opens the panel in this game.
    pub fn panel_combo(&self, game: Game) -> Option<&str> {
        let panel = crate::own::PANEL.name;
        (self.entries.iter())
            .filter(|hotkey| hotkey.runs(game, panel))
            .filter(|hotkey| hotkey.argument().is_none_or(|value| value == TOGGLE))
            .map(|hotkey| hotkey.combo.trim())
            .find(|combo| !combo.is_empty())
    }

    pub fn save(&self) -> Result<()> {
        config::save(FILE, self)
    }

    /// Load, moving an unreadable file aside instead of overwriting it later.
    pub fn load_or_backup() -> (Self, Option<String>) {
        let (hotkeys, problem): (Self, _) = config::load_or_backup(FILE);
        (hotkeys.with_panel_key(), problem)
    }

    /// Bindings that have a combination for the desktop, running `program`.
    pub fn bindings(&self, program: &Path) -> Vec<Binding> {
        self.entries
            .iter()
            .filter(|h| !h.combo.trim().is_empty() && !is_alone(h.combo.trim()))
            .map(|h| h.binding(program))
            .collect()
    }

    /// `(entry index, gesture)` for every hotkey with a valid controller
    /// gesture, plus a message per invalid one.
    pub fn pad_bindings(&self) -> (Vec<(usize, Gesture)>, Vec<String>) {
        let mut bindings = Vec::new();
        let mut problems = Vec::new();
        for (index, hotkey) in self.entries.iter().enumerate() {
            if hotkey.pad.trim().is_empty() {
                continue;
            }
            match hotkey.pad.parse::<Gesture>() {
                Ok(gesture) if bindings.iter().any(|(_, g)| *g == gesture) => {
                    problems.push(format!("{} reuses {gesture}", hotkey.command))
                }
                Ok(gesture) => bindings.push((index, gesture)),
                Err(error) => problems.push(format!("{}: {error}", hotkey.command)),
            }
        }
        (bindings, problems)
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

    /// The hotkeys that `desktop` or another program has as well.
    pub fn taken(&self, desktop: Desktop) -> Result<Vec<Taken>> {
        let program = std::env::current_exe()?;
        veyveytool_hotkeys::taken(desktop, &self.bindings(&program), &config::dir()?)
    }
}

/// Listen for the configured hotkeys in this process until it is stopped
/// (Windows). Each hotkey runs in whichever of its games is running, through
/// an open veyveytool window when there is one. Also listens for Dark Souls
/// Remastered shortcuts when enabled in DS1 practice settings.
pub fn listen_blocking() -> Result<()> {
    #[cfg(windows)]
    {
        enum Action<'a> {
            Global(&'a Hotkey),
            Ds1(String, Option<String>),
        }
        let hotkeys = Hotkeys::load()?;
        let ds1 = crate::ds1_practice::Settings::load().ok();
        let mut combos = Vec::new();
        let mut actions = Vec::new();
        for hotkey in &hotkeys.entries {
            if !hotkey.combo.trim().is_empty() {
                combos.push(hotkey.combo.clone());
                actions.push(Action::Global(hotkey));
            }
        }
        if let Some(ds1) = &ds1
            && ds1.global_hotkeys
        {
            for (name, _) in crate::hotkey::SHORTCUTS {
                if let Some(combo) = ds1.hotkeys.get(*name)
                    && !combo.trim().is_empty()
                {
                    let value = veyveytool_games::commands(Game::DarkSouls1)
                        .get_command(name)
                        .and_then(crate::action::template_value)
                        .map(str::to_owned);
                    combos.push(combo.clone());
                    actions.push(Action::Ds1((*name).to_owned(), value));
                }
            }
        }
        anyhow::ensure!(!combos.is_empty(), "No hotkeys have a key combination yet");
        let (_listener, fired) = veyveytool_hotkeys::listen(&combos, hotkeys.rules())?;
        eprintln!(
            "Listening for {} hotkeys; press Ctrl+C to stop",
            combos.len()
        );
        for index in fired {
            match &actions[index] {
                Action::Global(hotkey) => {
                    let games: Vec<Game> = hotkey
                        .targets()
                        .iter()
                        .filter_map(|id| {
                            crate::custom::GAMES.into_iter().find(|g| game_id(*g) == id)
                        })
                        .collect();
                    if let Err(error) =
                        crate::hotkey::run_any(&games, None, &hotkey.command, hotkey.argument())
                    {
                        eprintln!("{} ({}): {error:#}", hotkey.command, hotkey.combo);
                    }
                }
                Action::Ds1(name, value) => {
                    if let Err(error) =
                        crate::hotkey::shortcut(Game::DarkSouls1, None, name, value.clone())
                    {
                        eprintln!("{name} ({}): {error:#}", combos[index]);
                    }
                }
            }
        }
        Ok(())
    }
    #[cfg(not(windows))]
    anyhow::bail!(
        "On Linux, hotkeys are registered with your desktop from Settings → Global hotkeys"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_left_empty_keeps_its_field_and_runs_without_one() {
        let mut hotkey = Hotkey {
            game: "elden-ring".into(),
            games: Vec::new(),
            command: "no-death".into(),
            value: Some(" on ".into()),
            combo: String::new(),
            pad: String::new(),
        };
        assert!(hotkey.takes_value());
        assert_eq!(hotkey.argument().as_deref(), Some("on"));
        hotkey.value = Some("  ".into());
        assert!(hotkey.takes_value());
        assert_eq!(hotkey.argument(), None);
        hotkey.command = crate::saves::COMMAND.into();
        assert!(!hotkey.takes_value());
        hotkey.command = crate::fights::hotkey::COMMAND.into();
        hotkey.value = Some("toggle".into());
        assert!(!hotkey.takes_value());
        assert_eq!(hotkey.label(), "Start or stop recording boss fights");
    }

    #[test]
    fn the_panel_gets_its_key_once() {
        let hotkeys = Hotkeys::default().with_panel_key();
        let panel = &hotkeys.entries[0];
        assert_eq!(
            (panel.command.as_str(), panel.combo.as_str()),
            ("panel", "RShift")
        );
        assert_eq!(panel.targets().len(), crate::custom::GAMES.len());
        assert!(
            hotkeys.bindings(Path::new("/bin/v")).is_empty(),
            "not the desktop's"
        );
        // Taken away, or another one.
        let mut cleared = hotkeys.clone();
        cleared.entries.clear();
        assert!(cleared.with_panel_key().entries.is_empty());
        let mut other = Hotkeys {
            entries: hotkeys.entries,
            ..Hotkeys::default()
        };
        other.entries[0].combo = "Ctrl+F1".into();
        assert_eq!(other.with_panel_key().entries[0].combo, "Ctrl+F1");
    }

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
                    pad: "R1+R2".into(),
                },
                Hotkey {
                    game: "elden-ring".into(),
                    games: Vec::new(),
                    command: "unbound".into(),
                    value: None,
                    combo: String::new(),
                    pad: "R1+R2".into(),
                },
            ],
            ..Hotkeys::default()
        };
        let bindings = all.bindings(Path::new("/bin/v"));
        assert_eq!(bindings.len(), 1);
        assert_eq!(
            bindings[0].shell_line(),
            "/bin/v command run --game dark-souls-3,elden-ring no-death toggle"
        );
        assert_eq!(all.entries[0].game(), Some(Game::EldenRing));
        let (pads, problems) = all.pad_bindings();
        assert_eq!(pads.len(), 1);
        assert_eq!(problems, ["unbound reuses R1+R2"]);
    }
}
