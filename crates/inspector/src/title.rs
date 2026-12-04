//! Supported games, their install folders and Steam library discovery.
use std::path::{Path, PathBuf};

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum Title {
    DarkSoulsRemastered,
    DarkSoulsPtde,
    DarkSouls2Scholar,
    DarkSouls3,
    Sekiro,
    EldenRing,
}

impl Title {
    pub const ALL: [Self; 6] = [
        Self::DarkSoulsRemastered,
        Self::DarkSoulsPtde,
        Self::DarkSouls2Scholar,
        Self::DarkSouls3,
        Self::Sekiro,
        Self::EldenRing,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::DarkSoulsRemastered => "Dark Souls Remastered",
            Self::DarkSoulsPtde => "Dark Souls: Prepare to Die",
            Self::DarkSouls2Scholar => "Dark Souls II: SotFS",
            Self::DarkSouls3 => "Dark Souls III",
            Self::Sekiro => "Sekiro",
            Self::EldenRing => "Elden Ring",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Self::DarkSoulsRemastered => "dsr",
            Self::DarkSoulsPtde => "ds1",
            Self::DarkSouls2Scholar => "ds2",
            Self::DarkSouls3 => "ds3",
            Self::Sekiro => "sekiro",
            Self::EldenRing => "er",
        }
    }

    pub fn from_short(short: &str) -> Option<Self> {
        let short = short.to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|t| t.short() == short)
            .or(match short.as_str() {
                "dark-souls-1" | "ds1r" => Some(Self::DarkSoulsRemastered),
                "dark-souls-2" | "ds2s" | "sotfs" => Some(Self::DarkSouls2Scholar),
                "dark-souls-3" => Some(Self::DarkSouls3),
                "elden-ring" | "eldenring" => Some(Self::EldenRing),
                _ => None,
            })
    }

    /// Exe that identifies the game folder.
    pub fn exe(self) -> &'static str {
        match self {
            Self::DarkSoulsRemastered => "DarkSoulsRemastered.exe",
            Self::DarkSoulsPtde => "DARKSOULS.exe",
            Self::DarkSouls2Scholar => "DarkSoulsII.exe",
            Self::DarkSouls3 => "DarkSoulsIII.exe",
            Self::Sekiro => "sekiro.exe",
            Self::EldenRing => "eldenring.exe",
        }
    }

    /// Folder under `steamapps/common` holding the exe.
    fn steam_folder(self) -> &'static str {
        match self {
            Self::DarkSoulsRemastered => "DARK SOULS REMASTERED",
            Self::DarkSoulsPtde => "Dark Souls Prepare to Die Edition/DATA",
            Self::DarkSouls2Scholar => "Dark Souls II Scholar of the First Sin/Game",
            Self::DarkSouls3 => "DARK SOULS III/Game",
            Self::Sekiro => "Sekiro",
            Self::EldenRing => "ELDEN RING/Game",
        }
    }

    pub fn detect(dir: &Path) -> Option<Self> {
        Self::ALL.into_iter().find(|t| has_ci(dir, t.exe()))
    }

    /// Installed copies found in Steam libraries.
    pub fn installed() -> Vec<(Self, PathBuf)> {
        let mut out = Vec::new();
        for library in steam_libraries() {
            for title in Self::ALL {
                let dir = library.join("steamapps/common").join(title.steam_folder());
                if has_ci(&dir, title.exe()) && !out.iter().any(|(t, _)| *t == title) {
                    out.push((title, dir));
                }
            }
        }
        out.sort();
        out
    }
}

fn has_ci(dir: &Path, name: &str) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        })
    })
}

/// Steam library roots from `libraryfolders.vdf` on Linux, Windows and macOS.
pub fn steam_libraries() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join(".local/share/Steam"));
        roots.push(home.join(".steam/steam"));
        roots.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
        roots.push(home.join("Library/Application Support/Steam"));
    }
    roots.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
    roots.push(PathBuf::from(r"C:\Program Files\Steam"));
    let mut libraries: Vec<PathBuf> = Vec::new();
    for root in roots {
        let vdf = root.join("steamapps").join("libraryfolders.vdf");
        let Ok(text) = std::fs::read_to_string(&vdf) else {
            continue;
        };
        let root = root.canonicalize().unwrap_or(root);
        if !libraries.contains(&root) {
            libraries.push(root);
        }
        for line in text.lines() {
            let parts: Vec<&str> = line.split('"').collect();
            if parts.len() >= 4 && parts[1] == "path" {
                let path = PathBuf::from(parts[3].replace("\\\\", "\\"));
                let path = path.canonicalize().unwrap_or(path);
                if !libraries.contains(&path) {
                    libraries.push(path);
                }
            }
        }
    }
    libraries.retain(|l| l.exists());
    libraries
}
