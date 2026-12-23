use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};
use std::{fs, io::Write, path::PathBuf};
use tempfile::NamedTempFile;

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
    let path = path(file)?;
    match fs::read_to_string(&path) {
        Ok(content) => toml::from_str(&content).with_context(|| format!("Read {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error).with_context(|| format!("Read {}", path.display())),
    }
}

/// Like [`load`], but a file that no longer parses is moved aside (so later
/// saves cannot overwrite the user's data) and defaults are returned with a
/// message saying where the old file went.
pub fn load_or_backup<T: Default + DeserializeOwned>(file: &str) -> (T, Option<String>) {
    match load(file) {
        Ok(value) => (value, None),
        Err(error) => {
            let note = match path(file) {
                Ok(original) if original.exists() => {
                    let stamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs());
                    let backup = original.with_extension(format!("toml.broken-{stamp}"));
                    match fs::rename(&original, &backup) {
                        Ok(()) => format!("{error:#}. Kept the old file as {}", backup.display()),
                        Err(rename) => format!("{error:#}; could not back it up: {rename}"),
                    }
                }
                _ => format!("{error:#}"),
            };
            (T::default(), Some(note))
        }
    }
}

pub fn save<T: Serialize>(file: &str, value: &T) -> Result<()> {
    let path = path(file)?;
    let dir = path.parent().context("Missing configuration directory")?;
    fs::create_dir_all(dir)?;
    let mut temporary = NamedTempFile::new_in(dir)?;
    temporary.write_all(toml::to_string_pretty(value)?.as_bytes())?;
    temporary.as_file().sync_all()?;
    temporary
        .persist(&path)
        .with_context(|| format!("Write {}", path.display()))?;
    Ok(())
}
