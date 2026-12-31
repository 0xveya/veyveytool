//! Asset file filtering and clash detection across ordered mod directories
//! (upper / earlier entry wins).

use crate::{ModEntry, ModEntryKind, ModSet};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

/// Known top-level FromSoftware loose asset directories.
pub const ASSET_DIRS: &[&str] = &[
    "action",
    "adhoc",
    "asset",
    "chr",
    "cutscene",
    "event",
    "expression",
    "facegen",
    "font",
    "hkxbnd",
    "map",
    "material",
    "menu",
    "movie",
    "movie_dlc",
    "movww",
    "msg",
    "mtd",
    "obj",
    "other",
    "param",
    "paramdef",
    "parts",
    "remo",
    "script",
    "sd",
    "sfx",
    "shader",
    "sound",
];

/// The file with a game's parameters: `Data0.bdt` in Dark Souls III.
pub const REGULATIONS: &[&str] = &["regulation.bin", "data0.bdt"];

/// Extensions of files the games load.
const ASSET_EXTS: &[&str] = &[
    "bdt",
    "bhd",
    "bk2",
    "bnd",
    "bnk",
    "breakobj",
    "btab",
    "btl",
    "btpb",
    "ccm",
    "cutscenebnd",
    "dcx",
    "emeld",
    "emevd",
    "entryfilelist",
    "esd",
    "esdbnd",
    "evd",
    "ffx",
    "ffxbnd",
    "fev",
    "flver",
    "fmg",
    "fpo",
    "fsb",
    "fxr",
    "gfx",
    "gparam",
    "grass",
    "hks",
    "hkx",
    "hkxbdt",
    "hkxbhd",
    "itl",
    "ivinfo",
    "luabnd",
    "luagnl",
    "luainfo",
    "matbin",
    "mcg",
    "mcp",
    "mqb",
    "msb",
    "mtd",
    "nva",
    "nvm",
    "nvma",
    "param",
    "parambnd",
    "remobnd",
    "sblytbnd",
    "sfd",
    "spx",
    "tae",
    "tpf",
    "tpfbdt",
    "tpfbhd",
    "vpo",
    "wem",
];

/// A relative asset path overridden by more than one enabled mod in a set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileClash {
    /// Normalized lowercase relative path (e.g. `"regulation.bin"`,
    /// `"parts/am_m_1100.partsbnd.dcx"`).
    pub relative_path: String,
    pub winner_id: String,
    pub winner_name: String,
    /// Names of lower-priority mods shadowed by `winner_name`.
    pub losers: Vec<String>,
}

/// Returns `true` for authoring, editor, backup, and OS metadata files that
/// must never be mounted into the game's VFS (Smithbox `project.json`, `.csv`,
/// `.prev`, logs, READMEs, etc.).
pub fn is_ignored_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return true;
    };
    let lower = name.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "project.json"
            | ".ds_store"
            | "thumbs.db"
            | "desktop.ini"
            | "mod_loader_config.ini"
            | "mod_loader_log.txt"
            | "modengine.toml"
            | "steam_appid.txt"
    ) {
        return true;
    }
    if lower.starts_with("readme")
        || lower.starts_with("license")
        || lower.starts_with("changelog")
        || lower.starts_with("config_") && lower.ends_with(".toml")
        || lower.starts_with("launchmod_") && lower.ends_with(".bat")
    {
        return true;
    }
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some(
            "csv"
                | "prev"
                | "bak"
                | "log"
                | "txt"
                | "md"
                | "pdf"
                | "zip"
                | "rar"
                | "7z"
                | "toml"
                | "me3"
                | "ini"
                | "bat"
                | "sh"
                | "exe"
                | "dll"
                | "png"
                | "jpg"
                | "jpeg"
                | "webp"
        )
    )
}

/// Returns `true` if `rel` (normalized forward-slash lowercase relative path)
/// looks like a file a FromSoftware game actually loads from a mod directory.
pub fn is_game_asset_rel(rel: &str) -> bool {
    if REGULATIONS.contains(&rel) {
        return true;
    }
    let ext = rel.rsplit_once('.').map_or("", |(_, ext)| ext);
    match rel.split_once('/') {
        Some((first, _)) => {
            ASSET_DIRS.contains(&first) && ASSET_EXTS.contains(&ext) || ext == "dcx"
        }
        // On its own a font or a script could be anything.
        None => matches!(ext, "dcx" | "tpf" | "flver" | "emevd" | "fmg" | "bnk"),
    }
}

/// Whether `dir` itself is laid out like a mod: a regulation or packed files
/// directly in it, or folders of the game with at least one file it loads.
pub fn holds_game_files(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    let mut folders = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let path = entry.path();
        if path.is_file() && !is_ignored_file(&path) && is_game_asset_rel(&name) {
            return true;
        }
        if path.is_dir() && ASSET_DIRS.contains(&name.as_str()) {
            folders.push((name, path));
        }
    }
    folders.into_iter().any(|(name, path)| {
        WalkDir::new(&path).into_iter().flatten().any(|entry| {
            entry.file_type().is_file()
                && !is_ignored_file(entry.path())
                && entry
                    .path()
                    .strip_prefix(&path)
                    .is_ok_and(|rel| is_game_asset_rel(&format!("{name}/{}", normalize_rel(rel))))
        })
    })
}

/// Walk `dir` and return every loadable game asset `(normalized_rel, abs_path)`.
pub fn collect_asset_files(dir: &Path) -> Vec<(String, PathBuf)> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for entry in WalkDir::new(dir).follow_links(false).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let abs = entry.path();
        if is_ignored_file(abs) {
            continue;
        }
        let Ok(rel) = abs.strip_prefix(dir) else {
            continue;
        };
        let norm = normalize_rel(rel);
        if is_game_asset_rel(&norm) {
            out.push((norm, abs.to_path_buf()));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Normalize a relative path to lowercase forward slashes.
pub fn normalize_rel(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join("/")
}

/// Find every asset file overridden by more than one enabled [`ModEntry`] in
/// `set`. The upper (earlier) entry in `set.entries` wins.
pub fn find_clashes(set: &ModSet) -> Vec<FileClash> {
    let mut owners: BTreeMap<String, Vec<(&ModEntry, PathBuf)>> = BTreeMap::new();
    for entry in set.enabled_asset_dirs() {
        let ModEntryKind::AssetDir { path } = &entry.kind else {
            continue;
        };
        for (rel, abs) in collect_asset_files(path) {
            owners.entry(rel).or_default().push((entry, abs));
        }
    }
    let mut clashes = Vec::new();
    for (relative_path, list) in owners {
        if list.len() < 2 {
            continue;
        }
        let winner = list[0].0;
        let losers = list[1..].iter().map(|(e, _)| e.name.clone()).collect();
        clashes.push(FileClash {
            relative_path,
            winner_id: winner.id.clone(),
            winner_name: winner.name.clone(),
            losers,
        });
    }
    clashes
}

/// Find the winning `regulation.bin` path across enabled asset dirs in `set`.
pub fn winning_regulation(set: &ModSet) -> Option<(&ModEntry, PathBuf)> {
    for entry in set.enabled_asset_dirs() {
        let ModEntryKind::AssetDir { path } = &entry.kind else {
            continue;
        };
        let Ok(files) = std::fs::read_dir(path) else {
            continue;
        };
        let regulation = files.flatten().find(|file| {
            let name = file.file_name().to_string_lossy().to_ascii_lowercase();
            REGULATIONS.contains(&name.as_str())
        });
        if let Some(file) = regulation {
            return Some((entry, file.path()));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SetKind;
    use std::fs;
    use veyveytool_launch::LaunchGame;

    #[test]
    fn upper_mod_wins_and_editor_files_are_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        let m1 = tmp.path().join("mod_top");
        let m2 = tmp.path().join("mod_bottom");
        fs::create_dir_all(m1.join("parts")).unwrap();
        fs::create_dir_all(m2.join("parts")).unwrap();
        fs::write(m1.join("parts/am_m_1100.partsbnd.dcx"), b"top").unwrap();
        fs::write(m2.join("parts/am_m_1100.partsbnd.dcx"), b"bottom").unwrap();
        // Ignored authoring files must not clash.
        fs::write(m1.join("project.json"), b"{}").unwrap();
        fs::write(m2.join("project.json"), b"{}").unwrap();
        fs::write(m1.join("params.csv"), b"a,b").unwrap();
        fs::write(m2.join("params.csv"), b"a,b").unwrap();
        fs::write(m1.join("regulation.bin.prev"), b"old").unwrap();
        fs::write(m2.join("regulation.bin.prev"), b"old").unwrap();

        let set = ModSet {
            id: "s".into(),
            name: "Test".into(),
            game: LaunchGame::EldenRing,
            root_dir: tmp.path().to_path_buf(),
            source: None,
            kind: SetKind::Managed,
            entries: vec![
                ModEntry {
                    id: "1".into(),
                    name: "Top Mod".into(),
                    enabled: true,
                    kind: ModEntryKind::AssetDir { path: m1 },
                },
                ModEntry {
                    id: "2".into(),
                    name: "Bottom Mod".into(),
                    enabled: true,
                    kind: ModEntryKind::AssetDir { path: m2 },
                },
            ],
            isolated_save: None,
            accepted: None,
            summary: String::new(),
        };

        let clashes = find_clashes(&set);
        assert_eq!(clashes.len(), 1);
        assert_eq!(clashes[0].relative_path, "parts/am_m_1100.partsbnd.dcx");
        assert_eq!(clashes[0].winner_name, "Top Mod");
        assert_eq!(clashes[0].losers, vec!["Bottom Mod"]);
    }
}
