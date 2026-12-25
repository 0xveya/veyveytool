//! Named Elden Ring item loadouts and grace routes.
//!
//! Entries are stored by catalog name and grace flag, never by list index, and
//! use TarnishedTool's JSON field names so its exported files import as they
//! are. Every edit reads the file, changes it and writes it back, so two
//! windows or the CLI never overwrite each other with stale copies.
use super::Action;
use crate::config;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use veyveytool_games::eldenring::{
    self as er,
    item::ItemSpawnRequest,
    resources::{
        graces::{GRACES, Grace},
        items::{ITEMS, Item as CatalogItem},
    },
};

pub(crate) const FILE: &str = "elden-ring-presets.toml";
const MAX_IMPORT: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Items spawned together (TarnishedTool's custom loadouts).
    Loadout,
    /// Graces unlocked together (TarnishedTool's grace presets).
    Graces,
}

impl Kind {
    pub fn noun(self) -> &'static str {
        match self {
            Self::Loadout => "loadout",
            Self::Graces => "grace preset",
        }
    }
}

/// One loadout item, as TarnishedTool writes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Item {
    pub item_name: String,
    /// 0 means a full stack.
    #[serde(default)]
    pub quantity: i64,
    #[serde(default)]
    pub upgrade: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ash_of_war_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub affinity_name: Option<String>,
}

fn named(value: &Option<String>, default: &str) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty() && *name != default)
        .map(str::to_owned)
}

fn catalog(name: &str) -> Result<CatalogItem> {
    ITEMS
        .iter()
        .find(|item| item.name == name)
        .copied()
        .with_context(|| format!("Unknown item: {name}"))
}

impl Item {
    /// The spawn this entry describes, rejecting values the game would
    /// silently change.
    pub fn request(&self) -> Result<ItemSpawnRequest> {
        let item = catalog(&self.item_name)?;
        let mut request = ItemSpawnRequest::new(item);
        let stack = i64::from(item.stack_size.max(1));
        request.quantity = if self.quantity == 0 {
            stack
        } else {
            self.quantity
        };
        ensure!(
            (1..=stack).contains(&request.quantity),
            "{}: quantity must be 1–{stack}",
            item.name
        );
        ensure!(
            self.upgrade >= 0,
            "{}: upgrade can't be negative",
            item.name
        );
        request.upgrade = self.upgrade;
        if let Some(name) = named(&self.ash_of_war_name, "None") {
            request.aow = item
                .valid_aows()
                .into_iter()
                .find(|aow| aow.name == name)
                .with_context(|| format!("{} can't take {name}", item.name))?;
        }
        if let Some(name) = named(&self.affinity_name, "Standard") {
            let key = name.replace(' ', "");
            request.affinity = request
                .aow
                .valid_affinities()
                .into_iter()
                .find(|affinity| affinity.name.replace(' ', "") == key)
                .with_context(|| format!("{} can't be {name}", item.name))?;
        }
        let wanted = request.upgrade;
        request.clamp_values();
        ensure!(
            request.upgrade == wanted,
            "{}: upgrade must be at most +{}",
            item.name,
            request.upgrade
        );
        Ok(request)
    }

    /// The entry for the item and options selected in the Items browser.
    pub fn from_action(action: &Action) -> Result<Self> {
        let item = *ITEMS.get(action.index).context("Select an item")?;
        let mut request = ItemSpawnRequest::new(item);
        if request.can_quantity() && !action.quantity.trim().is_empty() {
            request.quantity = action.quantity.trim().parse().context("Invalid quantity")?;
        }
        if request.can_upgrade() && !action.upgrade.trim().is_empty() {
            request.upgrade = action.upgrade.trim().parse().context("Invalid upgrade")?;
        }
        if request.can_aow()
            && let Some(index) = action.modifier
        {
            request.aow = *item
                .valid_aows()
                .get(index)
                .context("Select an Ash of War")?;
        }
        if let Some(index) = action.affinity {
            request.affinity = *request
                .aow
                .valid_affinities()
                .get(index)
                .context("Select an affinity")?;
        }
        let entry = Self {
            item_name: item.name.into(),
            quantity: request.quantity,
            upgrade: request.upgrade,
            ash_of_war_name: request.can_aow().then(|| request.aow.name.into()),
            affinity_name: request
                .can_aow()
                .then(|| request.affinity.name.replace(' ', "")),
        };
        entry.request()?;
        Ok(entry)
    }

    pub fn label(&self) -> String {
        let mut label = self.item_name.clone();
        if self.upgrade > 0 {
            label.push_str(&format!(" +{}", self.upgrade));
        }
        match self.quantity {
            0 => label.push_str(" ×max"),
            1 => {}
            n => label.push_str(&format!(" ×{n}")),
        }
        let ash = named(&self.ash_of_war_name, "None");
        let affinity = named(&self.affinity_name, "Standard");
        for detail in [affinity, ash].into_iter().flatten() {
            label.push_str(" · ");
            label.push_str(&detail);
        }
        label
    }
}

/// One grace in a preset, as TarnishedTool writes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Site {
    pub flag_id: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub main_area: String,
    #[serde(default)]
    pub is_dlc: bool,
}

impl From<&Grace> for Site {
    fn from(grace: &Grace) -> Self {
        Self {
            flag_id: grace.flag_id,
            name: grace.name.into(),
            main_area: grace.main_area.into(),
            is_dlc: grace.dlc,
        }
    }
}

impl Site {
    pub fn grace(&self) -> Result<&'static Grace> {
        GRACES
            .iter()
            .find(|grace| grace.flag_id == self.flag_id)
            .with_context(|| format!("Unknown grace flag {}", self.flag_id))
    }

    pub fn label(&self) -> String {
        format!("{} · {}", self.name, self.main_area)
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
    /// Add the grace at this catalog index to a preset.
    AddGrace(String, usize),
    /// Merge a TarnishedTool JSON export.
    Import(Kind, String),
}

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

/// A TarnishedTool export is a JSON array; a single preset object works too.
fn parse_list<T: serde::de::DeserializeOwned>(json: &str) -> Result<Vec<T>> {
    ensure!(json.len() <= MAX_IMPORT, "The file is over 4 MiB");
    let json = json.trim().trim_start_matches('\u{feff}');
    ensure!(!json.is_empty(), "Nothing to import");
    if json.starts_with('{') {
        return Ok(vec![
            serde_json::from_str(json).context("Not a TarnishedTool preset")?,
        ]);
    }
    serde_json::from_str(json).context("Not a TarnishedTool preset list")
}

fn plural(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

impl Presets {
    pub fn load() -> Result<Self> {
        config::load(FILE)
    }

    pub fn modified() -> Option<std::time::SystemTime> {
        config::modified(FILE)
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

    /// Every preset of `kind` as TarnishedTool JSON.
    pub fn export(&self, kind: Kind) -> Result<String> {
        Ok(match kind {
            Kind::Loadout => serde_json::to_string_pretty(&self.loadouts)?,
            Kind::Graces => serde_json::to_string_pretty(&self.graces)?,
        })
    }

    /// Apply `edit` in memory and say what changed.
    pub fn apply(&mut self, edit: Edit) -> Result<String> {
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
                    kind.noun()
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
                let item = Item::from_action(&action)?;
                let label = item.label();
                self.loadout(&name)?.items.push(item);
                Ok(format!("Added {label} to {name}"))
            }
            Edit::AddGrace(name, index) => {
                let grace = GRACES.get(index).context("Choose a grace")?;
                let preset = self.route(&name)?;
                ensure!(
                    !preset.graces.iter().any(|g| g.flag_id == grace.flag_id),
                    "{name} already has {}",
                    grace.name
                );
                preset.graces.push(Site::from(grace));
                Ok(format!("Added {} to {name}", grace.name))
            }
            Edit::Import(kind, json) => self.import(kind, &json),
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
            .with_context(|| format!("No grace preset named {name}"))
    }

    /// Merge presets from TarnishedTool JSON. Entries this catalog doesn't
    /// know are skipped and counted, never fatal; a clashing name gets a
    /// number.
    fn import(&mut self, kind: Kind, json: &str) -> Result<String> {
        let mut skipped = Vec::new();
        let mut added = Vec::new();
        match kind {
            Kind::Loadout => {
                for mut preset in parse_list::<Loadout>(json)? {
                    preset.name = preset.name.trim().into();
                    check_name(&preset.name)?;
                    preset.items.retain(|item| match item.request() {
                        Ok(_) => true,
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
                for mut preset in parse_list::<Route>(json)? {
                    preset.name = preset.name.trim().into();
                    check_name(&preset.name)?;
                    let mut sites: Vec<Site> = Vec::new();
                    for site in &preset.graces {
                        match site.grace() {
                            Ok(grace) if !sites.iter().any(|s| s.flag_id == grace.flag_id) => {
                                sites.push(Site::from(grace))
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
        let mut message = format!("Imported {}", plural(added.len(), kind.noun()));
        if let Some(first) = skipped.first() {
            message.push_str(&format!(
                "; skipped {} ({first})",
                plural(skipped.len(), "unknown entry")
            ));
        }
        Ok(message)
    }

    /// Spawn a loadout or unlock a grace preset in the attached game.
    pub fn run(&self, kind: Kind, name: &str) -> Result<String> {
        er::utils::player_loaded_check()?;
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
                    item.request()
                        .and_then(|mut request| request.spawn())
                        .with_context(|| {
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
                    .with_context(|| format!("No grace preset named {name}"))?;
                ensure!(!preset.graces.is_empty(), "{name} has no graces yet");
                let dlc = er::is_dlc_available();
                let mut unlocked = 0;
                for site in &preset.graces {
                    let grace = site.grace()?;
                    if grace.dlc && !dlc {
                        continue;
                    }
                    grace
                        .unlock()
                        .with_context(|| format!("{name}: stopped at {}", grace.name))?;
                    unlocked += 1;
                }
                if unlocked == 0 {
                    bail!("{name} only has DLC graces, and the DLC isn't available");
                }
                let total = preset.graces.len();
                Ok(if unlocked == total {
                    format!("Unlocked {name} ({})", plural(total, "grace"))
                } else {
                    format!(
                        "Unlocked {unlocked} of {total} graces in {name}; the rest need the DLC"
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
pub fn update(edit: Edit) -> Result<(Presets, String)> {
    let mut presets = Presets::load()?;
    let message = presets.apply(edit)?;
    config::save(FILE, &presets)?;
    Ok((presets, message))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{Library, Operation};
    use veyveytool_games::Game;

    const LOADOUT: &str = r#"[{"Name":"RL1 start","Items":[
        {"ItemName":"Uchigatana","Quantity":1,"Upgrade":5,"AshOfWarName":"Unsheathe","AffinityName":"Keen"},
        {"ItemName":"Not a real item","Quantity":1,"Upgrade":0,"AshOfWarName":null,"AffinityName":null},
        {"ItemName":"Golden Rune [1]","Quantity":0,"Upgrade":0,"AshOfWarName":null,"AffinityName":null}
    ]}]"#;

    fn action(name: &str) -> Action {
        Action {
            game: Game::EldenRing,
            library: Library::Items,
            index: ITEMS.iter().position(|i| i.name == name).unwrap(),
            operation: Operation::Spawn,
            quantity: String::new(),
            upgrade: "3".into(),
            modifier: None,
            affinity: None,
        }
    }

    #[test]
    fn tarnished_tool_loadouts_import_and_skip_unknown_items() {
        let mut presets = Presets::default();
        let message = presets
            .apply(Edit::Import(Kind::Loadout, LOADOUT.into()))
            .unwrap();
        assert!(
            message.starts_with("Imported 1 loadout; skipped 1 unknown entry"),
            "{message}"
        );
        let labels = presets.labels(Kind::Loadout, "RL1 start").unwrap();
        assert_eq!(labels[0], "Uchigatana +5 · Keen · Unsheathe");
        assert_eq!(labels[1], "Golden Rune [1] ×max");
        let request = presets.loadouts[0].items[0].request().unwrap();
        assert_eq!((request.upgrade, request.aow.name), (5, "Unsheathe"));
        // A second import keeps both copies apart.
        presets
            .apply(Edit::Import(Kind::Loadout, LOADOUT.into()))
            .unwrap();
        assert_eq!(presets.names(Kind::Loadout), ["RL1 start", "RL1 start (2)"]);
    }

    #[test]
    fn export_round_trips_with_tarnished_tool_names() {
        let mut presets = Presets::default();
        presets
            .apply(Edit::Import(Kind::Loadout, LOADOUT.into()))
            .unwrap();
        let json = presets.export(Kind::Loadout).unwrap();
        assert!(json.contains("\"ItemName\": \"Uchigatana\""), "{json}");
        let mut again = Presets::default();
        again.apply(Edit::Import(Kind::Loadout, json)).unwrap();
        assert_eq!(again.loadouts, presets.loadouts);
        // And the TOML file keeps it too.
        let toml = toml::to_string_pretty(&presets).unwrap();
        assert_eq!(toml::from_str::<Presets>(&toml).unwrap(), presets);
    }

    #[test]
    fn grace_presets_match_flags_not_names() {
        let grace = &GRACES[3];
        let json = format!(
            r#"{{"Name":" Route ","Graces":[{{"IsDlc":false,"Name":"old name","FlagId":{},"MainArea":"?"}},{{"FlagId":1}}]}}"#,
            grace.flag_id
        );
        let mut presets = Presets::default();
        let message = presets.apply(Edit::Import(Kind::Graces, json)).unwrap();
        assert!(message.contains("skipped 1 unknown entry"), "{message}");
        assert_eq!(presets.graces[0].name, "Route");
        assert_eq!(presets.graces[0].graces, [Site::from(grace)]);
        let duplicate = presets.apply(Edit::AddGrace("Route".into(), 3));
        assert!(duplicate.is_err());
        presets.apply(Edit::AddGrace("Route".into(), 4)).unwrap();
        presets
            .apply(Edit::Remove(Kind::Graces, "Route".into(), 0))
            .unwrap();
        assert_eq!(presets.graces[0].graces, [Site::from(&GRACES[4])]);
    }

    #[test]
    fn edits_validate_names_and_items() {
        let mut presets = Presets::default();
        assert!(
            presets
                .apply(Edit::Create(Kind::Loadout, "  ".into()))
                .is_err()
        );
        presets
            .apply(Edit::Create(Kind::Loadout, "Kit".into()))
            .unwrap();
        assert!(
            presets
                .apply(Edit::Create(Kind::Loadout, "Kit".into()))
                .is_err()
        );
        let message = presets
            .apply(Edit::AddItem("Kit".into(), Box::new(action("Uchigatana"))))
            .unwrap();
        assert_eq!(message, "Added Uchigatana +3 to Kit");
        let mut too_high = action("Uchigatana");
        too_high.upgrade = "40".into();
        assert!(
            presets
                .apply(Edit::AddItem("Kit".into(), Box::new(too_high)))
                .is_err()
        );
        // A loadout file is not a grace preset file.
        assert!(
            presets
                .apply(Edit::Import(Kind::Graces, LOADOUT.into()))
                .is_err()
        );
        presets
            .apply(Edit::Delete(Kind::Loadout, "Kit".into()))
            .unwrap();
        assert!(presets.names(Kind::Loadout).is_empty());
    }
}
