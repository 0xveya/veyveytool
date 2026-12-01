use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};
use std::{fs, io::Write, path::PathBuf};
use tempfile::NamedTempFile;

fn path(file: &str) -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .context("Could not find the user configuration directory")?
        .join("veyveytool")
        .join(file))
}

/// The veyveytool configuration directory, for files such as icon images.
pub fn dir() -> Result<PathBuf> {
    Ok(path("")?
        .parent()
        .context("Missing configuration directory")?
        .join("veyveytool"))
}

pub fn load<T: Default + DeserializeOwned>(file: &str) -> Result<T> {
    let path = path(file)?;
    match fs::read_to_string(&path) {
        Ok(content) => toml::from_str(&content).with_context(|| format!("Read {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error).with_context(|| format!("Read {}", path.display())),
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
