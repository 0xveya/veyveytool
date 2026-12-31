use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The veyveytool configuration directory, for settings and icon images.
/// `VEYVEYTOOL_CONFIG_DIR` overrides the platform default (useful for
/// sandboxed testing on Windows, where `SHGetKnownFolderPath` ignores
/// `APPDATA`).
pub fn dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("VEYVEYTOOL_CONFIG_DIR").filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    Ok(dirs::config_dir()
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

pub fn load<T: Default + DeserializeOwned>(file: &str) -> Result<T> {
    read(&path(file)?)
}

fn read<T: Default + DeserializeOwned>(path: &Path) -> Result<T> {
    match fs::read_to_string(path) {
        Ok(content) => toml::from_str(&content).with_context(|| format!("Read {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error).with_context(|| format!("Read {}", path.display())),
    }
}

/// Like [`load`], but a file that no longer parses is moved aside (so later
/// saves cannot overwrite the user's data) and defaults are returned with a
/// message saying where the old file went.
pub fn load_or_backup<T: Default + DeserializeOwned>(file: &str) -> (T, Option<String>) {
    match path(file) {
        Ok(path) => read_or_backup(&path),
        Err(error) => (T::default(), Some(format!("{error:#}"))),
    }
}

fn read_or_backup<T: Default + DeserializeOwned>(path: &Path) -> (T, Option<String>) {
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
    fn check<T: Default + DeserializeOwned>(path: PathBuf) -> Option<String> {
        read_or_backup::<T>(&path).1
    }
    [
        check::<crate::appearance::Settings>(dir.join(crate::appearance::FILE)),
        check::<crate::arrangement::Arrangements>(dir.join(crate::arrangement::FILE)),
        check::<crate::ds1_practice::Settings>(dir.join(crate::ds1_practice::FILE)),
        check::<crate::ds1_practice::WindowGeometry>(dir.join(crate::ds1_practice::WINDOW_FILE)),
        check::<crate::game_hud::Huds>(dir.join(crate::game_hud::FILE)),
        check::<crate::home::Home>(dir.join(crate::home::FILE)),
        check::<crate::keybind::Config>(dir.join(crate::keybind::FILE)),
        check::<crate::note_settings::NoteSettings>(dir.join(crate::note_settings::FILE)),
        check::<crate::saves::Preferences>(dir.join(crate::saves::Preferences::FILE)),
        check::<crate::sidebar::Sidebar>(dir.join(crate::sidebar::FILE)),
        check::<crate::startup_spawn::Settings>(dir.join(crate::startup_spawn::FILE)),
    ]
    .into_iter()
    .chain(
        crate::library::presets::FILES
            .map(|(_, file)| check::<crate::library::presets::Presets>(dir.join(file))),
    )
    .flatten()
    .collect()
}

pub fn save<T: Serialize>(file: &str, value: &T) -> Result<()> {
    let path = path(file)?;
    veyveytool_hotkeys::atomic_write(&path, &toml::to_string_pretty(value)?)
}

#[cfg(test)]
mod tests {
    use super::set_aside_damaged_in;
    use std::fs;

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
