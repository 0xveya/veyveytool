//! The games with known save locations: names as bawa's presets use them, so a
//! game added here and one added in bawa are the same folder.
use crate::in_use::Written;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct Known {
    pub name: &'static str,
    /// veyveytool's game id, for the games it can attach to.
    pub game: Option<&'static str>,
    pub file: &'static str,
    /// Whether the game keeps running with a read-only save file.
    pub read_only: bool,
    steam_app: &'static str,
    documents: bool,
    folder: &'static [&'static str],
}

pub const KNOWN: &[Known] = &[
    Known {
        name: "Dark Souls Remastered",
        game: Some("dark-souls-1"),
        file: "DRAKS0005.sl2",
        read_only: false,
        steam_app: "570940",
        documents: true,
        folder: &["NBGI", "DARK SOULS REMASTERED"],
    },
    Known {
        name: "Dark Souls",
        game: None,
        file: "DRAKS0005.sl2",
        read_only: true,
        steam_app: "211420",
        documents: true,
        folder: &["NBGI", "DarkSouls"],
    },
    Known {
        name: "Dark Souls II",
        game: None,
        file: "DARKSII0000.sl2",
        read_only: true,
        steam_app: "236430",
        documents: false,
        folder: &["DarkSoulsII"],
    },
    Known {
        name: "Dark Souls II: SotFS",
        game: Some("dark-souls-2"),
        file: "DS2SOFS0000.sl2",
        read_only: true,
        steam_app: "335300",
        documents: false,
        folder: &["DarkSoulsII"],
    },
    Known {
        name: "Dark Souls III",
        game: Some("dark-souls-3"),
        file: "DS30000.sl2",
        read_only: true,
        steam_app: "374320",
        documents: false,
        folder: &["DarkSoulsIII"],
    },
    Known {
        name: "Sekiro",
        game: None,
        file: "S0000.sl2",
        read_only: true,
        steam_app: "814380",
        documents: false,
        folder: &["Sekiro"],
    },
    Known {
        name: "Elden Ring",
        game: Some("elden-ring"),
        file: "ER0000.sl2",
        read_only: true,
        steam_app: "1245620",
        documents: false,
        folder: &["EldenRing"],
    },
];

impl Known {
    /// The folder name to use for a new game: Windows can't have `:` in one.
    pub fn folder_name(&self) -> String {
        if cfg!(windows) {
            self.name.replace(": ", " - ")
        } else {
            self.name.to_owned()
        }
    }

    /// Save files of the game that exist, one per Steam account.
    pub fn save_files(&self) -> Vec<PathBuf> {
        user_folders(self.steam_app, self.documents)
            .into_iter()
            .flat_map(|folder| self.save_files_in(&folder))
            .collect()
    }

    fn save_files_in(&self, user_folder: &Path) -> Vec<PathBuf> {
        let mut folder = user_folder.to_owned();
        folder.extend(self.folder);
        Self::files_called(self.file, &folder)
    }

    /// Every file the game may be writing to, and when it was last written:
    /// its own ones, and those of Seamless Co-op.
    pub fn written_files(&self) -> Vec<Written> {
        (user_folders(self.steam_app, self.documents).into_iter())
            .flat_map(|mut folder| {
                folder.extend(self.folder);
                self.written_files_in(&folder)
            })
            .collect()
    }

    /// The same for a `folder` in place of the one the game keeps its saves in.
    pub fn written_files_in(&self, folder: &Path) -> Vec<Written> {
        let shared = Path::new(self.file).with_extension("co2");
        [Path::new(self.file), &shared]
            .into_iter()
            .flat_map(|name| Self::files_called(name, folder))
            .filter_map(|file| {
                let written = file.metadata().ok()?.modified().ok()?;
                Some((file, written))
            })
            .collect()
    }

    /// The files with a `name` in `folder` and those of its accounts.
    fn files_called(name: impl AsRef<Path>, folder: &Path) -> Vec<PathBuf> {
        let name = name.as_ref();
        let mut found: Vec<PathBuf> = std::iter::once(folder.join(name))
            .chain(
                std::fs::read_dir(folder)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|account| account.path())
                    .filter(|account| is_account(account))
                    .map(|account| account.join(name)),
            )
            .filter(|file| file.is_file())
            .collect();
        found.sort();
        found
    }
}

/// Whether a folder is named for a Steam account, by its number. A profile of
/// another organizer may be beside those, with a save called the same.
pub(crate) fn is_account(folder: &Path) -> bool {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    name.chars().all(|c| c.is_ascii_hexdigit()) && name.contains(|c: char| c.is_ascii_digit())
}

/// Whether a file is called like a game's save and in a folder like the one
/// the game keeps it in, or a copy of that.
pub(crate) fn is_live(file: &Path) -> bool {
    let known = matching(file);
    let folder = file.parent().unwrap_or(Path::new(""));
    !known.is_empty()
        && (is_account(folder)
            || (known.iter()).any(|known| folder.ends_with(known.folder.join("/"))))
}

/// The games whose save file is called like this one. Two share a name, and
/// are only told apart by the folder it's in.
pub fn matching(file: &Path) -> Vec<&'static Known> {
    let named = KNOWN.iter().filter(|known| {
        file.file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(known.file))
    });
    let named: Vec<_> = named.collect();
    let text = file.to_string_lossy().replace('\\', "/");
    match named
        .iter()
        .find(|known| text.contains(&format!("/{}/", known.folder.join("/"))))
    {
        Some(known) => vec![known],
        None => named,
    }
}

/// A known game by veyveytool's id, its name or a short name (`ds3`).
pub fn named(name: &str) -> Option<&'static Known> {
    KNOWN
        .iter()
        .find(|known| known.game == Some(name))
        .or_else(|| identify(name, None))
}

/// The known game a bawa game is: by its save file when that settles it, else
/// by name, since a game can be renamed.
pub fn identify(name: &str, save_file: Option<&Path>) -> Option<&'static Known> {
    // DARK SOULS and its remaster share a file name but not a folder.
    let fits = save_file.map(matching).unwrap_or_default();
    let named = by_name(name);
    match (&fits[..], named) {
        ([], named) => named,
        ([known], _) => Some(known),
        (fits, Some(named)) if fits.iter().any(|known| known.name == named.name) => Some(named),
        ([known, ..], _) => Some(known),
    }
}

/// The game a title starts with, like the one of a run called
/// "Dark Souls 2 (All Bosses) [EN]".
pub fn in_title(title: &str) -> Option<&'static Known> {
    let words: Vec<_> = (title.split(|c: char| !c.is_alphanumeric()))
        .filter(|word| !word.is_empty())
        .collect();
    (1..=words.len())
        .rev()
        .find_map(|count| by_name(&words[..count].concat()))
}

fn by_name(name: &str) -> Option<&'static Known> {
    let plain = |text: &str| {
        text.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let name = plain(name);
    let name = match name.as_str() {
        "ds1" | "dsr" => "darksoulsremastered",
        "ptde" | "darksouls1" => "darksouls",
        "ds2" | "sotfs" | "ds2sotfs" | "darksouls2" => "darksoulsiisotfs",
        "ds3" | "darksouls3" => "darksoulsiii",
        "ssdt" | "sekiroshadowsdietwice" => "sekiro",
        "er" => "eldenring",
        name => name,
    };
    KNOWN.iter().find(|known| plain(known.name) == name)
}

#[cfg(test)]
thread_local! {
    /// Tests see the games they install, not those of the computer they run on.
    pub(crate) static INSTALLED: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn user_folders(_: &str, _: bool) -> Vec<PathBuf> {
    INSTALLED.with_borrow(Clone::clone)
}

#[cfg(all(windows, not(test)))]
#[allow(clippy::disallowed_methods, reason = "games keep their saves there")]
fn user_folders(_: &str, documents: bool) -> Vec<PathBuf> {
    let folder = if documents {
        dirs::document_dir()
    } else {
        dirs::data_dir()
    };
    folder.into_iter().collect()
}

/// The user's folder in the game's Proton prefix, in every Steam library.
#[cfg(all(not(windows), not(test)))]
fn user_folders(steam_app: &str, documents: bool) -> Vec<PathBuf> {
    steam_libraries()
        .into_iter()
        .map(|library| {
            library
                .join("steamapps/compatdata")
                .join(steam_app)
                .join("pfx/drive_c/users/steamuser")
                .join(if documents {
                    "Documents"
                } else {
                    "AppData/Roaming"
                })
        })
        .filter(|folder| folder.is_dir())
        .collect()
}

#[cfg(windows)]
pub(crate) fn steam_libraries() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(not(windows))]
pub(crate) fn steam_libraries() -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let mut libraries: Vec<PathBuf> = Vec::new();
    for root in [
        ".local/share/Steam",
        ".steam/steam",
        ".var/app/com.valvesoftware.Steam/.local/share/Steam",
    ] {
        let root = home.join(root);
        let listed = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf"))
            .map(|text| library_folders(&text))
            .unwrap_or_default();
        for library in std::iter::once(root).chain(listed) {
            // ~/.steam/steam is a link to the first one.
            if let Ok(library) = library.canonicalize()
                && !libraries.contains(&library)
            {
                libraries.push(library);
            }
        }
    }
    libraries
}

#[cfg(not(windows))]
fn library_folders(vdf: &str) -> Vec<PathBuf> {
    vdf.lines()
        .filter_map(|line| {
            let value = line.trim().strip_prefix("\"path\"")?.trim();
            Some(PathBuf::from(value.trim_matches('"').replace("\\\\", "\\")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_is_named_after_its_game() {
        for (title, game) in [
            (
                "Dark Souls 2 (All Bosses) [EN]",
                Some("Dark Souls II: SotFS"),
            ),
            ("Dark Souls 3 The Ringed City", Some("Dark Souls III")),
            ("Dark Souls 1 Prepair to Die Edition", Some("Dark Souls")),
            ("Elden Ring (All Remembrances)", Some("Elden Ring")),
            ("DS3 SL1", Some("Dark Souls III")),
            ("Celeste [EN]", None),
            ("Any%", None),
            ("", None),
        ] {
            assert_eq!(in_title(title).map(|known| known.name), game, "{title}");
        }
    }

    #[test]
    fn a_game_is_identified_by_its_save_file_before_its_name() {
        let id = |name: &str, path: Option<&str>| {
            identify(name, path.map(Path::new)).map(|known| known.name)
        };
        let dsr = "/x/Documents/NBGI/DARK SOULS REMASTERED/1/DRAKS0005.sl2";
        assert_eq!(id("practice", Some(dsr)), Some("Dark Souls Remastered"));
        let ptde = "/x/Documents/NBGI/DarkSouls/DRAKS0005.sl2";
        assert_eq!(id("DSR", Some(ptde)), Some("Dark Souls"));
        assert_eq!(id("ds3", None), Some("Dark Souls III"));
        assert_eq!(
            id("Dark Souls II - SotFS", None),
            Some("Dark Souls II: SotFS")
        );
        // Where only the name says which of the two it is.
        let moved = "/games/ptde/DRAKS0005.sl2";
        assert_eq!(id("Dark Souls", Some(moved)), Some("Dark Souls"));
        assert_eq!(id("runs", Some(moved)), Some("Dark Souls Remastered"));
        assert_eq!(id("Hollow Knight", Some("/x/user1.dat")), None);
    }

    #[cfg(not(windows))]
    #[test]
    fn steam_libraries_are_read_from_the_vdf() {
        let vdf = "\"0\"\n{\n\t\"path\"\t\t\"/mnt/data/SteamLibrary\"\n\t\"label\"\t\t\"\"\n}";
        assert_eq!(
            library_folders(vdf),
            [PathBuf::from("/mnt/data/SteamLibrary")]
        );
    }

    #[test]
    fn save_files_are_found_per_account() {
        let dir = tempfile::tempdir().unwrap();
        for account in ["2", "1"] {
            let folder = dir.path().join("EldenRing").join(account);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("ER0000.sl2"), "").unwrap();
        }
        // A profile of another organizer isn't an account.
        std::fs::create_dir_all(dir.path().join("EldenRing/any%")).unwrap();
        std::fs::write(dir.path().join("EldenRing/any%/ER0000.sl2"), "").unwrap();
        let er = KNOWN.iter().find(|k| k.name == "Elden Ring").unwrap();
        let found = er.save_files_in(dir.path());
        assert_eq!(
            found,
            ["1", "2"].map(|a| dir.path().join("EldenRing").join(a).join("ER0000.sl2"))
        );
        std::fs::write(dir.path().join("EldenRing/2/ER0000.co2"), "").unwrap();
        let written = er.written_files_in(&dir.path().join("EldenRing"));
        let names: Vec<_> = written
            .iter()
            .map(|(file, _)| file.file_name().unwrap())
            .collect();
        assert_eq!(names, ["ER0000.sl2", "ER0000.sl2", "ER0000.co2"]);
    }
}
