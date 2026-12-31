//! Every file of settings, with what's in it.
use crate::config;
use anyhow::Result;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Serialize, de::DeserializeOwned};
use std::path::Path;
pub use toml::Table;
use toml::Value;

/// What settings are about, in the order somebody would look for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Look,
    Home,
    Keys,
    Workspaces,
    Notes,
    Saves,
    Hits,
    Panel,
    Bosses,
    Games,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Self::Look => "Look",
            Self::Home => "Sidebar and Home",
            Self::Keys => "Keys",
            Self::Workspaces => "Workspaces",
            Self::Notes => "Notes",
            Self::Saves => "Saves",
            Self::Hits => "Hits",
            Self::Panel => "Panel in the game",
            Self::Bosses => "Bosses, models and the map",
            Self::Games => "Games",
        }
    }
}

/// A file of settings.
#[derive(Clone, Copy)]
pub struct Part {
    pub file: &'static str,
    pub group: Group,
    schema: fn() -> Schema,
    fits: fn(Table) -> Result<(), String>,
    now: fn(&str) -> Result<Table>,
    stored: fn(&str) -> Result<Table>,
    defaults: fn() -> Result<Table>,
    full: fn(Table) -> Result<Table>,
    to_export: Option<fn() -> Result<Table>>,
    set_aside: fn(&Path) -> Option<String>,
    /// There's no file, whatever is in the folder.
    is_new: bool,
}

impl Part {
    pub const fn of<T>(file: &'static str, group: Group) -> Self
    where
        T: Default + DeserializeOwned + JsonSchema + Serialize,
    {
        Self {
            file,
            group,
            schema: || schemars::schema_for!(T),
            fits: |table| match T::deserialize(Value::Table(table)) {
                Ok(_) => Ok(()),
                Err(error) => Err(error.message().to_owned()),
            },
            now: |file| Ok(Table::try_from(config::load::<T>(file)?)?),
            stored: |file| Ok(Table::try_from(config::load_plain::<T>(file)?)?),
            defaults: || Ok(Table::try_from(T::default())?),
            full: |table| Ok(Table::try_from(T::deserialize(Value::Table(table))?)?),
            to_export: None,
            set_aside: |path| config::read_or_backup::<T>(path).1,
            is_new: false,
        }
    }

    /// Something without a file, which can only be set in Lua. The app keeps
    /// it elsewhere, if at all.
    pub const fn without_file<T>(name: &'static str, group: Group) -> Self
    where
        T: Default + DeserializeOwned + JsonSchema + Serialize,
    {
        Self {
            file: name,
            now: |name| Ok(config::layer().over(name, Table::try_from(T::default())?)),
            stored: |_| Ok(Table::try_from(T::default())?),
            set_aside: |_| None,
            ..Self::of::<T>(name, group)
        }
    }

    /// Whether the app keeps it in a file.
    pub fn has_file(&self) -> bool {
        self.file.ends_with(".toml")
    }

    /// One where `fits` says what's wrong with settings that can be read.
    pub(crate) const fn checked(self, fits: fn(Table) -> Result<(), String>) -> Self {
        Self { fits, ..self }
    }

    /// One where the file isn't what's best to read.
    pub const fn exported(self, to_export: fn() -> Result<Table>) -> Self {
        Self {
            to_export: Some(to_export),
            ..self
        }
    }

    /// What it's called, which is its file without the ending.
    pub fn name(&self) -> &'static str {
        self.file.trim_end_matches(".toml")
    }

    /// What can be in it.
    pub fn schema(&self) -> Schema {
        (self.schema)()
    }

    /// Whether it can be read like this.
    pub fn fits(&self, table: Table) -> Result<(), String> {
        (self.fits)(table)
    }

    /// The settings there are now, with the defaults for what the file lacks.
    pub fn now(&self) -> Result<Table> {
        match self.is_new {
            true => self.defaults(),
            false => (self.now)(self.file),
        }
    }

    /// The same as somebody would write it, with names instead of numbers.
    pub fn to_export(&self) -> Result<Table> {
        match self.to_export {
            Some(to_export) if !self.is_new => to_export(),
            _ => self.now(),
        }
    }

    /// `table` with the defaults for what it lacks.
    pub fn full(&self, table: Table) -> Result<Table> {
        (self.full)(table)
    }

    /// The same without what's on top of the file.
    pub fn stored(&self) -> Result<Table> {
        match self.is_new {
            true => self.defaults(),
            false => (self.stored)(self.file),
        }
    }

    /// The settings there are without a file.
    pub fn defaults(&self) -> Result<Table> {
        let table = (self.defaults)()?;
        Ok(match self.file {
            crate::desktop_hotkeys::FILE => crate::desktop_hotkeys::complete(table),
            _ => table,
        })
    }

    /// The same as if the app was never used here, for tests.
    pub fn as_new(self) -> Self {
        Self {
            is_new: true,
            ..self
        }
    }

    /// Moves the file aside if it can't be read, and says so.
    pub(crate) fn set_aside(&self, folder: &Path) -> Option<String> {
        (self.set_aside)(&folder.join(self.file))
    }
}

/// What a table by name looks like if only `names` mean something in it.
pub(crate) fn by_name<T: JsonSchema>(
    names: impl IntoIterator<Item = &'static str>,
    generator: &mut SchemaGenerator,
) -> Schema {
    let value = generator.subschema_for::<T>();
    let properties: serde_json::Map<_, _> = (names.into_iter())
        .map(|name| (name.to_owned(), value.clone().to_value()))
        .collect();
    json_schema!({ "type": "object", "properties": properties, "additionalProperties": false })
}

/// A table by the ids of the games.
pub(crate) fn by_game<T: JsonSchema>(generator: &mut SchemaGenerator) -> Schema {
    by_name::<T>(crate::custom::GAMES.map(crate::route::game_id), generator)
}

/// The id of a game.
pub(crate) fn game(_: &mut SchemaGenerator) -> Schema {
    let games = crate::custom::GAMES.map(crate::route::game_id);
    json_schema!({ "type": "string", "enum": games })
}

/// The previous scan is local to this game installation and output folder.
#[derive(Default, PartialEq, serde::Serialize, serde::Deserialize, JsonSchema)]
#[serde(default)]
pub struct Unpack {
    pub game: std::path::PathBuf,
    pub output: std::path::PathBuf,
    pub archives: Vec<u64>,
    pub different: std::collections::BTreeSet<std::path::PathBuf>,
    /// When all files were last compared, in milliseconds since 1970, 0 if never.
    pub compared: u64,
    /// Texture output format (`"dds"` or `"png"`).
    pub textures: String,
    /// Script output format (`"raw"` or `"lua"`).
    pub scripts: String,
    /// FMG text output format (`"raw"` or `"json"`).
    pub text: String,
    /// PARAM output format (`"raw"`, `"csv"`, or `"toml"`).
    pub params: String,
    /// The pane beside the files is hidden.
    pub hide_details: bool,
}

pub const UNPACK: Part = Part::of::<Unpack>("unpack.toml", Group::Games);

pub const ALL: &[Part] = &[
    UNPACK,
    Part::of::<crate::appearance::Settings>(crate::appearance::FILE, Group::Look)
        .exported(crate::appearance::to_export),
    Part::of::<crate::looks::Looks>(crate::looks::FILE, Group::Look),
    Part::of::<crate::sidebar::Sidebar>(crate::sidebar::FILE, Group::Home)
        .exported(crate::sidebar::to_export),
    Part::of::<crate::home::Home>(crate::home::FILE, Group::Home).exported(crate::home::to_export),
    Part::of::<crate::arrangement::Arrangements>(crate::arrangement::FILE, Group::Home),
    Part::of::<crate::keybind::Config>(crate::keybind::FILE, Group::Keys)
        .checked(crate::keybind::check),
    Part::of::<crate::desktop_hotkeys::Hotkeys>(crate::desktop_hotkeys::FILE, Group::Keys)
        .checked(crate::desktop_hotkeys::check),
    Part::of::<crate::note_settings::NoteSettings>(crate::note_settings::FILE, Group::Notes),
    Part::of::<crate::saves::Preferences>(crate::saves::Preferences::FILE, Group::Saves),
    Part::of::<crate::hits::Preferences>(crate::hits::Preferences::FILE, Group::Hits),
    Part::of::<veyveytool_hits::Look>(crate::hits::LOOK, Group::Hits),
    Part::of::<crate::hits::Overlay>(crate::hits::Overlay::FILE, Group::Hits),
    Part::of::<crate::game_hud::Huds>(crate::game_hud::FILE, Group::Panel),
    #[cfg(feature = "overlay")]
    Part::of::<crate::game_panel::Motion>(crate::game_panel::FILE, Group::Panel),
    Part::of::<crate::startup_spawn::Settings>(crate::startup_spawn::FILE, Group::Games),
    #[cfg(feature = "launch")]
    Part::of::<crate::launch::LaunchConfig>(crate::config::LAUNCH_FILE, Group::Games)
        .exported(crate::launch::to_export),
    Part::of::<crate::ds1_practice::Settings>(crate::ds1_practice::FILE, Group::Games),
    Part::of::<crate::ds1_practice::WindowGeometry>(crate::ds1_practice::WINDOW_FILE, Group::Games),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_has_its_defaults_and_names_for_them() {
        for part in ALL {
            assert!(part.fits(Table::new()).is_ok(), "{}", part.file);
            let schema = part.schema();
            let known = schema.get("properties").and_then(|all| all.as_object());
            assert!(
                known.is_some_and(|known| !known.is_empty()),
                "{}",
                part.file
            );
        }
        let mut names: Vec<_> = ALL.iter().map(Part::name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ALL.len());
    }

    #[test]
    fn what_does_not_fit_is_told() {
        let part = ALL.iter().find(|part| part.name() == "sidebar").unwrap();
        let wrong = toml::from_str("hidden = ['nowhere']").unwrap();
        assert!(part.fits(wrong).unwrap_err().contains("nowhere"));
    }
}
