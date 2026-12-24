//! The desktop entry setup writes on Linux.
#![cfg_attr(windows, allow(dead_code))]
use anyhow::Result;
use std::path::Path;

/// Marks the entry, and with it the whole installation, as made by setup.
const MARK: &str = "X-Veyveytool-Setup=true";

/// Marks an icon that was there before setup, which leaves it alone.
const FOREIGN_ICON: &str = "X-Veyveytool-Foreign-Icon=true";

const ENTRY: &str = include_str!("../../../assets/veyveytool.desktop");

/// `~/.local/bin` isn't on every desktop's `PATH`, so the entry names the
/// executable in full.
pub fn text(executable: &Path, foreign_icon: bool) -> Result<String> {
    let command = veyveytool_desktop_entry::exec([&*executable.to_string_lossy()])?;
    let mut entry = String::new();
    for line in ENTRY.lines() {
        if line.starts_with("Exec=") {
            entry.push_str(&format!("Exec={command}\n"));
        } else {
            entry.push_str(line);
            entry.push('\n');
        }
    }
    for mark in [Some(MARK), foreign_icon.then_some(FOREIGN_ICON)] {
        entry.extend(mark.into_iter().flat_map(|mark| [mark, "\n"]));
    }
    Ok(entry)
}

pub fn is_ours(entry: &str) -> bool {
    entry.lines().any(|line| line == MARK)
}

pub fn has_foreign_icon(entry: &str) -> bool {
    entry.lines().any(|line| line == FOREIGN_ICON)
}

#[cfg(test)]
mod tests {
    use super::{is_ours, text};
    use std::path::Path;

    #[test]
    fn the_entry_starts_the_installed_binary() {
        let entry = text(Path::new("/home/me/.local/bin/veyveytool"), false).unwrap();
        assert!(entry.starts_with("[Desktop Entry]\n"));
        assert!(entry.contains("\nExec=/home/me/.local/bin/veyveytool\n"));
        assert_eq!(entry.matches("Exec=").count(), 1);
        assert!(is_ours(&entry));
        assert!(!is_ours(super::ENTRY));
        assert!(text(Path::new("/home/a\nExec=b/veyveytool"), false).is_err());
    }
}
