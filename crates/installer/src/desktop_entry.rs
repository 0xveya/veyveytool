//! The desktop entry setup writes on Linux.
#![cfg_attr(windows, allow(dead_code))]
use anyhow::{Result, ensure};
use std::path::Path;

/// Marks the entry, and with it the whole installation, as made by setup.
const MARK: &str = "X-Veyveytool-Setup=true";

/// Marks an icon that was there before setup, which leaves it alone.
const FOREIGN_ICON: &str = "X-Veyveytool-Foreign-Icon=true";

const ENTRY: &str = include_str!("../../../assets/veyveytool.desktop");

/// `~/.local/bin` isn't on every desktop's `PATH`, so the entry names the
/// executable in full.
pub fn text(executable: &Path, foreign_icon: bool) -> Result<String> {
    let path = executable.to_string_lossy();
    // An entry has no way to write them.
    ensure!(
        !path.contains(char::is_control),
        "A menu entry can't start {path:?}"
    );
    let mut entry = String::new();
    for line in ENTRY.lines() {
        if line.starts_with("Exec=") {
            entry.push_str(&format!("Exec={}\n", quote(&path)));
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

/// Quotes one argument of `Exec`:
/// <https://specifications.freedesktop.org/desktop-entry-spec/latest/exec-variables.html>
fn quote(argument: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/._-+@:,".contains(c);
    if argument.chars().all(plain) {
        return argument.to_owned();
    }
    let mut quoted = String::from("\"");
    for c in argument.chars() {
        match c {
            // Escaped once for the argument and once more as a string value.
            '"' | '`' | '$' => quoted.extend(["\\\\", c.encode_utf8(&mut [0; 4])]),
            '\\' => quoted.push_str(r"\\\\"),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    quoted + "\""
}

#[cfg(test)]
mod tests {
    use super::{is_ours, quote, text};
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

    #[test]
    fn unusual_paths_are_quoted() {
        assert_eq!(quote("/home/my files/x"), "\"/home/my files/x\"");
        assert_eq!(quote("/a$b"), r#""/a\\$b""#);
        assert_eq!(quote(r"/a\b"), r#""/a\\\\b""#);
        assert_eq!(quote("/50%/x"), "\"/50%%/x\"");
    }
}
