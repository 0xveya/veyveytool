//! Fast, read-only discovery of mod folders already on the machine (next to the
//! game, in a `Mods` folder in the home folder and in `~/Downloads`) so players can pick them without browsing.

use crate::{
    ModEntryKind,
    discover::{DiscoveredSet, infer_game_from_name, inspect_path},
};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};
use veyveytool_launch::LaunchGame;

/// A ready-to-add mod folder or profile found automatically on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModSuggestion {
    pub name: String,
    pub path: PathBuf,
    pub source: &'static str,
    pub summary: String,
}

/// Discover candidate mod folders next to `game_dir` (e.g. `ELDEN RING/Game`),
/// in the `Mods` folder of `home` and in `downloads_dir` (typically
/// `~/Downloads`). Never modifies anything.
pub fn discover_suggestions(
    game: LaunchGame,
    game_dir: Option<&Path>,
    home: Option<&Path>,
    downloads_dir: Option<&Path>,
    already_saved: &[PathBuf],
) -> Vec<ModSuggestion> {
    let mut seen: BTreeSet<PathBuf> = already_saved.iter().cloned().collect();
    let mut out = Vec::new();

    if let Some(dir) = game_dir {
        scan_game_neighbors(game, dir, &mut seen, &mut out);
    }
    if let Some(home) = home {
        scan_mods_folder(game, home, &mut seen, &mut out);
    }
    if let Some(dl) = downloads_dir {
        scan_downloads(game, dl, &mut seen, &mut out);
    }
    out
}

fn scan_game_neighbors(
    game: LaunchGame,
    game_dir: &Path,
    seen: &mut BTreeSet<PathBuf>,
    out: &mut Vec<ModSuggestion>,
) {
    try_add_suggestion(game, game_dir, "Game folder", true, seen, out);
    let Ok(rd) = fs::read_dir(game_dir) else {
        return;
    };
    let mut candidates: Vec<PathBuf> = rd
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            name.contains("modengine") && entry.path().is_dir() || name.ends_with("sc_launcher.exe")
        })
        .map(|entry| entry.path())
        .collect();
    candidates.sort();
    for candidate in candidates {
        try_add_suggestion(game, &candidate, "Game folder", true, seen, out);
    }
}

/// `~/Mods` with a folder for each game, or with the mods themselves.
fn scan_mods_folder(
    game: LaunchGame,
    home: &Path,
    seen: &mut BTreeSet<PathBuf>,
    out: &mut Vec<ModSuggestion>,
) {
    for mods in folders(home) {
        if !name(&mods).eq_ignore_ascii_case("mods") {
            continue;
        }
        for path in folders(&mods).into_iter().take(MAX_LOOKED_AT) {
            match infer_game_from_name(&name(&path).replace("dark souls ", "darksouls")) {
                Some(of) if of != game => (),
                of => try_add_suggestion(game, &path, "Mods folder", of.is_some(), seen, out),
            }
        }
    }
}

fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().to_ascii_lowercase()
}

fn folders(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut folders: Vec<_> = (entries.map(|entry| entry.path()))
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();
    folders
}

/// Newest first, and only so many: a downloads folder can be huge.
const MAX_LOOKED_AT: usize = 100;

fn scan_downloads(
    game: LaunchGame,
    downloads: &Path,
    seen: &mut BTreeSet<PathBuf>,
    out: &mut Vec<ModSuggestion>,
) {
    let Ok(rd) = fs::read_dir(downloads) else {
        return;
    };
    let mut paths: Vec<_> = rd
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() || is_zip(path))
        .map(|path| (path.metadata().and_then(|m| m.modified()).ok(), path))
        .collect();
    paths.sort_by(|a, b| b.cmp(a));
    for (_, path) in paths.into_iter().take(MAX_LOOKED_AT) {
        if !is_zip(&path) {
            try_add_suggestion(game, &path, "Downloads", false, seen, out);
        } else if !seen.contains(&path) && crate::archive::holds_mod(&path, game) {
            out.push(ModSuggestion {
                name: crate::archive::archive_name(&path),
                path,
                source: "Downloads",
                summary: "zip".into(),
            });
        }
    }
}

fn is_zip(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
}

/// Folders of the newer games' files, and of the older ones'.
pub(crate) fn has_folder_of_other_games(game: LaunchGame, name: &str) -> bool {
    let newer = matches!(
        game,
        LaunchGame::EldenRing | LaunchGame::EldenRingNightreign | LaunchGame::ArmoredCore6
    );
    name.eq_ignore_ascii_case(if newer { "obj" } else { "asset" })
}

/// `is_for_game` says that whatever is in there is for `game`.
fn try_add_suggestion(
    game: LaunchGame,
    path: &Path,
    source: &'static str,
    is_for_game: bool,
    seen: &mut BTreeSet<PathBuf>,
    out: &mut Vec<ModSuggestion>,
) {
    let key = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if seen.contains(&key) {
        return;
    }
    let Ok(DiscoveredSet {
        name,
        root_dir,
        summary,
        entries,
        ..
    }) = inspect_path(path, Some(game))
    else {
        return;
    };
    let folders: Vec<&PathBuf> = entries
        .iter()
        .filter_map(|entry| match &entry.kind {
            ModEntryKind::AssetDir { path } => Some(path),
            _ => None,
        })
        .collect();
    let of_others = folders.iter().any(|path| {
        fs::read_dir(path).is_ok_and(|files| {
            files
                .flatten()
                .any(|f| has_folder_of_other_games(game, &f.file_name().to_string_lossy()))
        })
    });
    // Any program somebody downloaded has DLLs.
    let only_dlls = !is_for_game
        && entries
            .iter()
            .all(|entry| matches!(entry.kind, ModEntryKind::Dll { .. }));
    if of_others || only_dlls {
        return;
    }
    let root_key = root_dir.canonicalize().unwrap_or(root_dir);
    if seen.contains(&key) || seen.contains(&root_key) {
        return;
    }
    seen.insert(key);
    seen.insert(root_key);
    out.push(ModSuggestion {
        name,
        path: path.to_path_buf(),
        source,
        summary,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_mods_next_to_game_and_in_downloads() {
        let tmp = tempfile::tempdir().unwrap();
        let game_dir = tmp.path().join("Game");
        let downloads = tmp.path().join("Downloads");
        fs::create_dir_all(game_dir.join("mod/parts")).unwrap();
        fs::write(game_dir.join("eldenring.exe"), b"exe").unwrap();
        // A program with DLLs and a mod of an older game aren't offered.
        fs::create_dir_all(downloads.join("Program")).unwrap();
        fs::write(downloads.join("Program/lib.dll"), b"dll").unwrap();
        fs::create_dir_all(downloads.join("Old/obj")).unwrap();
        fs::write(downloads.join("Old/obj/o1.objbnd.dcx"), b"o").unwrap();
        fs::write(game_dir.join("mod/parts/a.partsbnd.dcx"), b"a").unwrap();
        fs::create_dir_all(downloads.join("CoolBoss/chr")).unwrap();
        fs::write(downloads.join("CoolBoss/chr/c2000.chrbnd.dcx"), b"c").unwrap();
        fs::create_dir_all(downloads.join("NotAMod")).unwrap();
        fs::write(downloads.join("NotAMod/notes.txt"), b"hi").unwrap();

        let suggestions = discover_suggestions(
            LaunchGame::EldenRing,
            Some(&game_dir),
            Some(tmp.path()),
            Some(&downloads),
            &[],
        );
        assert_eq!(suggestions.len(), 2);
        assert!(suggestions.iter().any(|s| s.source == "Game folder"));
        assert!(
            suggestions
                .iter()
                .any(|s| s.source == "Downloads" && s.name == "CoolBoss")
        );
    }

    #[test]
    fn finds_the_mods_of_a_game_in_a_mods_folder() {
        let home = tempfile::tempdir().unwrap();
        for file in [
            "mods/Elden Ring/mod/parts/a.partsbnd.dcx",
            "mods/Elden Ring/own.dll",
            "mods/Dark Souls 3/parts/a.partsbnd.dcx",
            "mods/Any/chr/c2000.chrbnd.dcx",
            "mods/Program/lib.dll",
        ] {
            let path = home.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"x").unwrap();
        }
        let names = |game| {
            let found = discover_suggestions(game, None, Some(home.path()), None, &[]);
            assert!(found.iter().all(|mods| mods.source == "Mods folder"));
            (found.into_iter().map(|mods| mods.name)).collect::<Vec<_>>()
        };
        assert_eq!(names(LaunchGame::EldenRing), ["Any", "Elden Ring"]);
        assert_eq!(names(LaunchGame::DarkSouls3), ["Any", "Dark Souls 3"]);
        let saved = [home.path().join("mods/Any").canonicalize().unwrap()];
        let found =
            discover_suggestions(LaunchGame::EldenRing, None, Some(home.path()), None, &saved);
        assert_eq!(found.len(), 1);
    }
}
