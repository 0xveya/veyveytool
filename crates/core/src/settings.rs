//! Every file of settings, with what's in it.
use crate::config;
use anyhow::Result;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Serialize, de::DeserializeOwned};
use std::path::Path;
use toml::{Table, Value};

/// A file of settings.
#[derive(Clone, Copy)]
pub struct Part {
    pub file: &'static str,
    schema: fn() -> Schema,
    fits: fn(Table) -> Result<(), String>,
    now: fn(&str) -> Result<Table>,
    stored: fn(&str) -> Result<Table>,
    defaults: fn() -> Result<Table>,
    set_aside: fn(&Path) -> Option<String>,
    /// There's no file, whatever is in the folder.
    is_new: bool,
}

impl Part {
    pub const fn of<T>(file: &'static str) -> Self
    where
        T: Default + DeserializeOwned + JsonSchema + Serialize,
    {
        Self {
            file,
            schema: || schemars::schema_for!(T),
            fits: |table| match T::deserialize(Value::Table(table)) {
                Ok(_) => Ok(()),
                Err(error) => Err(error.message().to_owned()),
            },
            now: |file| Ok(Table::try_from(config::load::<T>(file)?)?),
            stored: |file| Ok(Table::try_from(config::load_plain::<T>(file)?)?),
            defaults: || Ok(Table::try_from(T::default())?),
            set_aside: |path| config::read_or_backup::<T>(path).1,
            is_new: false,
        }
    }

    /// Something without a file, which can only be set in Lua. The app keeps
    /// it elsewhere, if at all.
    pub const fn without_file<T>(name: &'static str) -> Self
    where
        T: Default + DeserializeOwned + JsonSchema + Serialize,
    {
        Self {
            file: name,
            now: |name| Ok(config::layer().over(name, Table::try_from(T::default())?)),
            stored: |_| Ok(Table::try_from(T::default())?),
            set_aside: |_| None,
            ..Self::of::<T>(name)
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

pub const ALL: &[Part] = &[
    Part::of::<crate::appearance::Settings>(crate::appearance::FILE),
    Part::of::<crate::sidebar::Sidebar>(crate::sidebar::FILE),
    Part::of::<crate::home::Home>(crate::home::FILE),
    Part::of::<crate::arrangement::Arrangements>(crate::arrangement::FILE),
    Part::of::<crate::keybind::Config>(crate::keybind::FILE).checked(crate::keybind::check),
    Part::of::<crate::desktop_hotkeys::Hotkeys>(crate::desktop_hotkeys::FILE)
        .checked(crate::desktop_hotkeys::check),
    Part::of::<crate::note_settings::NoteSettings>(crate::note_settings::FILE),
    Part::of::<crate::saves::Preferences>(crate::saves::Preferences::FILE),
    Part::of::<crate::hits::Preferences>(crate::hits::Preferences::FILE),
    Part::of::<veyveytool_hits::Look>(crate::hits::LOOK),
    Part::of::<crate::hits::Overlay>(crate::hits::Overlay::FILE),
    Part::of::<crate::game_hud::Huds>(crate::game_hud::FILE),
    Part::of::<crate::startup_spawn::Settings>(crate::startup_spawn::FILE),
    Part::of::<crate::ds1_practice::Settings>(crate::ds1_practice::FILE),
    Part::of::<crate::ds1_practice::WindowGeometry>(crate::ds1_practice::WINDOW_FILE),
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
