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
    // The app replaces the icon when the user picks another one.
    if !layout.icon.exists() {
        write(&layout.icon, ICON)?;
    }
    let entry = desktop_entry::text(&layout.executable)?;
    write(&layout.launcher, entry.as_bytes())
}

/// A failed [`register`] leaves nothing: its last step is the entry, and setup
/// removes the icon.
pub fn undo_register(_layout: &Layout) {}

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
    remove(&layout.launcher)
}

/// There is no copy of setup on Linux.
pub fn remove_setup(_setup: &Path) -> Result<Option<PathBuf>> {
    Ok(None)
}

pub fn delete_after_exit(_file: &Path) {}

/// The desktop decides whether the app's window comes to the front.
pub fn hand_over(_app: &std::process::Child) {}
