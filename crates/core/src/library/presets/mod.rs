//! Named item loadouts, and sets of graces or bonfires, of each game.
//!
//! Entries are stored by catalog name and flag, never by list index, and use
//! TarnishedTool's JSON field names so its exported files import as they are.
//! Every edit reads the game's file, changes it and writes it back, so two
//! windows or the CLI never overwrite each other with stale copies.
mod item;
mod silky;
mod site;
#[cfg(test)]
mod tests;

use super::Action;
use crate::{config, domain::Section, workspace::Context};
use anyhow::{Context as _, Result, bail, ensure};
pub use item::Item;
use serde::{Deserialize, Serialize};
pub use site::Site;
use std::{collections::HashMap, time::SystemTime};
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
            Kind::Loadout => file(self.game).is_ok(),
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
        }
    }

    /// What one entry is called.
    pub fn entry(self) -> &'static str {
        match self.kind {
            Kind::Loadout => "item",
            Kind::Graces if self.game != Game::EldenRing => "bonfire",
            Kind::Graces => "grace",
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
    /// Merge a JSON export of this tool or TarnishedTool, or SilkySouls'
    /// `CustomLoadouts.csv`.
    Import(Kind, String),
}

/// The presets of one game.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Presets {
    pub loadouts: Vec<Loadout>,
    pub graces: Vec<Route>,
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
        }
    }

    /// Every preset of `kind` as JSON, for Elden Ring the way TarnishedTool
    /// writes it.
    pub fn export(&self, kind: Kind) -> Result<String> {
        Ok(match kind {
            Kind::Loadout => serde_json::to_string_pretty(&self.loadouts)?,
            Kind::Graces => serde_json::to_string_pretty(&self.graces)?,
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
                }
                Ok(format!("Created {name}"))
            }
            Edit::Delete(kind, name) => {
                let before = self.names(kind).len();
                match kind {
                    Kind::Loadout => self.loadouts.retain(|p| p.name != name),
                    Kind::Graces => self.graces.retain(|p| p.name != name),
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
            Edit::Import(kind, json) => self.import(Shelf { game, kind }, &json),
        }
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

    /// Merge presets from a file. Entries this catalog doesn't know are
    /// skipped and counted, never fatal; a clashing name gets a number.
    fn import(&mut self, shelf: Shelf, text: &str) -> Result<String> {
        let Shelf { game, kind } = shelf;
        let mut skipped = Vec::new();
        let mut added = Vec::new();
        match kind {
            Kind::Loadout => {
                let presets = match silky::loadouts(text) {
                    Some(presets) => presets,
                    None => parse_list::<Loadout>(text)?,
                };
                for mut preset in presets {
                    preset.name = preset.name.trim().into();
                    check_name(&preset.name)?;
                    preset.items.retain(|item| match item.check(game) {
                        Ok(()) => true,
                        Err(error) => {
                            skipped.push(format!("{error:#}"));
                            false
                        }
                    });
                    let taken = self.names(kind);
                    preset.name = unique(
                        &preset.name,
                        &taken.iter().map(String::as_str).collect::<Vec<_>>(),
                    );
                    added.push(preset.name.clone());
                    self.loadouts.push(preset);
                }
            }
            Kind::Graces => {
                for mut preset in parse_list::<Route>(text)? {
                    preset.name = preset.name.trim().into();
                    check_name(&preset.name)?;
                    let mut sites: Vec<Site> = Vec::new();
                    for site in &preset.graces {
                        match site.known(game) {
                            Ok(site) if !sites.iter().any(|s| s.flag_id == site.flag_id) => {
                                sites.push(site);
                            }
                            Ok(_) => {}
                            Err(error) => skipped.push(format!("{error:#}")),
                        }
                    }
                    preset.graces = sites;
                    let taken = self.names(kind);
                    preset.name = unique(
                        &preset.name,
                        &taken.iter().map(String::as_str).collect::<Vec<_>>(),
                    );
                    added.push(preset.name.clone());
                    self.graces.push(preset);
                }
            }
        }
        ensure!(!added.is_empty(), "Nothing to import");
        let mut message = format!("Imported {}", plural(added.len(), shelf.noun()));
        if let Some(first) = skipped.first() {
            message.push_str(&format!(
                "; skipped {} ({first})",
                plural(skipped.len(), "unknown entry")
            ));
        }
        Ok(message)
    }

    /// Spawn a loadout or unlock a preset's graces in the attached game.
    pub fn run(&self, shelf: Shelf, name: &str) -> Result<String> {
        let Shelf { game, kind } = shelf;
        if game == Game::EldenRing {
            er::utils::player_loaded_check()?;
        }
        match kind {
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
    /// Spawn a loadout or unlock a grace preset.
    Run(Kind, String),
}

/// Load, apply `edit`, save; the file stays the one source of truth.
pub fn update(game: Game, edit: Edit) -> Result<(Presets, String)> {
    let mut presets = Presets::load(game)?;
    let message = presets.apply(game, edit)?;
    config::save(file(game)?, &presets)?;
    Ok((presets, message))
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
        };
        self.0.get(&game).unwrap_or(&NONE)
    }

    pub(crate) fn set(&mut self, game: Game, presets: Presets) {
        self.0.insert(game, presets);
    }
}
