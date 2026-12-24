//! The desktop entry and icon in the user's data folder.
use crate::setup::remove;
use crate::{Choices, Layout, desktop_entry};
use anyhow::{Context, Result};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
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

pub fn register(layout: &Layout, _version: &str, _choices: Choices) -> Result<()> {
    // The app replaces the icon when the user picks another one. One that was
    // there before the first installation isn't setup's to remove, even if it
    // looks the same.
    let there = layout.icon.exists();
    let foreign = there && !owns_icon(layout);
    let entry = desktop_entry::text(&layout.executable, foreign)?;
    if !there {
        write(&layout.icon, ICON)?;
    }
    let written = write(&layout.launcher, entry.as_bytes());
    if written.is_err() && !there {
        remove(&layout.icon)?;
    }
    written
}

/// Whether the icon came with setup, or from the app since.
fn owns_icon(layout: &Layout) -> bool {
    let entry = std::fs::read_to_string(&layout.launcher).unwrap_or_default();
    desktop_entry::is_ours(&entry) && !desktop_entry::has_foreign_icon(&entry)
}

/// Nothing, as [`register`] itself changes nothing when it fails.
pub struct Registration;

impl Registration {
    pub fn now(_layout: &Layout, _choices: Choices) -> Result<Self> {
        Ok(Self)
    }

    pub fn restore(self, _layout: &Layout) -> Result<()> {
        Ok(())
    }
}

/// Writes all of the file or nothing.
fn write(file: &Path, content: &[u8]) -> Result<()> {
    let folder = file.parent().unwrap_or(Path::new("."));
    let write = || {
        std::fs::create_dir_all(folder)?;
        let mut staged = tempfile::NamedTempFile::new_in(folder)?;
        staged.write_all(content)?;
        let readable = std::fs::Permissions::from_mode(0o644);
        staged.as_file().set_permissions(readable)?;
        staged.persist(file).map_err(|error| error.error)
    };
    write().with_context(|| format!("Can't write {}", file.display()))?;
    Ok(())
}

pub fn unregister(layout: &Layout) -> Result<()> {
    if owns_icon(layout) {
        remove(&layout.icon)?;
    }
    remove(&layout.launcher)
}

/// There is no copy of setup on Linux.
pub fn remove_setup(_setup: &Path) -> Result<Option<PathBuf>> {
    Ok(None)
}

pub fn delete_after_exit(_file: &Path) {}

/// The desktop decides whether the app's window comes to the front.
pub fn hand_over(_app: &std::process::Child) {}
