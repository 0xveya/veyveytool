//! The desktop entry and icon in the user's data folder.
use crate::setup::remove;
use crate::{Choices, Layout, desktop_entry};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

const ICON: &[u8] = include_bytes!("../../../../assets/app-icon-256.png");

pub fn layout() -> Result<Layout> {
    let home = dirs::home_dir().context("Can't find your home folder")?;
    let data = dirs::data_dir().context("Can't find your data folder")?;
    Ok(Layout::linux(&home, &data))
}

pub fn is_installed(layout: &Layout) -> bool {
    std::fs::read_to_string(&layout.launcher).is_ok_and(|entry| desktop_entry::is_ours(&entry))
}

/// Refuses to replace a veyveytool that came from somewhere else.
pub fn check_vacant(layout: &Layout) -> Result<()> {
    for file in [&layout.executable, &layout.launcher] {
        if file.symlink_metadata().is_ok() {
            bail!(
                "{} is already there, but not from this setup. Move it away, then try again",
                file.display()
            );
        }
    }
    Ok(())
}

pub fn register(layout: &Layout, _version: &str, _choices: Choices) -> Result<()> {
    // The app replaces the icon when the user picks another one.
    if !layout.icon.exists() {
        write(&layout.icon, ICON)?;
    }
    let entry = desktop_entry::text(&layout.executable);
    write(&layout.launcher, entry.as_bytes())
}

fn write(file: &Path, content: &[u8]) -> Result<()> {
    let folder = file.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::write(file, content))
        .with_context(|| format!("Can't write {}", file.display()))
}

pub fn unregister(layout: &Layout) -> Result<()> {
    remove(&layout.launcher)
}

/// There is no copy of setup on Linux.
pub fn remove_setup(_setup: &Path) -> Result<Option<PathBuf>> {
    Ok(None)
}

pub fn delete_after_exit(_file: &Path) {}
