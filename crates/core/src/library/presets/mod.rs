//! Named item loadouts, sets of graces or bonfires, and positions of each game.
//!
//! Entries are stored by catalog name and flag, never by list index, and use
//! TarnishedTool's JSON field names so its exported files import as they are.
//! Every edit reads the game's file, changes it and writes it back, so two
//! windows or the CLI never overwrite each other with stale copies.
mod ertool;
mod item;
mod place;
mod silky;
mod site;
#[cfg(test)]
mod tests;

use super::Action;
use crate::{config, domain::Section, workspace::Context};
use anyhow::{Context as _, Result, bail, ensure};
pub use item::Item;
pub use place::Place;
use serde::{Deserialize, Serialize};
pub use site::Site;
use std::{
    collections::{HashMap, HashSet},
    time::SystemTime,
};
use veyveytool_game::position::Position;
use veyveytool_games::{Game, eldenring as er};

/// The file of every game that has presets.
pub(crate) const FILES: [(Game, &str); 4] = [
    (Game::DarkSouls1, "darksouls1-presets.toml"),
    (Game::DarkSouls2, "darksouls2-presets.toml"),
    (Game::DarkSouls3, "darksouls3-presets.toml"),
    (Game::EldenRing, "elden-ring-presets.toml"),
];
const MAX_IMPORT: usize = 4 * 1024 * 1024;
const BETWEEN_ITEMS: std::time::Duration = std::time::Duration::from_millis(10);

fn file(game: Game) -> Result<&'static str> {
    (FILES.iter())
        .find(|(of, _)| *of == game)
        .map(|(_, file)| *file)
        .with_context(|| format!("{game} has no presets"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Items spawned together (TarnishedTool's custom loadouts).
    Loadout,
    /// Graces unlocked together (TarnishedTool's grace presets), or bonfires
    /// lit together.
    Graces,
    /// Single positions to come back to (TarnishedTool's custom warps).
    Positions,
}

/// The presets of one kind of one game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shelf {
    pub game: Game,
    pub kind: Kind,
}

impl Shelf {
    /// The presets that belong on a page.
    pub fn of(context: Context) -> Option<Self> {
        let kind = match context.section {
            Section::Items => Kind::Loadout,
            Section::Travel => Kind::Graces,
            _ => return None,
        };
        Some(Self {
            game: context.game,
            kind,
        })
        .filter(|shelf| shelf.exists())
    }

    /// Whether the game has presets of this kind: graces and bonfires need a
    /// way to unlock them from outside.
    pub fn exists(self) -> bool {
        match self.kind {
            Kind::Loadout | Kind::Positions => file(self.game).is_ok(),
            Kind::Graces => matches!(
                self.game,
                Game::DarkSouls2 | Game::DarkSouls3 | Game::EldenRing
            ),
        }
    }

    pub fn noun(self) -> &'static str {
        match self.kind {
            Kind::Loadout => "loadout",
            Kind::Graces if self.game != Game::EldenRing => "bonfire preset",
            Kind::Graces => "grace preset",
            Kind::Positions => "position",
        }
    }

    /// What one entry is called.
    pub fn entry(self) -> &'static str {
        match self.kind {
            Kind::Loadout => "item",
            Kind::Graces if self.game != Game::EldenRing => "bonfire",
            Kind::Graces => "grace",
            Kind::Positions => "position",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Loadout {
    pub name: String,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Route {
    pub name: String,
    pub graces: Vec<Site>,
}

/// A change to the saved presets.
#[derive(Clone, Debug)]
pub enum Edit {
    Create(Kind, String),
    Delete(Kind, String),
    /// Remove entry `usize` from a preset.
    Remove(Kind, String, usize),
    /// Add the item selected in the Items browser to a loadout.
    AddItem(String, Box<Action>),
    /// Add the grace or bonfire at this catalog index to a preset.
    AddGrace(String, usize),
    /// Keep a position under this name.
    AddPosition(String, Position),
    /// Merge a JSON export of this tool or TarnishedTool, SilkySouls'
    /// `CustomLoadouts.csv`, ERTool's `builds.txt` and `grace_profiles.txt`, or
    /// the positions of any of them.
    Import(Kind, String),
}

/// The presets of one game.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Presets {
    pub loadouts: Vec<Loadout>,
    pub graces: Vec<Route>,
    pub positions: Vec<Place>,
}

fn check_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty() && name.chars().count() <= 100 && !name.chars().any(char::is_control),
        "Use a name of 1–100 characters"
    );
    Ok(())
}

/// `name`, or `name (2)`, `name (3)`… when it is taken.
fn unique(name: &str, taken: &[&str]) -> String {
    let mut candidate = name.to_owned();
    let mut n = 1;
    while taken.contains(&candidate.as_str()) {
        n += 1;
        candidate = format!("{name} ({n})");
    }
    candidate
}

/// An export is a JSON array; a single preset object works too.
fn parse_list<T: serde::de::DeserializeOwned>(json: &str) -> Result<Vec<T>> {
    ensure!(json.len() <= MAX_IMPORT, "The file is over 4 MiB");
    let json = json.trim().trim_start_matches('\u{feff}');
    ensure!(!json.is_empty(), "Nothing to import");
    if json.starts_with('{') {
        return Ok(vec![serde_json::from_str(json).context("Not a preset")?]);
    }
    serde_json::from_str(json).context("Not a list of presets")
}

/// What came of the presets in a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Merged {
    /// The new ones, with how many entries each has.
    pub added: Vec<(String, usize)>,
    /// How many were here already.
    pub same: usize,
    /// Why entries were left out.
    pub skipped: Vec<String>,
}

impl Merged {
    /// What `check` takes, or `None` if entries were left out and none remains.
    fn known<T>(&mut self, all: Vec<T>, check: impl Fn(T) -> Result<T>) -> Option<Vec<T>> {
        let was_empty = all.is_empty();
        let known: Vec<T> = all
            .into_iter()
            .filter_map(|entry| match check(entry) {
                Ok(entry) => Some(entry),
                Err(error) => {
                    self.skipped.push(format!("{error:#}"));
                    None
                }
            })
            .collect();
        (was_empty || !known.is_empty()).then_some(known)
    }
}

/// A named list of entries.
trait Preset {
    type Entry: PartialEq;
    fn new(name: String, entries: Vec<Self::Entry>) -> Self;
    fn name(&self) -> &str;
    fn entries(&self) -> &[Self::Entry];
}

impl Preset for Loadout {
    type Entry = Item;
    fn new(name: String, items: Vec<Item>) -> Self {
        Self { name, items }
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn entries(&self) -> &[Item] {
        &self.items
    }
}

impl Preset for Route {
    type Entry = Site;
    fn new(name: String, graces: Vec<Site>) -> Self {
        Self { name, graces }
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn entries(&self) -> &[Site] {
        &self.graces
    }
}

/// Adds one to those here, unless it is here already, maybe with a number.
fn merge_into<T: Preset>(
    here: &mut Vec<T>,
    name: &str,
    entries: Option<Vec<T::Entry>>,
    merged: &mut Merged,
) {
    let Some(entries) = entries else { return };
    let name = name.trim();
    if let Err(error) = check_name(name) {
        merged.skipped.push(format!("{error:#}"));
        return;
    }
    let numbered = format!("{name} (");
    let is_same = |known: &T| {
        (known.name() == name || known.name().starts_with(&numbered)) && known.entries() == entries
    };
    if here.iter().any(is_same) {
        merged.same += 1;
        return;
    }
    let taken: Vec<_> = here.iter().map(T::name).collect();
    let name = unique(name, &taken);
    merged.added.push((name.clone(), entries.len()));
    here.push(T::new(name, entries));
}

fn plural(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

impl Presets {
    pub fn load(game: Game) -> Result<Self> {
        config::load(file(game)?)
    }

    pub fn names(&self, kind: Kind) -> Vec<String> {
        match kind {
            Kind::Loadout => self.loadouts.iter().map(|p| p.name.clone()).collect(),
            Kind::Graces => self.graces.iter().map(|p| p.name.clone()).collect(),
            Kind::Positions => self.positions.iter().map(|p| p.name.clone()).collect(),
        }
    }

    /// The entry labels of a preset, or `None` if there is no such preset.
    pub fn labels(&self, kind: Kind, name: &str) -> Option<Vec<String>> {
        match kind {
            Kind::Loadout => self
                .loadouts
                .iter()
                .find(|p| p.name == name)
                .map(|p| p.items.iter().map(Item::label).collect()),
            Kind::Graces => self
                .graces
                .iter()
                .find(|p| p.name == name)
                .map(|p| p.graces.iter().map(Site::label).collect()),
            Kind::Positions => None,
        }
    }

    /// Every preset of `kind` as JSON, for Elden Ring the way TarnishedTool
    /// writes it.
    pub fn export(&self, kind: Kind) -> Result<String> {
        Ok(match kind {
            Kind::Loadout => serde_json::to_string_pretty(&self.loadouts)?,
            Kind::Graces => serde_json::to_string_pretty(&self.graces)?,
            Kind::Positions => place::export(&self.positions)?,
        })
    }

    /// Apply `edit` in memory and say what changed.
    pub fn apply(&mut self, game: Game, edit: Edit) -> Result<String> {
        match edit {
            Edit::Create(kind, name) => {
                let name = name.trim().to_owned();
                check_name(&name)?;
                ensure!(!self.names(kind).contains(&name), "{name} already exists");
                match kind {
                    Kind::Loadout => self.loadouts.push(Loadout {
                        name: name.clone(),
                        items: Vec::new(),
                    }),
                    Kind::Graces => self.graces.push(Route {
                        name: name.clone(),
                        graces: Vec::new(),
                    }),
                    Kind::Positions => bail!("Save where you stand"),
                }
                Ok(format!("Created {name}"))
            }
            Edit::Delete(kind, name) => {
                let before = self.names(kind).len();
                match kind {
                    Kind::Loadout => self.loadouts.retain(|p| p.name != name),
                    Kind::Graces => self.graces.retain(|p| p.name != name),
                    Kind::Positions => self.positions.retain(|p| p.name != name),
                }
                ensure!(
                    self.names(kind).len() < before,
                    "No {} named {name}",
                    Shelf { game, kind }.noun()
                );
                Ok(format!("Deleted {name}"))
            }
            Edit::Remove(kind, name, index) => {
                let removed = match kind {
                    Kind::Loadout => {
                        let preset = self.loadout(&name)?;
                        ensure!(index < preset.items.len(), "Choose an entry");
                        preset.items.remove(index).label()
                    }
                    Kind::Graces => {
                        let preset = self.route(&name)?;
                        ensure!(index < preset.graces.len(), "Choose an entry");
                        preset.graces.remove(index).name
                    }
                    Kind::Positions => bail!("A position has no entries"),
                };
                Ok(format!("Removed {removed} from {name}"))
            }
            Edit::AddItem(name, action) => {
                ensure!(action.game == game, "Choose an item of {game}");
                let item = Item::from_action(&action)?;
                let label = item.label();
                self.loadout(&name)?.items.push(item);
                Ok(format!("Added {label} to {name}"))
            }
            Edit::AddGrace(name, index) => {
                let site = Site::at(game, index).context("Choose an entry")?;
                let preset = self.route(&name)?;
                ensure!(
                    !preset.graces.iter().any(|g| g.flag_id == site.flag_id),
                    "{name} already has {}",
                    site.name
                );
                let message = format!("Added {} to {name}", site.name);
                preset.graces.push(site);
                Ok(message)
            }
            Edit::AddPosition(name, position) => {
                let name = name.trim();
                check_name(name)?;
                let name = unique(name, &self.position_names());
                let message = format!("Saved {name}");
                self.positions.push(Place::new(game, name, position));
                Ok(message)
            }
            Edit::Import(kind, json) => self.import(Shelf { game, kind }, &json),
        }
    }

    fn position_names(&self) -> Vec<&str> {
        self.positions.iter().map(|p| &*p.name).collect()
    }

    fn loadout(&mut self, name: &str) -> Result<&mut Loadout> {
        self.loadouts
            .iter_mut()
            .find(|p| p.name == name)
            .with_context(|| format!("No loadout named {name}"))
    }

    fn route(&mut self, name: &str) -> Result<&mut Route> {
        self.graces
            .iter_mut()
            .find(|p| p.name == name)
            .with_context(|| format!("No preset named {name}"))
    }

    /// Merges presets from a file and says what came of it.
    fn import(&mut self, shelf: Shelf, text: &str) -> Result<String> {
        let merged = self.merge(shelf, text)?;
        let added = merged.added.len();
        ensure!(
            added + merged.same + merged.skipped.len() > 0,
            "Nothing to import"
        );
        let mut message = match (added, merged.same) {
            (0, 1..) => format!("Every {} is here already", shelf.noun()),
            _ => format!("Imported {}", plural(added, shelf.noun())),
        };
        if let Some(first) = merged.skipped.first() {
            message.push_str(&format!(
                "; skipped {} ({first})",
                plural(merged.skipped.len(), "unknown entry")
            ));
        }
        Ok(message)
    }

    /// Adds the presets of an export of this tool, TarnishedTool, SilkySouls or
    /// ERTool. Entries this catalog doesn't know are skipped, never fatal; a
    /// clashing name gets a number, and what is here already doesn't come again.
    pub fn merge(&mut self, shelf: Shelf, text: &str) -> Result<Merged> {
        let Shelf { game, kind } = shelf;
        let mut merged = Merged::default();
        match kind {
            Kind::Loadout => {
                let is_elden_ring = game == Game::EldenRing;
                let presets = match silky::loadouts(text) {
                    Some(presets) => presets,
                    None => (is_elden_ring.then(|| ertool::loadouts(text)).flatten())
                        .map_or_else(|| parse_list::<Loadout>(text), Ok)?,
                };
                for Loadout { name, items } in presets {
                    let check = |item: Item| item.check(game).map(|()| item);
                    let items = merged.known(items, check);
                    merge_into(&mut self.loadouts, &name, items, &mut merged);
                }
            }
            Kind::Graces => {
                let presets = match ertool::routes(text) {
                    Some(presets) if game == Game::EldenRing => presets,
                    _ => parse_list::<Route>(text)?,
                };
                for Route { name, graces } in presets {
                    let known = merged.known(graces, |site: Site| site.known(game));
                    let sites = known.map(|mut sites| {
                        let mut seen = HashSet::new();
                        sites.retain(|site| seen.insert(site.flag_id));
                        sites
                    });
                    merge_into(&mut self.graces, &name, sites, &mut merged);
                }
            }
            Kind::Positions => {
                let places = merged.known(place::parse(game, text)?, |place| place.known(game));
                for mut place in places.into_iter().flatten() {
                    place.name = place.name.trim().into();
                    if let Err(error) = check_name(&place.name) {
                        merged.skipped.push(format!("{error:#}"));
                        continue;
                    }
                    if self.positions.iter().any(|p| p.position == place.position) {
                        merged.same += 1;
                        continue;
                    }
                    place.name = unique(&place.name, &self.position_names());
                    merged.added.push((place.name.clone(), 1));
                    self.positions.push(place);
                }
            }
        }
        Ok(merged)
    }

    /// Spawn a loadout, unlock a preset's graces or go to a position in the
    /// attached game.
    pub fn run(&self, shelf: Shelf, name: &str) -> Result<String> {
        let Shelf { game, kind } = shelf;
        if game == Game::EldenRing {
            er::utils::player_loaded_check()?;
        }
        match kind {
            Kind::Positions => {
                let mut positions = self.positions.iter();
                let place = positions
                    .find(|p| p.name == name)
                    .with_context(|| format!("No position named {name}"))?;
                place.go(game)?;
                Ok(format!("At {name}"))
            }
            Kind::Loadout => {
                let preset = self
                    .loadouts
                    .iter()
                    .find(|p| p.name == name)
                    .with_context(|| format!("No loadout named {name}"))?;
                ensure!(!preset.items.is_empty(), "{name} has no items yet");
                let total = preset.items.len();
                for (done, item) in preset.items.iter().enumerate() {
                    // The same pause as between the items of a category.
                    if done > 0 && game != Game::EldenRing {
                        std::thread::sleep(BETWEEN_ITEMS);
                    }
                    item.spawn(game).with_context(|| {
                        format!(
                            "{name}: stopped at {} after {done} of {total}",
                            item.item_name
                        )
                    })?;
                }
                Ok(format!("Spawned {name} ({})", plural(total, "item")))
            }
            Kind::Graces => {
                let preset = self
                    .graces
                    .iter()
                    .find(|p| p.name == name)
                    .with_context(|| format!("No preset named {name}"))?;
                let entry = shelf.entry();
                ensure!(!preset.graces.is_empty(), "{name} has no {entry}s yet");
                let mut unlocked = 0;
                for site in &preset.graces {
                    let done = (site.unlock(game))
                        .with_context(|| format!("{name}: stopped at {}", site.name))?;
                    unlocked += usize::from(done);
                }
                if unlocked == 0 {
                    bail!("{name} only has DLC {entry}s, and the DLC isn't available");
                }
                let total = preset.graces.len();
                let verb = if game == Game::EldenRing {
                    "Unlocked"
                } else {
                    "Lit"
                };
                Ok(if unlocked == total {
                    format!("{verb} {name} ({})", plural(total, entry))
                } else {
                    format!(
                        "{verb} {unlocked} of {total} {entry}s in {name}; the rest need the DLC"
                    )
                })
            }
        }
    }
}

/// What the service does with presets.
#[derive(Clone, Debug)]
pub enum Command {
    /// Change the saved presets. No attachment needed.
    Edit(Edit),
    /// Spawn a loadout, unlock a grace preset or go to a position.
    Run(Kind, String),
    /// Keep where the player stands under a name.
    SavePosition(String),
}

/// Where the player stands in the attached game.
pub fn here(game: Game) -> Result<Position> {
    Place::here(game)
}

/// Load, apply `edit`, save; the file stays the one source of truth.
pub fn update(game: Game, edit: Edit) -> Result<(Presets, String)> {
    let mut presets = Presets::load(game)?;
    let message = presets.apply(game, edit)?;
    config::save(file(game)?, &presets)?;
    Ok((presets, message))
}

/// Writes the presets of a game that were loaded and changed.
pub fn save(game: Game, presets: &Presets) -> Result<()> {
    config::save(file(game)?, presets)
}

/// The presets of every game.
#[derive(Clone, Debug, Default)]
pub struct Shelves(HashMap<Game, Presets>);

impl Shelves {
    pub fn load() -> Result<Self> {
        (FILES.iter())
            .map(|(game, _)| Ok((*game, Presets::load(*game)?)))
            .collect::<Result<_>>()
            .map(Self)
    }

    /// When each game's file was last written.
    pub fn modified() -> [Option<SystemTime>; 4] {
        FILES.map(|(_, file)| config::modified(file))
    }

    pub fn of(&self, game: Game) -> &Presets {
        static NONE: Presets = Presets {
            loadouts: Vec::new(),
            graces: Vec::new(),
            positions: Vec::new(),
        };
        self.0.get(&game).unwrap_or(&NONE)
    }

    pub(crate) fn set(&mut self, game: Game, presets: Presets) {
        self.0.insert(game, presets);
    }
}
