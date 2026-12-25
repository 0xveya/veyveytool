//! Windows organizers that run in Wine or Proton: their settings are in the
//! prefix's registry, with paths as Windows writes them.
use crate::games;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// A folder with a `drive_c` and the registry that goes with it.
#[derive(Debug)]
pub struct Prefix(PathBuf);

/// The prefixes of every Steam game, of Wine and of the usual launchers.
pub fn all() -> Vec<Prefix> {
    let mut found: Vec<Prefix> = Vec::new();
    let mut add = |folder: PathBuf| {
        for folder in [folder.join("pfx"), folder] {
            if folder.join("user.reg").is_file()
                && let Ok(folder) = folder.canonicalize()
                && !found.iter().any(|prefix| prefix.0 == folder)
            {
                found.push(Prefix(folder));
            }
        }
    };
    if let Some(folder) = std::env::var_os("WINEPREFIX") {
        add(folder.into());
    }
    let home = dirs::home_dir().unwrap_or_default();
    add(home.join(".wine"));
    let many = [
        "Games",
        "Games/Heroic/Prefixes",
        "Games/Heroic/Prefixes/default",
        ".local/share/bottles/bottles",
        ".var/app/com.usebottles.bottles/data/bottles/bottles",
        ".local/share/lutris/prefixes",
        ".local/share/wineprefixes",
    ];
    let compatdata = games::steam_libraries()
        .into_iter()
        .map(|library| library.join("steamapps/compatdata"));
    for folder in many
        .map(|name| home.join(name))
        .into_iter()
        .chain(compatdata)
    {
        for item in fs::read_dir(folder).into_iter().flatten().flatten() {
            add(item.path());
        }
    }
    found
}

impl Prefix {
    pub fn registry(&self) -> Option<String> {
        let bytes = fs::read(self.0.join("user.reg")).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Where Windows apps keep settings, for each user in the prefix.
    pub fn local_folders(&self) -> Vec<PathBuf> {
        self.app_data("Local")
    }

    /// `%APPDATA%`, which others use.
    pub fn roaming_folders(&self) -> Vec<PathBuf> {
        self.app_data("Roaming")
    }

    fn app_data(&self, kind: &str) -> Vec<PathBuf> {
        let users = fs::read_dir(self.0.join("drive_c/users"));
        (users.into_iter().flatten().flatten())
            .map(|user| user.path().join("AppData").join(kind))
            .filter(|folder| folder.is_dir())
            .collect()
    }

    /// The file a Windows path means in here, whether it exists or not.
    pub fn path(&self, windows: &str) -> PathBuf {
        let text = windows.replace('\\', "/");
        let Some((drive, rest)) = text
            .split_once(':')
            .filter(|(drive, _)| drive.len() == 1 && drive.is_ascii())
        else {
            return PathBuf::from(text);
        };
        let drive = drive.to_ascii_lowercase();
        let device = self.0.join(format!("dosdevices/{drive}:"));
        let mut path = match device.canonicalize() {
            Ok(path) => path,
            Err(_) => self.0.join(format!("drive_{drive}")),
        };
        for step in rest.split('/').filter(|step| !step.is_empty()) {
            path = child(&path, step);
        }
        path
    }
}

/// `name` in `folder`, however its case differs, as Windows would find it.
fn child(folder: &Path, name: &str) -> PathBuf {
    let exact = folder.join(name);
    if exact.exists() {
        return exact;
    }
    let lower = name.to_lowercase();
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .find(|item| item.file_name().to_string_lossy().to_lowercase() == lower)
        .map_or(exact, |item| item.path())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn windows_paths_lead_through_the_drives() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("drive_c/Speed Runs/DS3")).unwrap();
        fs::create_dir_all(root.join("dosdevices")).unwrap();
        fs::create_dir_all(root.join("elsewhere/Saves")).unwrap();
        std::os::unix::fs::symlink("../elsewhere", root.join("dosdevices/d:")).unwrap();
        let prefix = Prefix(root.clone());
        let path = |text| prefix.path(text);
        // Without its link, C: is still the folder it always is.
        assert_eq!(
            path(r"C:\speed runs\ds3"),
            root.join("drive_c/Speed Runs/DS3")
        );
        assert_eq!(path(r"D:\saves\new"), root.join("elsewhere/Saves/new"));
        assert_eq!(path("/home/me/saves"), Path::new("/home/me/saves"));
    }
}
