//! Command-palette catalog and fuzzy matching for any frontend.
use crate::{
    action,
    appearance::Appearance,
    catalog,
    domain::{Section, Tab},
    game::{GAMES, Game},
    library::{self, Library},
    route::game_id,
};

#[derive(Clone, Debug)]
pub enum Destination {
    Tab(Tab),
    Feature(Section),
    Game(Game),
    Control(Section, usize),
    Resource(Library, usize),
    Scan,
    Detach,
    Theme(Appearance),
    Copy(String),
    Settings(&'static str),
    EventLog,
}
#[derive(Clone, Debug)]
pub struct Entry {
    pub label: String,
    pub detail: String,
    pub destination: Destination,
    scope: char,
    title_key: String,
    key: String,
}
impl Entry {
    fn new(label: String, detail: String, destination: Destination, scope: char) -> Self {
        let title_key = normalize(&label);
        let key = normalize(&format!("{label} {detail}"));
        Self {
            label,
            // Keep feature descriptions searchable without displaying subtitles.
            detail: if matches!(destination, Destination::Feature(_)) {
                "Feature".into()
            } else {
                detail
            },
            destination,
            scope,
            title_key,
            key,
        }
    }
}
pub struct Index {
    pub entries: Vec<Entry>,
}
impl Index {
    pub fn empty() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
    pub fn new(game: Game) -> Self {
        let mut entries = Vec::new();
        let mut add = |label: String, detail: String, destination, scope| {
            entries.push(Entry::new(label, detail, destination, scope))
        };
        for tab in [Tab::Home, Tab::Practice, Tab::Saves, Tab::Settings] {
            add(
                tab.label().into(),
                "Workspace".into(),
                Destination::Tab(tab),
                ' ',
            );
        }
        for game in GAMES {
            add(
                game.to_string(),
                format!("Game · {}", game_id(game)),
                Destination::Game(game),
                '@',
            );
        }
        for section in Section::ALL.into_iter().filter(|s| s.available(game)) {
            add(
                section.label().into(),
                section.description().into(),
                Destination::Feature(section),
                ' ',
            );
            for (index, command) in catalog::controls(game, section).iter().enumerate() {
                add(
                    command.to_string(),
                    section.label().into(),
                    Destination::Control(section, index),
                    ' ',
                );
            }
        }
        for library in [Library::Checkpoints, Library::Bosses, Library::Items] {
            for (index, entry) in library::entries(game, library).into_iter().enumerate() {
                add(
                    entry.name,
                    entry.detail,
                    Destination::Resource(library, index),
                    '#',
                );
            }
        }
        for (label, destination) in [
            ("Scan", Destination::Scan),
            ("Detach", Destination::Detach),
            ("Event log", Destination::EventLog),
        ] {
            add(label.into(), "Command".into(), destination, '>');
        }
        for appearance in Appearance::ALL {
            add(
                format!("Theme {}", appearance.label()),
                "Appearance".into(),
                Destination::Theme(appearance),
                '>',
            );
        }
        for section in [
            "Appearance",
            "Game folders",
            "Global hotkeys",
            "Navigation",
            "Practice",
            "Saves",
            "Saves keys",
            "Startup spawn",
            "Updates",
        ] {
            if section == "Game folders" && !cfg!(feature = "inspector") {
                continue;
            }
            add(
                format!("Settings · {section}"),
                "Settings".into(),
                Destination::Settings(section),
                ' ',
            );
        }
        for value in ["off", "on"] {
            add(
                format!("{} {value} (copy CLI)", crate::startup_spawn::COMMAND),
                "CLI hotkey template".into(),
                Destination::Copy(cli(game, crate::startup_spawn::COMMAND, Some(value))),
                '>',
            );
        }
        for (value, _) in crate::saves::hotkeys() {
            add(
                format!("{} {value} (copy CLI)", crate::saves::COMMAND),
                "CLI hotkey template".into(),
                Destination::Copy(cli(game, crate::saves::COMMAND, Some(value))),
                '>',
            );
        }
        for entry in crate::game::commands(game).entries() {
            if action::argument(entry.command).is_some() {
                add(
                    format!("{} (copy CLI)", entry.name),
                    "CLI hotkey template".into(),
                    Destination::Copy(cli(game, entry.name, action::template_value(entry.command))),
                    '>',
                );
            }
        }
        if game == Game::DarkSouls1 {
            add(
                "Settings · DS1 shortcuts".into(),
                "Editable global bindings and Niri registration".into(),
                Destination::Settings("DS1 shortcuts"),
                ' ',
            );
            for (name, label) in crate::hotkey::SHORTCUTS.iter().copied().chain([
                ("heal-over-time-toggle", "Heal over time"),
                ("skin-color-randomize", "New random skin color"),
                (
                    "skin-color-random-toggle",
                    "New random skin color each load",
                ),
                ("skin-color-reload", "Reload area to show skin color"),
            ]) {
                let argument = crate::game::commands(game)
                    .get_command(name)
                    .and_then(action::template_value);
                add(
                    format!("{label} shortcut (copy CLI)"),
                    "Resident CLI hotkey template".into(),
                    Destination::Copy(cli(game, name, argument)),
                    '>',
                );
            }
        }
        Self { entries }
    }
    pub fn search(&self, query: &str) -> Vec<usize> {
        let trimmed = query.trim();
        let scope = trimmed
            .chars()
            .next()
            .filter(|c| matches!(c, '>' | '@' | '#'));
        let query = normalize(if scope.is_some() {
            &trimmed[1..]
        } else {
            trimmed
        });
        let mut found: Vec<_> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| scope.is_none_or(|scope| e.scope == scope))
            .filter_map(|(i, e)| {
                let score = if query.is_empty()
                    || query == e.title_key
                    || (query == "hp" && e.title_key.starts_with("health"))
                {
                    0
                } else if e.title_key.starts_with(&query) {
                    1
                } else {
                    query.split_whitespace().try_fold(2u16, |score, token| {
                        let penalty = if e
                            .title_key
                            .split_whitespace()
                            .any(|word| word.starts_with(token))
                        {
                            2
                        } else if e.title_key.contains(token) {
                            5
                        } else if e.key.contains(token) {
                            10
                        } else if token.len() >= 3 && {
                            let mut chars = e.title_key.chars();
                            token.chars().all(|c| chars.any(|other| c == other))
                        } {
                            20
                        } else {
                            return None;
                        };
                        Some(score.saturating_add(penalty))
                    })?
                };
                Some((score, i))
            })
            .collect();
        found.sort_by_key(|(score, i)| {
            (
                matches!(self.entries[*i].destination, Destination::Copy(_)),
                *score,
                *i,
            )
        });
        found.into_iter().take(50).map(|(_, i)| i).collect()
    }
}
pub fn cli(game: Game, name: &str, value: Option<&str>) -> String {
    let mut command = format!("veyveytool command run --game {} {name}", game_id(game));
    if let Some(value) = value {
        command.push(' ');
        command.push_str(value);
    }
    command
}
/// Match jump-history labels with the palette's case-insensitive word/subsequence rules.
pub fn fuzzy_matches(label: &str, query: &str) -> bool {
    let label = normalize(label);
    normalize(query).split_whitespace().all(|word| {
        label.contains(word)
            || (word == "hp" && label.contains("health"))
            || (word.len() >= 3 && {
                let mut chars = label.chars();
                word.chars().all(|c| chars.any(|other| c == other))
            })
    })
}

fn normalize(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
