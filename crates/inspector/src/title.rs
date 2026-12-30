//! Supported games, their install folders and Steam library discovery.
use std::path::{Path, PathBuf};

#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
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
    pub const COUNT: usize = Self::EldenRing as usize + 1;

    /// The game whose readable-name tables apply to this title.
    pub fn names_game(self) -> Option<veyveytool_names::Game> {
        use veyveytool_names::Game;
        match self {
            Self::DarkSoulsRemastered | Self::DarkSoulsPtde => Some(Game::DarkSoulsRemastered),
            Self::DarkSouls2Scholar => Some(Game::DarkSouls2Scholar),
            Self::DarkSouls3 => Some(Game::DarkSouls3),
            Self::EldenRing => Some(Game::EldenRing),
            Self::Sekiro => None,
        }
    }

    /// Readable map name (`m10_01_00_00` → "Undead Burg / Undead Parish").
    pub fn map_name(self, map_id: &str) -> Option<&'static str> {
        veyveytool_names::map(self.names_game()?, map_id)
    }

    /// Readable character model name (`2500` → "Hollow").
    pub fn character_name(self, chr: u32) -> Option<&'static str> {
        veyveytool_names::character(self.names_game()?, chr)
    }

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

    /// All Steam copies. Use `discover` to retain diagnostics too.
    pub fn installed() -> Vec<(Self, PathBuf)> {
        discover()
            .installations
            .into_iter()
            .map(|install| (install.edition, install.root))
            .collect()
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

/// Steam library roots. Use `discover` when diagnostics must be presented.
pub fn steam_libraries() -> Vec<PathBuf> {
    discover_libraries(steam_roots()).0
}

fn steam_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join(".local/share/Steam"));
        roots.push(home.join(".steam/steam"));
        roots.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
        roots.push(home.join("Library/Application Support/Steam"));
    }
    if cfg!(windows) {
        roots.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
        roots.push(PathBuf::from(r"C:\Program Files\Steam"));
    }
    roots
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub enum InstallationSource {
    Steam,
    Manual,
}
impl InstallationSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Steam => "Steam",
            Self::Manual => "Manual",
        }
    }
}

#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct Installation {
    pub id: String,
    pub edition: Title,
    pub root: PathBuf,
    pub source: InstallationSource,
    pub label: String,
}

impl Installation {
    fn new(edition: Title, root: PathBuf, source: InstallationSource) -> Self {
        let id = format!("{}:{}:{}", edition.short(), source.label(), root.display());
        Self {
            id,
            edition,
            root,
            source,
            label: edition.label().into(),
        }
    }

    /// Run on a worker: canonicalizes and validates a manually selected folder.
    pub fn manual(edition: Title, root: &Path) -> anyhow::Result<Self> {
        validate(edition, root)?;
        let root = root
            .canonicalize()
            .map_err(|error| anyhow::anyhow!("Cannot open {}: {error}", root.display()))?;
        Ok(Self::new(edition, root, InstallationSource::Manual))
    }
}

pub fn validate(edition: Title, root: &Path) -> anyhow::Result<()> {
    let entries = std::fs::read_dir(root)
        .map_err(|error| anyhow::anyhow!("Cannot read game folder {}: {error}", root.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            anyhow::anyhow!("Cannot read game folder {}: {error}", root.display())
        })?;
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.eq_ignore_ascii_case(edition.exe()))
            && entry.file_type()?.is_file()
        {
            return Ok(());
        }
    }
    anyhow::bail!("No {} in that folder", edition.exe())
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct InstallationConfig {
    #[schemars(skip)]
    pub version: u32,
    pub manual: Vec<Installation>,
    pub hidden: Vec<String>,
    pub selected: std::collections::BTreeMap<Title, String>,
    pub active: std::collections::BTreeMap<String, Title>,
}
impl Default for InstallationConfig {
    fn default() -> Self {
        Self {
            version: 1,
            manual: Vec::new(),
            hidden: Vec::new(),
            selected: Default::default(),
            active: Default::default(),
        }
    }
}
impl InstallationConfig {
    pub fn choose<'a>(
        &self,
        discovery: &'a Discovery,
        edition: Title,
    ) -> anyhow::Result<&'a Installation> {
        let mut available = discovery
            .installations
            .iter()
            .filter(|install| install.edition == edition);
        if let Some(selected) = self.selected.get(&edition) {
            return available.find(|install| &install.id == selected).ok_or_else(|| anyhow::anyhow!("Selected {} folder is unavailable. Choose a folder in Settings → Game folders", edition.label()));
        }
        match (available.next(), available.next()) {
            (Some(install), None) => Ok(install),
            (Some(_), Some(_)) => anyhow::bail!(
                "Choose which {} installation to use in Settings → Game folders, or pass its folder path",
                edition.label()
            ),
            _ => anyhow::bail!(
                "Choose the {} folder in Settings → Game folders.{}{}",
                edition.label(),
                if discovery.diagnostics.is_empty() {
                    ""
                } else {
                    "\n"
                },
                discovery.diagnostics.join("\n")
            ),
        }
    }

    pub fn merge(&self, discovery: &mut Discovery) {
        discovery
            .installations
            .retain(|install| !self.hidden.contains(&install.id));
        discovery.installations.extend(self.manual.clone());
        discovery
            .installations
            .sort_by(|a, b| (&a.edition, &a.root, &a.id).cmp(&(&b.edition, &b.root, &b.id)));
        discovery.installations.dedup_by(|a, b| a.id == b.id);
    }
}

#[derive(Clone, Debug, Default)]
pub struct Discovery {
    pub installations: Vec<Installation>,
    pub diagnostics: Vec<String>,
}

pub fn discover() -> Discovery {
    discover_in(steam_roots())
}

fn discover_in(roots: Vec<PathBuf>) -> Discovery {
    let (libraries, diagnostics) = discover_libraries(roots);
    let mut discovery = Discovery {
        diagnostics,
        ..Default::default()
    };
    for library in libraries {
        let common = library.join("steamapps/common");
        match std::fs::read_dir(&common) {
            Ok(_) => {}
            // A library on an unplugged drive, or one with nothing installed yet.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                discovery.diagnostics.push(format!(
                    "Cannot read Steam library {}: {error}",
                    common.display()
                ));
                continue;
            }
        }
        for edition in Title::ALL {
            let root = common.join(edition.steam_folder());
            match std::fs::metadata(&root) {
                Ok(_) => match validate(edition, &root) {
                    Ok(()) => discovery.installations.push(Installation::new(
                        edition,
                        root.canonicalize().unwrap_or(root),
                        InstallationSource::Steam,
                    )),
                    // Steam leaves the folder (saves, settings, empty dirs) behind
                    // when a game is uninstalled or moved: not an installation.
                    Err(_) if std::fs::read_dir(&root).is_ok() => {}
                    Err(error) => discovery
                        .diagnostics
                        .push(format!("{}: {error:#}", root.display())),
                },
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => discovery
                    .diagnostics
                    .push(format!("Cannot read {}: {error}", root.display())),
            }
        }
    }
    discovery.installations.sort_by(|a, b| a.id.cmp(&b.id));
    discovery.installations.dedup_by(|a, b| a.id == b.id);
    discovery
}

fn discover_libraries(roots: Vec<PathBuf>) -> (Vec<PathBuf>, Vec<String>) {
    let mut libraries = Vec::new();
    let mut diagnostics = Vec::new();
    for root in roots {
        match std::fs::metadata(&root) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                diagnostics.push(format!(
                    "Cannot read Steam folder {}: {error}",
                    root.display()
                ));
                continue;
            }
            Ok(_) => {}
        }
        let root = root.canonicalize().unwrap_or(root);
        if !libraries.contains(&root) {
            libraries.push(root.clone());
        }
        let vdf = root.join("steamapps/libraryfolders.vdf");
        let text = match std::fs::read_to_string(&vdf) {
            Ok(text) => text,
            Err(error) => {
                diagnostics.push(format!(
                    "Cannot read Steam library list {}: {error}",
                    vdf.display()
                ));
                continue;
            }
        };
        let mut paths = 0;
        for line in text.lines() {
            let parts: Vec<_> = line.split('"').collect();
            if parts.len() >= 4 && parts[1] == "path" {
                paths += 1;
                let path = PathBuf::from(parts[3].replace("\\\\", "\\"));
                let path = path.canonicalize().unwrap_or(path);
                if !libraries.contains(&path) {
                    libraries.push(path);
                }
            }
        }
        if paths == 0 {
            diagnostics.push(format!("No library paths in {}", vdf.display()));
        }
    }
    (libraries, diagnostics)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_each_copy_and_ignores_leftover_folders() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let roots: Vec<_> = ["steam-a", "steam-b"]
            .map(|name| temp.path().join(name))
            .into();
        let missing = temp.path().join("unmounted-drive");
        for root in &roots {
            let game = root
                .join("steamapps/common")
                .join(Title::DarkSoulsRemastered.steam_folder());
            std::fs::create_dir_all(&game)?;
            std::fs::write(game.join(Title::DarkSoulsRemastered.exe()), [])?;
            std::fs::write(
                root.join("steamapps/libraryfolders.vdf"),
                format!(
                    "\"path\" \"{}\"\n\"path\" \"{}\"",
                    root.display(),
                    missing.display()
                ),
            )?;
        }
        // An uninstalled copy leaves its folder behind without the exe.
        std::fs::create_dir_all(
            roots[0]
                .join("steamapps/common")
                .join(Title::DarkSouls3.steam_folder()),
        )?;
        let found = discover_in(roots.clone());
        assert_eq!(found.installations.len(), 2);
        assert!(found.diagnostics.is_empty(), "{:?}", found.diagnostics);
        assert_ne!(found.installations[0].id, found.installations[1].id);
        let mut config = InstallationConfig::default();
        assert!(config.choose(&found, Title::DarkSoulsRemastered).is_err());
        config.selected.insert(
            Title::DarkSoulsRemastered,
            found.installations[1].id.clone(),
        );
        assert_eq!(
            config.choose(&found, Title::DarkSoulsRemastered)?.id,
            found.installations[1].id
        );

        let manual =
            Installation::manual(Title::DarkSoulsRemastered, &found.installations[0].root)?;
        assert_ne!(manual.id, found.installations[0].id);
        let mut merged = found.clone();
        InstallationConfig {
            manual: vec![manual.clone()],
            ..Default::default()
        }
        .merge(&mut merged);
        assert_eq!(merged.installations.len(), 3);
        assert_eq!(
            validate(Title::DarkSoulsRemastered, temp.path())
                .unwrap_err()
                .to_string(),
            "No DarkSoulsRemastered.exe in that folder"
        );
        // A directory in place of the VDF gives a real read failure on all platforms.
        let vdf = roots[0].join("steamapps/libraryfolders.vdf");
        std::fs::remove_file(&vdf)?;
        std::fs::create_dir(&vdf)?;
        assert!(
            discover_in(vec![roots[0].clone()])
                .diagnostics
                .iter()
                .any(|message| message.contains("Cannot read Steam library list"))
        );
        Ok(())
    }
}
