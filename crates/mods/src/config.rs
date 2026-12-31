//! Persistent per-game mod sets (`mods.toml`).

use crate::ModCheck;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};
use veyveytool_launch::LaunchGame;

/// Settings filename inside `veyveytool`'s configuration directory.
pub const FILE: &str = "mods.toml";

/// How a mod set is started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SetKind {
    /// Loaded through veyveytool's built-in VFS + DLL mod host (offline, no EAC).
    #[default]
    Managed,
    /// Seamless Co-op launcher (`ersc_launcher.exe`, `ds3sc_launcher.exe`, …),
    /// launched directly as the player would; auto-attach defaults off so it is
    /// never combined with cheats unasked.
    SeamlessCoop,
    /// Another standalone mod launcher executable inside the picked folder.
    ExternalLauncher,
}

/// One toggleable & orderable item inside a [`ModSet`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModEntry {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub kind: ModEntryKind,
}

fn default_true() -> bool {
    true
}

/// What a [`ModEntry`] loads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ModEntryKind {
    /// Directory containing FromSoftware loose asset structure (`parts/`,
    /// `chr/`, `regulation.bin`, …).
    AssetDir { path: PathBuf },
    /// Native DLL mod loaded into the game process.
    Dll {
        path: PathBuf,
        #[serde(default)]
        load_delay_ms: u64,
        #[serde(default)]
        optional: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        init_symbol: Option<String>,
    },
    /// Standalone launcher executable (Seamless Co-op or other mod launcher).
    Launcher {
        exe: PathBuf,
        #[serde(default)]
        args: Vec<String>,
    },
}

impl ModEntryKind {
    pub fn path(&self) -> &PathBuf {
        match self {
            Self::AssetDir { path } | Self::Dll { path, .. } => path,
            Self::Launcher { exe, .. } => exe,
        }
    }
}

/// A named collection of mods for one game, remembered per game.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModSet {
    pub id: String,
    pub name: String,
    pub game: LaunchGame,
    /// Folder or profile the player originally picked (or unpacked zip folder).
    pub root_dir: PathBuf,
    /// What was picked, to look at it again when mods are added to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<PathBuf>,
    #[serde(default)]
    pub kind: SetKind,
    /// Ordered highest-priority first (upper entry wins on file clashes).
    #[serde(default)]
    pub entries: Vec<ModEntry>,
    /// Optional isolated save filename (e.g. `"my-mods.sl2"`). When `Some`,
    /// the mod host redirects save reads/writes to this file so modded
    /// characters never touch the normal save.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolated_save: Option<String>,
    /// The warning about the game's version the player started with anyway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted: Option<String>,
    /// Short summary captured when scanned (e.g. `"regulation, 12 models, 1 DLL"`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
}

impl ModSet {
    /// Whether the player already started the game despite `check`. Another
    /// version of the mod or the game has another message, and asks again.
    pub fn has_accepted(&self, check: &ModCheck) -> bool {
        self.accepted.as_ref() == Some(&check.message)
    }

    /// Asset directories in priority order (upper / index 0 wins).
    pub fn enabled_asset_dirs(&self) -> Vec<&ModEntry> {
        self.entries
            .iter()
            .filter(|e| e.enabled && matches!(e.kind, ModEntryKind::AssetDir { .. }))
            .collect()
    }

    /// Enabled DLL mods in load order.
    pub fn enabled_dlls(&self) -> Vec<&ModEntry> {
        self.entries
            .iter()
            .filter(|e| e.enabled && matches!(e.kind, ModEntryKind::Dll { .. }))
            .collect()
    }

    /// First enabled standalone launcher entry, if this set launches an external exe.
    pub fn active_launcher(&self) -> Option<(&PathBuf, &[String])> {
        self.entries
            .iter()
            .find_map(|e| match (&e.kind, e.enabled) {
                (ModEntryKind::Launcher { exe, args }, true) => Some((exe, args.as_slice())),
                _ => None,
            })
    }

    /// Move entry `from` to `to` (clamped), returning `true` if the order changed.
    pub fn move_entry(&mut self, from: usize, to: usize) -> bool {
        if from >= self.entries.len() || self.entries.is_empty() {
            return false;
        }
        let target = to.min(self.entries.len() - 1);
        if from == target {
            return false;
        }
        let item = self.entries.remove(from);
        self.entries.insert(target, item);
        true
    }
}

/// Top-level `mods.toml` structure, keyed by game.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModsConfig {
    /// Active mod set id per game (`None` = vanilla / no mods).
    pub active: BTreeMap<LaunchGame, String>,
    /// All saved mod sets, the last used first.
    pub sets: Vec<ModSet>,
}

impl ModsConfig {
    pub fn sets_for(&self, game: LaunchGame) -> Vec<&ModSet> {
        self.sets.iter().filter(|s| s.game == game).collect()
    }

    pub fn active_for(&self, game: LaunchGame) -> Option<&ModSet> {
        let id = self.active.get(&game)?;
        self.sets.iter().find(|s| s.game == game && &s.id == id)
    }

    pub fn set_active(&mut self, game: LaunchGame, id: Option<String>) {
        match id {
            Some(id) => {
                self.active.insert(game, id);
            }
            None => {
                self.active.remove(&game);
            }
        }
    }

    pub fn upsert_set(&mut self, set: ModSet) -> String {
        let id = set.id.clone();
        if let Some(existing) = self.sets.iter_mut().find(|s| s.id == id) {
            *existing = set;
        } else {
            self.sets.push(set);
        }
        id
    }

    /// Put a set at the top of the list: the last one used comes first.
    pub fn move_first(&mut self, id: &str) {
        if let Some(at) = self.sets.iter().position(|s| s.id == id) {
            let set = self.sets.remove(at);
            self.sets.insert(0, set);
        }
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut ModSet> {
        self.sets.iter_mut().find(|s| s.id == id)
    }

    pub fn remove_set(&mut self, id: &str) -> bool {
        let before = self.sets.len();
        self.sets.retain(|s| s.id != id);
        self.active.retain(|_, active_id| active_id != id);
        self.sets.len() != before
    }
}

/// What the games call their own save files.
const NORMAL_SAVES: [&str; 7] = [
    "er0000.sl2",
    "nr0000.sl2",
    "ds30000.sl2",
    "ds2sofs0000.sl2",
    "draks0005.sl2",
    "s0000.sl2",
    "ac60000.sl2",
];

/// Whether `name` is a name for a save file of a mod: not a path out of its
/// folder, and not the game's normal one.
pub fn is_save_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".sl2")
        && !NORMAL_SAVES.contains(&lower.as_str())
        && name.len() <= 100
        && !name.starts_with('.')
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !name.chars().any(char::is_control)
}

/// A name for the save file of a mod set, e.g. `vt-my-mods.sl2`.
pub fn default_isolated_save_name(set_name: &str) -> String {
    let slug: String = set_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let base = if slug.is_empty() {
        "modded".to_owned()
    } else {
        slug.chars().take(40).collect()
    };
    format!("vt-{base}.sl2")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mod_never_gets_the_normal_save() {
        assert!(is_save_name("vt-my-mods.sl2"));
        assert!(!is_save_name("ER0000.sl2"));
        assert!(!is_save_name("../other.sl2"));
        assert!(!is_save_name("notes.txt"));
    }

    #[test]
    fn round_trips_mods_toml() {
        let mut cfg = ModsConfig::default();
        let set = ModSet {
            id: "set-1".into(),
            name: "Cool mods".into(),
            game: LaunchGame::EldenRing,
            root_dir: PathBuf::from("/mods/cool"),
            source: None,
            kind: SetKind::Managed,
            entries: vec![
                ModEntry {
                    id: "m1".into(),
                    name: "Armor".into(),
                    enabled: true,
                    kind: ModEntryKind::AssetDir {
                        path: PathBuf::from("/mods/cool/armor"),
                    },
                },
                ModEntry {
                    id: "d1".into(),
                    name: "tweaks.dll".into(),
                    enabled: true,
                    kind: ModEntryKind::Dll {
                        path: PathBuf::from("/mods/cool/tweaks.dll"),
                        load_delay_ms: 5000,
                        optional: false,
                        init_symbol: None,
                    },
                },
            ],
            isolated_save: Some("vt-cool-mods.sl2".into()),
            accepted: None,
            summary: "1 mod, 1 DLL".into(),
        };
        cfg.upsert_set(set);
        cfg.set_active(LaunchGame::EldenRing, Some("set-1".into()));

        let text = toml::to_string_pretty(&cfg).unwrap();
        let back: ModsConfig = toml::from_str(&text).unwrap();
        assert_eq!(back, cfg);
        assert_eq!(
            back.active_for(LaunchGame::EldenRing).unwrap().name,
            "Cool mods"
        );
    }

    #[test]
    fn reorder_moves_upper_winner_cleanly() {
        let mut set = ModSet {
            id: "s".into(),
            name: "Test".into(),
            game: LaunchGame::EldenRing,
            root_dir: PathBuf::from("/tmp"),
            source: None,
            kind: SetKind::Managed,
            entries: vec![
                ModEntry {
                    id: "a".into(),
                    name: "A".into(),
                    enabled: true,
                    kind: ModEntryKind::AssetDir {
                        path: PathBuf::from("/tmp/a"),
                    },
                },
                ModEntry {
                    id: "b".into(),
                    name: "B".into(),
                    enabled: true,
                    kind: ModEntryKind::AssetDir {
                        path: PathBuf::from("/tmp/b"),
                    },
                },
            ],
            isolated_save: None,
            accepted: None,
            summary: String::new(),
        };
        assert!(set.move_entry(1, 0));
        assert_eq!(set.entries[0].id, "b");
        assert_eq!(set.entries[1].id, "a");
        assert!(!set.move_entry(0, 0));
    }
}
