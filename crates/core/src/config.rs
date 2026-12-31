mod layer;

pub use layer::{Layer, layer, merge, read_layer_with, set_layer};

use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};
use toml::{Table, Value};

#[cfg(feature = "launch")]
pub const LAUNCH_FILE: &str = veyveytool_launch::config::FILE;
#[cfg(feature = "launch")]
pub const MODS_FILE: &str = veyveytool_mods::FILE;

/// The veyveytool configuration directory, for settings and icon images.
/// `VEYVEYTOOL_CONFIG_DIR` overrides the platform default (useful for
/// sandboxed testing on Windows, where `SHGetKnownFolderPath` ignores
/// `APPDATA`).
pub fn dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("VEYVEYTOOL_CONFIG_DIR").filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    Ok(veyveytool_folders::config_dir()
        .context("Could not find the user configuration directory")?
        .join("veyveytool"))
}

fn path(file: &str) -> Result<PathBuf> {
    Ok(dir()?.join(file))
}

/// When `file` last changed, or `None` if it does not exist.
pub fn modified(file: &str) -> Option<std::time::SystemTime> {
    fs::metadata(path(file).ok()?).ok()?.modified().ok()
}

/// The part of the [`Layer`] that's on top of `file`.
fn part(file: &str) -> &str {
    file.trim_end_matches(".toml")
}

/// What the file says, with the [`Layer`] on top.
pub fn load<T: Default + DeserializeOwned>(file: &str) -> Result<T> {
    let path = path(file)?;
    match layer().part(part(file)) {
        Some(set) => read_below(&path, set),
        None => read(&path),
    }
}

/// What the file says on its own.
pub fn load_plain<T: Default + DeserializeOwned>(file: &str) -> Result<T> {
    read(&path(file)?)
}

/// The file with `set` on top. It's read on its own if they don't go together.
fn read_below<T: Default + DeserializeOwned>(path: &Path, set: &Table) -> Result<T> {
    let table: Table = read(path)?;
    let mut both = table.clone();
    layer::merge(&mut both, set);
    T::deserialize(Value::Table(both))
        .or_else(|_| T::deserialize(Value::Table(table)))
        .with_context(|| format!("Read {}", path.display()))
}

/// `value` as it was read from `file` with the layer `before`, and changed
/// since, with the layer from now.
pub fn load_again<T>(file: &str, value: &T, before: &Layer) -> Result<T>
where
    T: Default + Serialize + DeserializeOwned,
{
    let mut table = Table::try_from(value)?;
    if let Some(set) = before.part(part(file)) {
        layer::restore(&mut table, set, &read(&path(file)?)?);
    }
    if let Some(set) = layer().part(part(file)) {
        let mut both = table.clone();
        layer::merge(&mut both, set);
        if let Ok(value) = T::deserialize(Value::Table(both)) {
            return Ok(value);
        }
    }
    Ok(T::deserialize(Value::Table(table))?)
}

fn read<T: Default + DeserializeOwned>(path: &Path) -> Result<T> {
    let read = || -> Result<T> {
        match fs::read_to_string(path) {
            Ok(content) => {
                let value = toml::from_str(&content)?;
                let with_more = complete(path, || toml::from_str(&content));
                Ok(with_more.transpose()?.unwrap_or(value))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let with_more = complete(path, || Ok(Table::new()));
                Ok(with_more.transpose()?.unwrap_or_default())
            }
            Err(error) => Err(error.into()),
        }
    };
    read().with_context(|| format!("Read {}", path.display()))
}

/// What the file has with what the app adds to it by itself, if it does. Here,
/// so that it's below the [`Layer`] and gets into the file.
fn complete<T: DeserializeOwned>(
    path: &Path,
    table: impl FnOnce() -> Result<Table, toml::de::Error>,
) -> Option<Result<T, toml::de::Error>> {
    path.ends_with(crate::desktop_hotkeys::FILE).then(|| {
        let table = crate::desktop_hotkeys::complete(table()?);
        T::deserialize(Value::Table(table))
    })
}

/// Like [`load`], but a file that no longer parses is moved aside (so later
/// saves cannot overwrite the user's data) and defaults are returned with a
/// message saying where the old file went.
pub fn load_or_backup<T: Default + DeserializeOwned>(file: &str) -> (T, Option<String>) {
    let (value, damage) = match path(file) {
        Ok(path) => read_or_backup(&path),
        Err(error) => (T::default(), Some(format!("{error:#}"))),
    };
    let value = match layer().part(part(file)) {
        // It's gone, or fine.
        Some(_) => load(file).unwrap_or(value),
        None => value,
    };
    (value, damage)
}

pub(crate) fn read_or_backup<T: Default + DeserializeOwned>(path: &Path) -> (T, Option<String>) {
    let error = match read(path) {
        Ok(value) => return (value, None),
        Err(error) => error,
    };
    // Showing the place in the file would take several lines.
    let error = match error.downcast_ref::<toml::de::Error>() {
        Some(damage) => format!("{} is damaged: {}", path.display(), damage.message()),
        None => format!("{error:#}"),
    };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let backup = path.with_extension(format!("toml.broken-{stamp}"));
    let note = match fs::rename(path, &backup) {
        Ok(()) => format!("{error}. Kept the old file as {}", backup.display()),
        Err(rename) => format!("{error}; could not back it up: {rename}"),
    };
    (T::default(), Some(note))
}

/// Moves settings files aside that can't be read, and says so. Whatever reads
/// or changes them afterwards starts from the defaults.
pub fn set_aside_damaged() -> Vec<String> {
    match dir() {
        Ok(dir) => set_aside_damaged_in(&dir),
        Err(error) => vec![format!("{error:#}")],
    }
}

fn set_aside_damaged_in(dir: &Path) -> Vec<String> {
    let settings = (crate::settings::ALL.iter()).filter_map(|part| part.set_aside(dir));
    let presets = crate::library::presets::FILES
        .into_iter()
        .filter_map(|(_, file)| {
            read_or_backup::<crate::library::presets::Presets>(&dir.join(file)).1
        });
    let found = settings.chain(presets);
    #[cfg(feature = "launch")]
    let found = found.chain(read_or_backup::<crate::mods::ModsConfig>(&dir.join(MODS_FILE)).1);
    found.collect()
}

/// Where the [`Layer`] sets something that was changed since.
static CHANGED: Mutex<Option<String>> = Mutex::new(None);

/// Where the [`Layer`] sets something that was saved with another value since
/// the last call. That value is gone at the next start.
pub fn take_changed() -> Option<String> {
    let mut changed = CHANGED.lock().unwrap_or_else(PoisonError::into_inner);
    changed.take()
}

/// Something is saved with another value than it has at this place.
pub(crate) fn is_changed(place: String) {
    *CHANGED.lock().unwrap_or_else(PoisonError::into_inner) = Some(place);
}

/// Writes `value` to the file. What the [`Layer`] sets stays there as it was.
pub fn save<T: Serialize + DeserializeOwned>(file: &str, value: &T) -> Result<()> {
    let path = path(file)?;
    let layer = layer();
    let text = match layer.part(part(file)) {
        Some(set) => {
            if let Some(place) = layer.against(part(file), value) {
                is_changed(place.to_owned());
            }
            text_below(&path, value, set)?
        }
        None => toml::to_string_pretty(value)?,
    };
    veyveytool_hotkeys::atomic_write(&path, &text)
}

fn text_below<T: Serialize>(path: &Path, value: &T, set: &Table) -> Result<String> {
    let mut table = Table::try_from(value)?;
    layer::restore(&mut table, set, &read(path)?);
    Ok(toml::to_string_pretty(&table)?)
}

#[cfg(test)]
mod tests {
    use super::{read, read_below, set_aside_damaged_in, text_below};
    use crate::{desktop_hotkeys::Hotkeys, sidebar::Sidebar};
    use std::fs;

    #[test]
    fn a_layer_is_read_with_the_file_and_not_written_to_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sidebar.toml");
        let set = toml::from_str("rail = true\nhidden = ['map']").unwrap();
        // Without a file there's nothing to keep.
        let sidebar: Sidebar = read_below(&path, &set).unwrap();
        assert!(sidebar.is_rail());
        let text = text_below(&path, &sidebar, &set).unwrap();
        assert!(!text.contains("rail") && !text.contains("hidden"));

        fs::write(&path, "rail = false\nsaves = true").unwrap();
        let sidebar: Sidebar = read_below(&path, &set).unwrap();
        assert!(sidebar.is_rail());
        fs::write(&path, text_below(&path, &sidebar, &set).unwrap()).unwrap();
        assert!(!read::<Sidebar>(&path).unwrap().is_rail());

        // It can't keep the file from being read.
        let wrong = toml::from_str("rail = 'maybe'").unwrap();
        assert!(!read_below::<Sidebar>(&path, &wrong).unwrap().is_rail());
    }

    #[test]
    fn the_key_of_the_panel_is_below_the_layer_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(crate::desktop_hotkeys::FILE);
        let read = || read::<Hotkeys>(&path).unwrap();
        let keys = |of: &Hotkeys| -> Vec<_> {
            let keys = of.entries.iter().map(|hotkey| hotkey.combo.clone());
            keys.collect()
        };
        let none = toml::from_str("entries = []").unwrap();
        for file in [None, Some("flash = false")] {
            if let Some(text) = file {
                fs::write(&path, text).unwrap();
            }
            assert_eq!(keys(&read()), ["RShift"]);
            let without: Hotkeys = read_below(&path, &none).unwrap();
            assert!(without.entries.is_empty());
            // It's back once nothing takes it away.
            fs::write(&path, text_below(&path, &without, &none).unwrap()).unwrap();
            assert_eq!(keys(&read()), ["RShift"]);
        }
        fs::write(&path, "has_panel_key = true").unwrap();
        assert!(read().entries.is_empty());
    }

    #[test]
    fn only_damaged_settings_are_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| fs::write(dir.path().join(file), text).unwrap();
        // Empty and older files, which lack what was added since, are fine.
        write("appearance.toml", "");
        write("sidebar.toml", "rail = true");
        write("darksouls1-practice.toml", "heal_over_time = maybe");
        write("darksouls1-window.toml", "width = 'wide'");
        let notes = set_aside_damaged_in(dir.path());
        assert_eq!(notes.len(), 2);
        assert!(
            notes
                .iter()
                .all(|note| note.contains("is damaged") && !note.contains('\n'))
        );
        let mut files: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .map(|name| name.split('-').take(2).collect::<Vec<_>>().join("-"))
            .collect();
        files.sort();
        assert_eq!(
            files,
            [
                "appearance.toml",
                "darksouls1-practice.toml.broken",
                "darksouls1-window.toml.broken",
                "sidebar.toml",
            ]
        );
        assert_eq!(set_aside_damaged_in(dir.path()), Vec::<String>::new());
    }
}
