//! What a hotkey can do without the tree in sight.
use crate::{EntryId, Organizer, RunOrder, View, is_v0};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quick {
    Load,
    Next,
    Previous,
    Random,
    /// Load the save for the split this many after the active save's.
    Split(isize),
    /// Load the save for the split being played.
    Here,
    Import,
    /// `None` switches between the two.
    ReadOnly(Option<bool>),
}

/// What a hotkey did.
#[derive(Clone, Debug)]
pub struct Done {
    pub said: String,
    /// The save it was about.
    pub save: Option<EntryId>,
}

impl Quick {
    /// Every form a hotkey can be bound to, and what to call it.
    pub const ALL: [(&str, &str); 9] = [
        ("load", "Load the active save"),
        ("next", "Load the next save"),
        ("previous", "Load the previous save"),
        ("random", "Load a random save"),
        ("split", "Load the current split's save"),
        ("next-split", "Load the next split's save"),
        ("previous-split", "Load the previous split's save"),
        ("import", "Import the game's save"),
        ("read-only", "Turn read-only on or off"),
    ];

    pub fn parse(text: &str) -> Result<Self> {
        Ok(match text.trim().to_ascii_lowercase().as_str() {
            "load" => Self::Load,
            "next" => Self::Next,
            "previous" | "prev" => Self::Previous,
            "random" => Self::Random,
            "split" => Self::Here,
            "next-split" => Self::Split(1),
            "previous-split" | "prev-split" => Self::Split(-1),
            "import" => Self::Import,
            "read-only" => Self::ReadOnly(None),
            "read-only-on" => Self::ReadOnly(Some(true)),
            "read-only-off" => Self::ReadOnly(Some(false)),
            _ => bail!(
                "Supply {}, not {text:?}",
                Self::ALL.map(|(name, _)| name).join("|")
            ),
        })
    }

    /// Whether it goes by the splits of a run, so needs their order.
    pub fn is_for_run(self) -> bool {
        matches!(self, Self::Split(_) | Self::Here)
    }

    /// Do it, and say what was done.
    pub fn run(self, organizer: &mut Organizer, order: Option<&RunOrder>) -> Result<Done> {
        let no_run = "no run is open, and the active save isn't in one";
        let loaded = match self {
            Self::Load => organizer.load_active(),
            Self::Next => organizer.load_beside(1),
            Self::Previous => organizer.load_beside(-1),
            Self::Random => organizer.load_random(),
            Self::Split(step) => organizer.load_split(order.context(no_run)?, step),
            Self::Here => organizer.load_here(order.context(no_run)?),
            Self::Import => return Self::import(organizer, Map::new()),
            Self::ReadOnly(to) => {
                let now = organizer
                    .view()
                    .read_only
                    .context("the game has no save file yet")?;
                let to = to.unwrap_or(!now);
                organizer.set_read_only(to)?;
                let state = if to { "read-only" } else { "writable" };
                return Ok(Done {
                    said: format!("The save file is {state}"),
                    save: None,
                });
            }
        };
        let (save, name) = loaded?;
        Ok(Done {
            said: format!("Loaded {name}"),
            save: Some(save),
        })
    }

    /// Import the game's save with what's known about it, and make it active.
    pub fn import(organizer: &mut Organizer, about: Map<String, Value>) -> Result<Done> {
        let save = organizer.import(None, about, true)?;
        let view = organizer.view();
        let name = view.node(save).map_or("the save", |node| &node.name);
        Ok(Done {
            said: format!("Imported {name}"),
            save: Some(save),
        })
    }
}

/// Open a library, unless that would upgrade it without asking.
pub fn open(state_dir: &Path) -> Result<Organizer> {
    ensure!(
        !is_v0(state_dir),
        "{} is in bawa 0.1's format. Upgrade it in the Saves tab, or with `veyveytool saves upgrade`",
        state_dir.display()
    );
    Organizer::open(state_dir)
}

/// Make the game called `name` the active one: by its name in the library, its
/// known name or a short one (`ds3`), or veyveytool's id for it.
pub fn choose_game(organizer: &mut Organizer, name: &str) -> Result<()> {
    let view = organizer.view();
    let game = game_named(&view, name)
        .with_context(|| format!("the save library has no game {name:?}"))?;
    if view.game != Some(game) {
        organizer.set_game(game)?;
    }
    Ok(())
}

fn game_named(view: &View, name: &str) -> Option<crate::GameId> {
    let exact = |row: &&crate::GameRow| row.name.eq_ignore_ascii_case(name);
    if let Some(row) = view.games.iter().find(exact) {
        return Some(row.id);
    }
    let wanted = crate::games::named(name)?;
    // Two libraries of one game: stay on the one in use.
    let mut matching = view
        .games
        .iter()
        .filter(|row| row.known.is_some_and(|known| known.name == wanted.name));
    let first = matching.next()?;
    Some(
        std::iter::once(first)
            .chain(matching)
            .find(|row| Some(row.id) == view.game)
            .unwrap_or(first)
            .id,
    )
}
