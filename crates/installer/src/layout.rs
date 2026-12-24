//! Which files belong to an installation.
use std::path::{Path, PathBuf};
use veyveytool_update::DOWNLOAD;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub executable: PathBuf,
    pub icon: PathBuf,
    /// Start menu shortcut or desktop entry.
    pub launcher: PathBuf,
    /// The shortcut the user can ask for, where that is common.
    pub desktop_shortcut: Option<PathBuf>,
    /// A copy of setup that the list of installed apps uninstalls with.
    pub setup: Option<PathBuf>,
    /// The registry key of the list of installed apps, below the current user.
    pub listing: Option<String>,
}

impl Layout {
    /// `local` and `roaming` are the user's application data folders.
    pub fn windows(local: &Path, roaming: &Path, desktop: Option<&Path>) -> Self {
        let folder = local.join("Programs").join("veyveytool");
        let menu = ["Microsoft", "Windows", "Start Menu", "Programs"];
        Self {
            executable: folder.join("veyveytool.exe"),
            icon: folder.join("veyveytool.ico"),
            launcher: roaming
                .join(menu.iter().collect::<PathBuf>())
                .join("veyveytool.lnk"),
            desktop_shortcut: desktop.map(|desktop| desktop.join("veyveytool.lnk")),
            setup: Some(folder.join("veyveytool-setup.exe")),
            listing: Some(veyveytool_update::UNINSTALL_KEY.into()),
        }
    }

    /// `data` is `$XDG_DATA_HOME`.
    pub fn linux(home: &Path, data: &Path) -> Self {
        Self {
            executable: home.join(".local/bin/veyveytool"),
            icon: data.join("icons/hicolor/256x256/apps/veyveytool.png"),
            launcher: data.join("applications/veyveytool.desktop"),
            desktop_shortcut: None,
            setup: None,
            listing: None,
        }
    }

    pub fn folder(&self) -> &Path {
        self.executable.parent().unwrap_or(Path::new("."))
    }

    /// What earlier updates left in [`folder`](Self::folder), by setup or by
    /// the app itself: the previous binary and unfinished downloads.
    pub fn leftovers(&self) -> Vec<PathBuf> {
        let entries = std::fs::read_dir(self.folder());
        entries
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_name().to_str().is_some_and(is_leftover))
            .map(|entry| entry.path())
            .collect()
    }
}

fn is_leftover(name: &str) -> bool {
    if matches!(name, "veyveytool.old" | "veyveytool.new") {
        return true;
    }
    let old = name.strip_prefix("veyveytool.old-");
    let stamped = old.is_some_and(|stamp| stamp.bytes().all(|b| b.is_ascii_digit()));
    let download = name
        .strip_prefix(DOWNLOAD.0)
        .and_then(|name| name.strip_suffix(DOWNLOAD.1));
    stamped || download.is_some_and(|id| id.bytes().all(|b| b.is_ascii_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::{Layout, is_leftover};
    use std::path::Path;

    #[test]
    fn windows_installs_per_user() {
        let (local, roaming) = (Path::new("local"), Path::new("roaming"));
        let layout = Layout::windows(local, roaming, Some(Path::new("desktop")));
        let folder = local.join("Programs").join("veyveytool");
        assert_eq!(layout.folder(), folder);
        assert_eq!(layout.executable, folder.join("veyveytool.exe"));
        assert_eq!(layout.setup, Some(folder.join("veyveytool-setup.exe")));
        assert_eq!(
            layout.launcher,
            roaming.join("Microsoft/Windows/Start Menu/Programs/veyveytool.lnk")
        );
        assert_eq!(
            layout.desktop_shortcut,
            Some(Path::new("desktop").join("veyveytool.lnk"))
        );
    }

    #[test]
    fn linux_follows_the_base_directories() {
        let layout = Layout::linux(Path::new("/home/me"), Path::new("/data"));
        assert_eq!(
            layout.executable,
            Path::new("/home/me/.local/bin/veyveytool")
        );
        assert_eq!(
            layout.launcher,
            Path::new("/data/applications/veyveytool.desktop")
        );
        assert_eq!(
            layout.icon,
            Path::new("/data/icons/hicolor/256x256/apps/veyveytool.png")
        );
        assert_eq!((layout.setup, layout.desktop_shortcut), (None, None));
    }

    #[test]
    fn only_files_of_updates_are_leftovers() {
        for name in [
            "veyveytool.old",
            "veyveytool.new",
            "veyveytool.old-1766500000",
            ".vt-download-4711.tmp",
            ".vt-download-aB3xYz.tmp",
        ] {
            assert!(is_leftover(name), "{name}");
        }
        for name in [
            "veyveytool",
            "veyveytool.exe",
            "veyveytool.old-backup",
            "veyveytool.toml",
            "other.old",
            ".vt-download-../x.tmp",
            ".vt-download-1",
        ] {
            assert!(!is_leftover(name), "{name}");
        }
    }
}
