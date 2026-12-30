//! Command-palette catalog and fuzzy matching for any frontend.
use crate::{
    action, catalog,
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
    Copy(String),
    Settings(&'static str),
    /// A single setting, in a section of a page.
    Setting {
        page: &'static str,
        section: String,
    },
    EventLog,
    /// Taking over what other tools have.
    Import,
    /// Looking for a note, by its name or in the text of all.
    Notes {
        in_text: bool,
    },
}
#[derive(Clone, Debug)]
pub struct Entry {
    pub label: String,
    pub detail: String,
    pub destination: Destination,
    scope: char,
    search_detail: String,
}
impl Entry {
    pub fn setting(name: String, page: &'static str, section: String) -> Self {
        let detail = format!("Settings · {page} · {section}");
        Self::new(name, detail, Destination::Setting { page, section }, ' ')
    }
    fn new(label: String, detail: String, destination: Destination, scope: char) -> Self {
        let search_detail = detail.clone();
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
            search_detail,
        }
    }
}
#[derive(Default)]
pub struct Index {
    pub entries: Vec<Entry>,
}
impl Index {
    /// These entries and more.
    pub fn with(&self, more: &[Entry]) -> Self {
        Self {
            entries: [self.entries.as_slice(), more].concat(),
        }
    }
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
        for tab in Tab::ALL {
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
            ("Find a note", Destination::Notes { in_text: false }),
            ("Search in every note", Destination::Notes { in_text: true }),
        ] {
            add(label.into(), "Command".into(), destination, '>');
        }
        add(
            "Import from other tools".into(),
            "TarnishedTool, SilkySouls, practice tools, AutoHitCounter, HitCounterManager, \
             peepoRun and save organizers"
                .into(),
            Destination::Import,
            '>',
        );
        for section in [
            "Appearance",
            "Game folders",
            "Global hotkeys",
            "Hits",
            "Navigation",
            "Practice",
            "Saves",
            "Saves keys",
            "Game panel",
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
        for own in (crate::own::ALL.into_iter()).filter(|own| own.is_for(game)) {
            for (value, _) in own.forms {
                add(
                    format!("{} {value} (copy CLI)", own.name),
                    "CLI hotkey template".into(),
                    Destination::Copy(cli(game, own.name, Some(value))),
                    '>',
                );
            }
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
        let raw = if scope.is_some() {
            trimmed[1..].trim()
        } else {
            trimmed
        };
        let query = expand_aliases(raw);
        let rows = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| scope.is_none_or(|scope| e.scope == scope))
            .map(|(i, e)| (i, e.label.as_str(), e.search_detail.as_str()));
        let mut found = veyveytool_fuzzy::score_rows(rows, &query);
        found.sort_by_key(|&(score, i)| {
            (
                matches!(self.entries[i].destination, Destination::Copy(_)),
                u32::MAX - score,
                self.entries[i].label.len(),
                i,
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
/// Tells which labels match `query`, with the shared fuzzy matcher (`hp`
/// expands to `health`).
pub fn label_filter(query: &str) -> impl FnMut(&str) -> bool + use<> {
    veyveytool_fuzzy::filter(&expand_aliases(query))
}

fn expand_aliases(query: &str) -> String {
    query
        .split_whitespace()
        .map(|word| {
            if word.eq_ignore_ascii_case("hp") {
                "health"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
