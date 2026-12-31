//! One-step recognition of whatever mod folder or profile a player picks:
//! - Plain loose mod folder (`parts/`, `chr/`, `map/`, `msg/`, `regulation.bin`, `.dcx`)
//! - Extra wrapper directory levels (e.g. unpacked zips with nested folders)
//! - ModEngine 2 (`config_*.toml`, `modengine.toml`, `ModEngine-*/`, `launchmod_*.bat`)
//! - `me3` profiles (`*.me3`)
//! - Elden Mod Loader (`mods/*.dll`, `mod_loader_config.ini` `load_delay`)
//! - Plain DLL-only folders
//! - Seamless Co-op launchers (`ersc_launcher.exe`, `ds3sc_launcher.exe`, `nrsc_launcher.exe`)
//! - Container folders holding multiple mods (each becomes a toggleable entry)
//! - The game's own folder: only the mods in its `mod` and `mods` folders

use crate::{
    ModEntry, ModEntryKind, ModSet, SetKind,
    clashes::{REGULATIONS, collect_asset_files, holds_game_files, is_ignored_file},
    config::{default_isolated_save_name, is_save_name},
    regulation::detect_regulation_game,
};
use serde::Deserialize;
use std::{
    fmt, fs,
    path::{Path, PathBuf},
};
use veyveytool_launch::LaunchGame;

/// Why a picked folder or file cannot be used directly as a mod set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnusableReason {
    NotFound(PathBuf),
    /// A `.zip` archive that can be unpacked into veyveytool's data folder.
    ZipArchive(PathBuf),
    /// A folder with this many archives and nothing else for the game.
    SeveralArchives(usize),
    /// A `.rar` or `.7z` archive the player needs to unpack first.
    PackedArchive {
        ext: String,
    },
    /// Contains nothing the game loads.
    NothingUsable,
    /// The folder of a game, without mods in it.
    GameFolder,
    /// Contents clearly belong to another game.
    WrongGame {
        detected: LaunchGame,
        expected: LaunchGame,
    },
    /// Invalid config file (TOML / `.me3`).
    InvalidProfile(String),
}

impl fmt::Display for UnusableReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(p) => write!(f, "Folder does not exist: {}", p.display()),
            Self::ZipArchive(_) => f.write_str("Still packed as .zip, unpack it first"),
            Self::SeveralArchives(count) => {
                write!(f, "{count} packed mods in there: pick one of them")
            }
            Self::PackedArchive { ext } => {
                write!(f, "Still packed as .{ext}, unpack it first")
            }
            Self::NothingUsable => f.write_str("No mod found in there"),
            Self::GameFolder => f.write_str("The game's own folder, without mods in it"),
            Self::WrongGame { detected, expected } => {
                write!(f, "Made for {}, not {}", detected.label(), expected.label())
            }
            Self::InvalidProfile(msg) => write!(f, "Could not read mod profile: {msg}"),
        }
    }
}

/// Result of inspecting a player-picked folder or profile file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredSet {
    pub name: String,
    pub root_dir: PathBuf,
    pub kind: SetKind,
    /// Game inferred from the folder contents, if clear.
    pub detected_game: Option<LaunchGame>,
    pub entries: Vec<ModEntry>,
    /// Suggested isolated savefile name from a `.me3` profile, if specified.
    pub suggested_savefile: Option<String>,
    /// Concise human summary (e.g. `"regulation, 12 models, 1 DLL"`).
    pub summary: String,
}

impl DiscoveredSet {
    /// Convert into a persistent [`ModSet`] for `game`. It gets a save file of
    /// its own, so that a modded character never ends up in the normal save.
    pub fn into_mod_set(self, id: String, game: LaunchGame) -> ModSet {
        let isolated_save = (self.kind == SetKind::Managed).then(|| {
            self.suggested_savefile
                .filter(|name| is_save_name(name))
                .unwrap_or_else(|| default_isolated_save_name(&self.name))
        });
        ModSet {
            id,
            name: self.name,
            game,
            root_dir: self.root_dir,
            source: None,
            kind: self.kind,
            entries: self.entries,
            isolated_save,
            accepted: None,
            summary: self.summary,
        }
    }
}

/// Inspect `path` (folder, `.toml`, `.me3`, `.exe`, `.dll`, or archive) and
/// figure out what mods it contains.
pub fn inspect_path(
    path: &Path,
    expected_game: Option<LaunchGame>,
) -> Result<DiscoveredSet, UnusableReason> {
    if !path.exists() {
        return Err(UnusableReason::NotFound(path.to_path_buf()));
    }

    if path.is_file() {
        return inspect_file(path, expected_game);
    }

    if let Some(game_dir) = game_folder(path) {
        return inspect_game_folder(&game_dir, expected_game);
    }

    // Unwrap up to 4 single-folder wrapper levels (typical unpacked zip layout)
    // as long as the current directory itself doesn't directly contain mod files.
    let root = unwrap_wrapper_dirs(path);
    let display_name = folder_display_name(path, &root);

    // 1. Check for Seamless Co-op launcher first (special online/coop semantics).
    if let Some(sc) = detect_seamless_coop(&root, &display_name) {
        return finalize_game_check(sc, expected_game);
    }

    // 2. A `.me3` profile or a ModEngine 2 config, if what it names is there. The
    //    one that comes with a fresh ModEngine names an empty folder.
    let profile = inspect_profile(&root, &display_name, expected_game);
    if let Some(Ok(found)) = profile {
        return finalize_game_check(found, expected_game);
    }

    // 3. The mod's own folder, with its DLLs.
    let found = if holds_game_files(&root) {
        let mut entries = vec![asset_entry(display_name.clone(), root.clone(), 0)];
        entries.extend(discover_dll_entries(&root, 1));
        entries
    } else {
        // 4. DLLs (Elden Mod Loader's `mods` too) and folders with a mod each.
        let mut entries = discover_child_mods(&root, expected_game)?;
        for mut dll in discover_dll_entries(&root, 0) {
            if !entries.iter().any(|e| e.kind.path() == dll.kind.path()) {
                dll.id = slug_id(&dll.name, entries.len());
                entries.push(dll);
            }
        }
        entries
    };
    if !found.is_empty() {
        return finalize_game_check(managed(display_name, root, found), expected_game);
    }

    // 5. Nothing to use: say why as exactly as possible.
    if let Some(Err(reason)) = profile {
        return Err(reason);
    }
    Err(detect_only_archive_in_dir(&root)
        .or_else(|| detect_only_archive_in_dir(path))
        .unwrap_or(UnusableReason::NothingUsable))
}

fn asset_entry(name: String, path: PathBuf, idx: usize) -> ModEntry {
    ModEntry {
        id: slug_id(&name, idx),
        enabled: !is_put_aside(&name),
        name,
        kind: ModEntryKind::AssetDir { path },
    }
}

/// People keep mods they don't want loaded in a folder called "disabled mods".
fn is_put_aside(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ["disabled", "backup"].iter().any(|w| lower.contains(w))
}

fn managed(name: String, root_dir: PathBuf, entries: Vec<ModEntry>) -> DiscoveredSet {
    let mut games = entries.iter().filter_map(|entry| match &entry.kind {
        ModEntryKind::AssetDir { path } => infer_game_from_dir(path),
        _ => None,
    });
    let detected_game = games
        .next()
        .filter(|first| games.all(|game| game == *first));
    DiscoveredSet {
        name,
        root_dir,
        kind: SetKind::Managed,
        detected_game,
        summary: summarize_entries(&entries),
        entries,
        suggested_savefile: None,
    }
}

/// A `.me3` profile or a ModEngine 2 config in `root`. `None` if there is none;
/// an error if it can't be read or names nothing that exists.
fn inspect_profile(
    root: &Path,
    name: &str,
    expected: Option<LaunchGame>,
) -> Option<Result<DiscoveredSet, UnusableReason>> {
    let usable = |set: DiscoveredSet| {
        let usable = set.entries.iter().any(|entry| match &entry.kind {
            ModEntryKind::AssetDir { path } => holds_game_files(path),
            ModEntryKind::Dll { path, .. } => path.is_file(),
            ModEntryKind::Launcher { .. } => true,
        });
        usable.then_some(set).ok_or(UnusableReason::NothingUsable)
    };
    if let Some(me3) = find_me3_profile(root, expected) {
        return Some(parse_me3_profile(&me3, Some(name.to_owned())).and_then(usable));
    }
    // The configs that come with ModEngine name an empty folder.
    let mut first = None;
    for config in find_modengine_tomls(root, expected) {
        match parse_modengine_toml(&config, root, name).and_then(usable) {
            Ok(set) => return Some(Ok(set)),
            Err(reason) => first = first.or(Some(Err(reason))),
        }
    }
    first
}

const GAME_EXES: &[&str] = &[
    "eldenring.exe",
    "nightreign.exe",
    "darksoulsiii.exe",
    "darksoulsii.exe",
    "darksoulsremastered.exe",
    "darksouls.exe",
    "sekiro.exe",
    "armoredcore6.exe",
];

/// `path` or its `Game` folder, if a game is installed there.
fn game_folder(path: &Path) -> Option<PathBuf> {
    [path.to_path_buf(), path.join("Game")]
        .into_iter()
        .find(|dir| {
            fs::read_dir(dir).is_ok_and(|entries| {
                entries.flatten().any(|e| {
                    let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                    GAME_EXES.contains(&name.as_str())
                })
            })
        })
}

/// The game's folder is full of files that look like a mod: only what mod
/// loaders put there counts.
fn inspect_game_folder(
    dir: &Path,
    expected: Option<LaunchGame>,
) -> Result<DiscoveredSet, UnusableReason> {
    let name = "Game folder mods".to_owned();
    if let Some(Ok(found)) = inspect_profile(dir, &name, expected) {
        return finalize_game_check(found, expected);
    }
    let mut entries = Vec::new();
    for sub in ["mod", "mods"].map(|sub| dir.join(sub)) {
        if holds_game_files(&sub) {
            entries.push(asset_entry(sub_name(&sub), sub, entries.len()));
        } else if sub.is_dir() {
            entries.extend(discover_child_mods(&sub, expected)?);
        }
    }
    let mut dlls = Vec::new();
    collect_dlls_in(&dir.join("mods"), &mut dlls);
    dlls.sort();
    let delay = read_eml_load_delay(dir);
    for path in dlls {
        entries.push(dll_entry(path, delay, entries.len()));
    }
    if !entries.is_empty() {
        return finalize_game_check(managed(name, dir.to_path_buf(), entries), expected);
    }
    match detect_seamless_coop(dir, "") {
        Some(found) => finalize_game_check(found, expected),
        None => Err(UnusableReason::GameFolder),
    }
}

fn sub_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn inspect_file(
    path: &Path,
    expected_game: Option<LaunchGame>,
) -> Result<DiscoveredSet, UnusableReason> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "zip" => Err(UnusableReason::ZipArchive(path.to_path_buf())),
        "rar" | "7z" => Err(UnusableReason::PackedArchive { ext }),
        "me3" => {
            let discovered = parse_me3_profile(path, None)?;
            finalize_game_check(discovered, expected_game)
        }
        "toml" => {
            let parent = path.parent().unwrap_or_else(|| Path::new("."));
            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "ModEngine 2".into());
            let discovered = parse_modengine_toml(path, parent, &name)?;
            finalize_game_check(discovered, expected_game)
        }
        "dll" => {
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "mod.dll".into());
            let root = path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf();
            let entries = vec![ModEntry {
                id: slug_id(&name, 0),
                name: name.clone(),
                enabled: true,
                kind: ModEntryKind::Dll {
                    path: path.to_path_buf(),
                    load_delay_ms: 0,
                    optional: false,
                    init_symbol: None,
                },
            }];
            let summary = summarize_entries(&entries);
            Ok(DiscoveredSet {
                name,
                root_dir: root,
                kind: SetKind::Managed,
                detected_game: None,
                entries,
                suggested_savefile: None,
                summary,
            })
        }
        "exe" => {
            if let Some(sc_game) = seamless_coop_game_for_exe(path) {
                let name = format!("{} Seamless Co-op", sc_game.short());
                let root = path
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .to_path_buf();
                let entries = vec![ModEntry {
                    id: "seamless-coop".into(),
                    name: name.clone(),
                    enabled: true,
                    kind: ModEntryKind::Launcher {
                        exe: path.to_path_buf(),
                        args: Vec::new(),
                    },
                }];
                return finalize_game_check(
                    DiscoveredSet {
                        name,
                        root_dir: root,
                        kind: SetKind::SeamlessCoop,
                        detected_game: Some(sc_game),
                        entries,
                        suggested_savefile: None,
                        summary: "Seamless Co-op launcher".into(),
                    },
                    expected_game,
                );
            }
            Err(UnusableReason::NothingUsable)
        }
        _ => Err(UnusableReason::NothingUsable),
    }
}

fn finalize_game_check(
    discovered: DiscoveredSet,
    expected_game: Option<LaunchGame>,
) -> Result<DiscoveredSet, UnusableReason> {
    if let (Some(detected), Some(expected)) = (discovered.detected_game, expected_game)
        && detected != expected
    {
        return Err(UnusableReason::WrongGame { detected, expected });
    }
    Ok(discovered)
}

/// Descend through single-child wrapper folders (common in unpacked Nexus zips)
/// as long as the current directory doesn't already look like a mod root.
fn unwrap_wrapper_dirs(start: &Path) -> PathBuf {
    let mut current = start.to_path_buf();
    for _ in 0..4 {
        if holds_game_files(&current)
            || find_me3_profile(&current, None).is_some()
            || !find_modengine_tomls(&current, None).is_empty()
            || detect_seamless_coop(&current, "").is_some()
            || !discover_dll_entries(&current, 0).is_empty()
        {
            break;
        }
        let Ok(rd) = fs::read_dir(&current) else {
            break;
        };
        let mut subdirs = Vec::new();
        let mut has_significant_file = false;
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                if !entry
                    .file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case("__macosx")
                {
                    subdirs.push(p);
                }
            } else if !is_ignored_file(&p) {
                has_significant_file = true;
            }
        }
        if !has_significant_file && subdirs.len() == 1 {
            current = subdirs.remove(0);
        } else {
            break;
        }
    }
    current
}

fn folder_display_name(picked: &Path, unwrapped: &Path) -> String {
    unwrapped
        .file_name()
        .filter(|n| {
            !matches!(
                n.to_string_lossy().to_ascii_lowercase().as_str(),
                "mod" | "mods"
            )
        })
        .or_else(|| picked.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Mods".into())
}

fn seamless_coop_game_for_exe(exe: &Path) -> Option<LaunchGame> {
    let name = exe.file_name()?.to_string_lossy().to_ascii_lowercase();
    match name.as_str() {
        "ersc_launcher.exe" => Some(LaunchGame::EldenRing),
        "nrsc_launcher.exe" => Some(LaunchGame::EldenRingNightreign),
        "ds3sc_launcher.exe" => Some(LaunchGame::DarkSouls3),
        "ds1sc_launcher.exe" | "dsrsc_launcher.exe" => Some(LaunchGame::DarkSoulsRemastered),
        "ac6sc_launcher.exe" => Some(LaunchGame::ArmoredCore6),
        _ => None,
    }
}

fn detect_seamless_coop(root: &Path, display_name: &str) -> Option<DiscoveredSet> {
    let rd = fs::read_dir(root).ok()?;
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_file()
            && let Some(game) = seamless_coop_game_for_exe(&path)
        {
            let name = if display_name.is_empty() {
                format!("{} Seamless Co-op", game.short())
            } else {
                display_name.to_owned()
            };
            return Some(DiscoveredSet {
                name: name.clone(),
                root_dir: root.to_path_buf(),
                kind: SetKind::SeamlessCoop,
                detected_game: Some(game),
                entries: vec![ModEntry {
                    id: "seamless-coop".into(),
                    name,
                    enabled: true,
                    kind: ModEntryKind::Launcher {
                        exe: path,
                        args: Vec::new(),
                    },
                }],
                suggested_savefile: None,
                summary: "Seamless Co-op launcher".into(),
            });
        }
    }
    None
}

fn find_me3_profile(root: &Path, expected: Option<LaunchGame>) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("me3")))
        .collect();
    found.sort();
    if let Some(game) = expected
        && let Some(matching) = found.iter().find(|p| infer_game_from_path(p) == Some(game))
    {
        return Some(matching.clone());
    }
    found.into_iter().next()
}

/// The ModEngine 2 configs of `root` and the ModEngine folders in it, the
/// likeliest first.
fn find_modengine_tomls(root: &Path, expected: Option<LaunchGame>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    collect_me2_tomls(root, &mut candidates);
    // Also check one level down for `ModEngine-2.*/config_*.toml`.
    if let Ok(rd) = fs::read_dir(root) {
        for entry in rd.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if p.is_dir() && name.contains("modengine") {
                collect_me2_tomls(&p, &mut candidates);
            }
        }
    }
    candidates.sort_by_cached_key(|path| {
        let game = infer_game_from_path(path);
        let of_another = expected.is_some() && game.is_some() && game != expected;
        let is_named = game == Some(expected.unwrap_or(LaunchGame::EldenRing));
        let is_inside = path.parent() != Some(root);
        (of_another, is_inside, !is_named, path.clone())
    });
    candidates
}

fn collect_me2_tomls(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if lower == "modengine.toml" || (lower.starts_with("config_") && lower.ends_with(".toml")) {
            out.push(p);
        }
    }
}

#[derive(Deserialize, Default)]
struct Me2Config {
    #[serde(default)]
    modengine: Me2Section,
    #[serde(default)]
    extension: Me2Extensions,
}

#[derive(Deserialize, Default)]
struct Me2Section {
    #[serde(default)]
    external_dlls: Vec<String>,
    #[serde(default)]
    external_dll_discovery: bool,
}

#[derive(Deserialize, Default)]
struct Me2Extensions {
    #[serde(default)]
    mod_loader: Me2ModLoader,
}

#[derive(Deserialize, Default)]
struct Me2ModLoader {
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    mods: Vec<Me2Mod>,
}

#[derive(Deserialize)]
struct Me2Mod {
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    name: String,
    path: String,
}

fn default_true() -> bool {
    true
}

fn parse_modengine_toml(
    toml_path: &Path,
    display_root: &Path,
    display_name: &str,
) -> Result<DiscoveredSet, UnusableReason> {
    let raw =
        fs::read_to_string(toml_path).map_err(|e| UnusableReason::InvalidProfile(e.to_string()))?;
    let parsed: Me2Config =
        toml::from_str(&raw).map_err(|e| UnusableReason::InvalidProfile(e.to_string()))?;
    let base_dir = toml_path.parent().unwrap_or(display_root);

    let mut entries = Vec::new();
    let mut detected_game = infer_game_from_path(toml_path);

    if parsed.extension.mod_loader.enabled {
        for m in parsed.extension.mod_loader.mods {
            let resolved = resolve_mod_path(base_dir, display_root, &m.path);
            // "default" is what the config that comes with ModEngine 2 says.
            let name = if m.name.trim().is_empty() || m.name == "default" {
                match sub_name(&resolved) {
                    // Every one of them has its files in `mod`.
                    folder if matches!(folder.as_str(), "mod" | "mods") => sub_name(base_dir),
                    folder => folder,
                }
            } else {
                m.name
            };
            if detected_game.is_none() {
                detected_game = infer_game_from_dir(&resolved);
            }
            let idx = entries.len();
            entries.push(ModEntry {
                id: slug_id(&name, idx),
                name,
                enabled: m.enabled,
                kind: ModEntryKind::AssetDir { path: resolved },
            });
        }
    }

    for dll_str in parsed.modengine.external_dlls {
        let resolved = resolve_mod_path(base_dir, display_root, &dll_str);
        if is_redundant_loader_dll(&resolved) {
            continue;
        }
        let name = resolved
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or(dll_str);
        let idx = entries.len();
        entries.push(ModEntry {
            id: slug_id(&name, idx),
            name,
            enabled: true,
            kind: ModEntryKind::Dll {
                path: resolved,
                load_delay_ms: 0,
                optional: false,
                init_symbol: None,
            },
        });
    }

    if parsed.modengine.external_dll_discovery {
        for mut dll in discover_dll_entries(base_dir, entries.len()) {
            let already = entries.iter().any(|e| e.kind.path() == dll.kind.path());
            if !already {
                dll.id = slug_id(&dll.name, entries.len());
                entries.push(dll);
            }
        }
    }

    if entries.is_empty() {
        return Err(UnusableReason::NothingUsable);
    }

    let summary = summarize_entries(&entries);
    Ok(DiscoveredSet {
        name: display_name.to_owned(),
        root_dir: display_root.to_path_buf(),
        kind: SetKind::Managed,
        detected_game,
        entries,
        suggested_savefile: None,
        summary,
    })
}

#[derive(Deserialize, Default)]
struct Me3Profile {
    #[serde(default)]
    supports: Vec<Me3Support>,
    #[serde(default, alias = "package")]
    packages: Vec<Me3Package>,
    #[serde(default, alias = "native")]
    natives: Vec<Me3Native>,
    #[serde(default)]
    savefile: Option<String>,
}

#[derive(Deserialize)]
struct Me3Support {
    game: String,
}

#[derive(Deserialize)]
struct Me3Package {
    #[serde(default)]
    id: String,
    #[serde(default, alias = "source")]
    path: String,
    #[serde(default = "default_true")]
    enabled: bool,
}

#[derive(Deserialize)]
struct Me3Native {
    path: String,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    optional: bool,
    #[serde(default)]
    initializer: Option<Me3Initializer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Me3Initializer {
    Delay { ms: u64 },
    Function(String),
}

fn parse_me3_profile(
    me3_path: &Path,
    override_name: Option<String>,
) -> Result<DiscoveredSet, UnusableReason> {
    let raw =
        fs::read_to_string(me3_path).map_err(|e| UnusableReason::InvalidProfile(e.to_string()))?;
    let parsed: Me3Profile =
        toml::from_str(&raw).map_err(|e| UnusableReason::InvalidProfile(e.to_string()))?;
    let base_dir = me3_path.parent().unwrap_or_else(|| Path::new("."));
    let name = override_name.unwrap_or_else(|| {
        me3_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "me3 profile".into())
    });

    let detected_game = parsed
        .supports
        .iter()
        .find_map(|s| parse_me3_game(&s.game))
        .or_else(|| infer_game_from_path(me3_path));

    let mut entries = Vec::new();
    for pkg in parsed.packages {
        if pkg.path.trim().is_empty() {
            continue;
        }
        let resolved = resolve_mod_path(base_dir, base_dir, &pkg.path);
        let entry_name = if pkg.id.trim().is_empty() {
            resolved
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "package".into())
        } else {
            pkg.id
        };
        let idx = entries.len();
        entries.push(ModEntry {
            id: slug_id(&entry_name, idx),
            name: entry_name,
            enabled: pkg.enabled,
            kind: ModEntryKind::AssetDir { path: resolved },
        });
    }

    // The last package wins in me3, the first entry here.
    entries.reverse();

    for native in parsed.natives {
        let resolved = resolve_mod_path(base_dir, base_dir, &native.path);
        if is_redundant_loader_dll(&resolved) {
            continue;
        }
        let (load_delay_ms, init_symbol) = match native.initializer {
            Some(Me3Initializer::Delay { ms }) => (ms, None),
            Some(Me3Initializer::Function(sym)) => (0, Some(sym)),
            None => (0, None),
        };
        let entry_name = resolved
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or(native.path);
        let idx = entries.len();
        entries.push(ModEntry {
            id: slug_id(&entry_name, idx),
            name: entry_name,
            enabled: native.enabled,
            kind: ModEntryKind::Dll {
                path: resolved,
                load_delay_ms,
                optional: native.optional,
                init_symbol,
            },
        });
    }

    if entries.is_empty() {
        return Err(UnusableReason::NothingUsable);
    }

    let summary = summarize_entries(&entries);
    Ok(DiscoveredSet {
        name,
        root_dir: base_dir.to_path_buf(),
        kind: SetKind::Managed,
        detected_game,
        entries,
        suggested_savefile: parsed.savefile,
        summary,
    })
}

fn parse_me3_game(raw: &str) -> Option<LaunchGame> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "eldenring" | "er" | "elden-ring" => Some(LaunchGame::EldenRing),
        "nightreign" | "nr" | "eldenring-nightreign" => Some(LaunchGame::EldenRingNightreign),
        "darksouls3" | "ds3" => Some(LaunchGame::DarkSouls3),
        "sekiro" | "sdt" => Some(LaunchGame::Sekiro),
        "armoredcore6" | "ac6" => Some(LaunchGame::ArmoredCore6),
        _ => LaunchGame::parse(raw),
    }
}

/// Resolve a relative (possibly Windows backslash) path from a TOML / `.me3`
/// profile against `base_dir`, falling back to `display_root`.
fn resolve_mod_path(base_dir: &Path, display_root: &Path, raw: &str) -> PathBuf {
    let cleaned = raw.trim().replace('\\', "/");
    let candidate = Path::new(&cleaned);
    if candidate.is_absolute() || cleaned.as_bytes().get(1) == Some(&b':') {
        return PathBuf::from(raw.trim());
    }
    let from_base = base_dir.join(candidate);
    if from_base.exists() {
        return from_base;
    }
    let from_root = display_root.join(candidate);
    if from_root.exists() {
        return from_root;
    }
    from_base
}

/// Discover DLL mods either in `dir/mods/*.dll` (Elden Mod Loader layout, with
/// `load_delay` from `mod_loader_config.ini`) or directly in `dir/*.dll`.
fn discover_dll_entries(dir: &Path, start_idx: usize) -> Vec<ModEntry> {
    let delay_ms = read_eml_load_delay(dir);
    let mut dll_paths = Vec::new();
    let mods_sub = dir.join("mods");
    if mods_sub.is_dir() {
        collect_dlls_in(&mods_sub, &mut dll_paths);
    }
    collect_dlls_in(dir, &mut dll_paths);
    dll_paths.sort();
    dll_paths.dedup();

    dll_paths
        .into_iter()
        .enumerate()
        .map(|(i, path)| dll_entry(path, delay_ms, start_idx + i))
        .collect()
}

fn dll_entry(path: PathBuf, load_delay_ms: u64, idx: usize) -> ModEntry {
    let name = sub_name(&path);
    ModEntry {
        id: slug_id(&name, idx),
        name,
        enabled: true,
        kind: ModEntryKind::Dll {
            path,
            load_delay_ms,
            optional: false,
            init_symbol: None,
        },
    }
}

fn collect_dlls_in(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_file()
            && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll"))
            && !is_redundant_loader_dll(&p)
        {
            out.push(p);
        }
    }
}

/// DLLs that are themselves mod loaders, belong to the game, or are Seamless
/// Co-op, which only its own launcher starts: never loaded as a mod.
fn is_redundant_loader_dll(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("fmod") || lower.starts_with("bink") || lower.contains("seamless_coop") {
        return true;
    }
    matches!(
        lower.as_str(),
        "ersc.dll"
            | "nrsc.dll"
            | "ds3sc.dll"
            | "dsrsc.dll"
            | "ac6sc.dll"
            | "xinput1_3.dll"
            | "dinput8.dll"
            | "modengine2.dll"
            // What ModEngine 2 needs beside it.
            | "lua.dll"
            | "me3_mod_host.dll"
            | "scylla_hide.dll"
            | "oo2core_6_win64.dll"
            | "amd_ags_x64.dll"
            | "eossdk-win64-shipping.dll"
            | "steam_api64.dll"
    )
}

/// Read `load_delay` (milliseconds) from Elden Mod Loader's `mod_loader_config.ini`.
fn read_eml_load_delay(dir: &Path) -> u64 {
    let ini = dir.join("mod_loader_config.ini");
    let Ok(text) = fs::read_to_string(&ini) else {
        return 0;
    };
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=')
            && k.trim().eq_ignore_ascii_case("load_delay")
            && let Ok(ms) = v.trim().parse::<u64>()
        {
            return ms;
        }
    }
    0
}

/// Most mods offered from one folder, and most folders looked at for them.
const MAX_CHILD_MODS: usize = 64;
const MAX_CHILD_DIRS: usize = 2_000;

/// Find the mods in the folders inside `dir`: loose files, DLLs, and one level
/// of folders with several variants of a mod. Mods of another game than
/// `expected` are left out; if there are only such, the error names the game.
fn discover_child_mods(
    dir: &Path,
    expected: Option<LaunchGame>,
) -> Result<Vec<ModEntry>, UnusableReason> {
    let mut found = Vec::new();
    let mut looked = 0;
    let top = Below {
        prefix: "",
        depth: 0,
        with_dlls: true,
    };
    collect_child_mods(dir, top, &mut looked, &mut found);
    let Some(expected) = expected else {
        return Ok(found);
    };
    let mut other = None;
    found.retain(|entry| {
        let ModEntryKind::AssetDir { path } = &entry.kind else {
            return true;
        };
        let game = infer_game_from_dir(path).filter(|game| *game != expected);
        other = other.or(game);
        game.is_none()
    });
    match other {
        Some(detected) if found.is_empty() => Err(UnusableReason::WrongGame { detected, expected }),
        _ => Ok(found),
    }
}

/// Where in the picked folder a search is.
struct Below<'a> {
    prefix: &'a str,
    depth: usize,
    with_dlls: bool,
}

fn is_loader_folder(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("modengine") || lower.contains("mod engine") || lower.starts_with("me3")
}

fn collect_child_mods(dir: &Path, below: Below<'_>, looked: &mut usize, found: &mut Vec<ModEntry>) {
    let Below {
        prefix,
        depth,
        with_dlls,
    } = below;
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut subs: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    subs.sort();
    for sub in subs {
        *looked += 1;
        if found.len() >= MAX_CHILD_MODS || *looked > MAX_CHILD_DIRS {
            return;
        }
        let name = sub_name(&sub);
        let lower = name.to_ascii_lowercase();
        if lower == "__macosx" || lower.starts_with('.') {
            continue;
        }
        let is_loader = is_loader_folder(&name);
        let full = if prefix.is_empty() || prefix.eq_ignore_ascii_case("mods") {
            name
        } else {
            format!("{prefix} / {name}")
        };
        let unwrapped = unwrap_wrapper_dirs(&sub);
        let loose = holds_game_files(&unwrapped);
        if loose {
            found.push(asset_entry(full.clone(), unwrapped.clone(), found.len()));
        }
        // The folders of a mod loader have DLLs of their own, and those in
        // `mods` are for `discover_dll_entries`.
        let mut dlls = Vec::new();
        if with_dlls && !is_loader && (depth > 0 || lower != "mods") {
            collect_dlls_in(&unwrapped, &mut dlls);
        }
        dlls.sort();
        for path in &dlls {
            let mut entry = dll_entry(path.clone(), 0, found.len());
            entry.enabled = !is_put_aside(&full);
            found.push(entry);
        }
        if !loose && dlls.is_empty() && depth < 2 {
            let below = Below {
                prefix: if is_loader { "" } else { &full },
                depth: depth + 1,
                with_dlls: with_dlls && !is_loader,
            };
            collect_child_mods(&unwrapped, below, looked, found);
        }
    }
}

fn detect_only_archive_in_dir(dir: &Path) -> Option<UnusableReason> {
    let rd = fs::read_dir(dir).ok()?;
    let mut found_zip = None;
    let mut found_packed = None;
    let mut count = 0;
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        match ext.as_str() {
            "zip" => found_zip = Some(p),
            "rar" | "7z" => found_packed = Some(ext),
            _ => continue,
        }
        count += 1;
    }
    if count > 1 {
        return Some(UnusableReason::SeveralArchives(count));
    }
    if let Some(zip) = found_zip {
        return Some(UnusableReason::ZipArchive(zip));
    }
    found_packed.map(|ext| UnusableReason::PackedArchive { ext })
}

fn infer_game_from_path(path: &Path) -> Option<LaunchGame> {
    let name = path.file_name()?.to_string_lossy();
    infer_game_from_name(&name)
}

/// The game a profile is named after, by whole words: "mods2" isn't DS2.
pub(crate) fn infer_game_from_name(name: &str) -> Option<LaunchGame> {
    let lower = name.to_ascii_lowercase().replace("elden ring", "eldenring");
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find_map(|word| match word {
            "nightreign" => Some(LaunchGame::EldenRingNightreign),
            "eldenring" => Some(LaunchGame::EldenRing),
            "darksouls3" | "ds3" => Some(LaunchGame::DarkSouls3),
            "sekiro" => Some(LaunchGame::Sekiro),
            "armoredcore6" | "ac6" => Some(LaunchGame::ArmoredCore6),
            "darksouls2" | "ds2" => Some(LaunchGame::DarkSouls2Scholar),
            "darksoulsremastered" | "dsr" => Some(LaunchGame::DarkSoulsRemastered),
            _ => None,
        })
}

/// The game the files in `dir` can only be for.
fn infer_game_from_dir(dir: &Path) -> Option<LaunchGame> {
    let names: Vec<_> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| {
            (
                e.file_name().to_string_lossy().to_ascii_lowercase(),
                e.path(),
            )
        })
        .collect();
    for (name, path) in &names {
        if name == "enc_regulation.bnd.dcx" {
            return Some(LaunchGame::DarkSouls2Scholar);
        }
        if REGULATIONS.contains(&name.as_str())
            && let Some(game) = detect_regulation_game(path)
        {
            return Some(game);
        }
    }
    // Only Elden Ring has an open world, in the maps m60 and m61.
    let (_, map) = names.iter().find(|(name, _)| name == "map")?;
    let mut tiles = fs::read_dir(map).ok()?.flatten();
    tiles
        .any(|e| {
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            name.starts_with("m60") || name.starts_with("m61")
        })
        .then_some(LaunchGame::EldenRing)
}

/// Build a concise player-facing summary of what was found
/// (e.g. `"regulation, 12 models, 1 DLL"`).
pub fn summarize_entries(entries: &[ModEntry]) -> String {
    let mut has_reg = false;
    let mut model_files = 0usize;
    let mut other_assets = 0usize;
    let mut dlls = 0usize;
    let mut asset_dirs = 0usize;

    for entry in entries {
        match &entry.kind {
            ModEntryKind::AssetDir { path } => {
                asset_dirs += 1;
                for (rel, _) in collect_asset_files(path) {
                    if REGULATIONS.contains(&rel.as_str()) {
                        has_reg = true;
                    } else if rel.starts_with("parts/")
                        || rel.starts_with("chr/")
                        || rel.starts_with("asset/")
                        || rel.ends_with(".partsbnd.dcx")
                        || rel.ends_with(".chrbnd.dcx")
                    {
                        model_files += 1;
                    } else {
                        other_assets += 1;
                    }
                }
            }
            ModEntryKind::Dll { .. } => dlls += 1,
            ModEntryKind::Launcher { .. } => return "Standalone launcher".into(),
        }
    }

    let mut parts = Vec::new();
    if asset_dirs > 1 {
        parts.push(format!("{asset_dirs} mods"));
    }
    if has_reg {
        parts.push("regulation".into());
    }
    if model_files > 0 {
        parts.push(plural(model_files, "model", "models"));
    }
    if other_assets > 0 {
        parts.push(plural(other_assets, "file", "files"));
    }
    if dlls > 0 {
        parts.push(plural(dlls, "DLL", "DLLs"));
    }
    if parts.is_empty() {
        "Empty".into()
    } else {
        parts.join(", ")
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

fn slug_id(name: &str, idx: usize) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let clean = clean.trim_matches('-');
    if clean.is_empty() {
        format!("entry-{idx}")
    } else {
        format!("{clean}-{idx}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_plain_loose_folder_and_summarizes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("MyArmorMod");
        fs::create_dir_all(dir.join("parts")).unwrap();
        fs::write(dir.join("regulation.bin"), b"fake").unwrap();
        fs::write(dir.join("parts/am_m_1100.partsbnd.dcx"), b"1").unwrap();
        fs::write(dir.join("parts/am_m_1101.partsbnd.dcx"), b"2").unwrap();
        fs::write(dir.join("project.json"), b"{}").unwrap();
        fs::write(dir.join("params.csv"), b"x").unwrap();

        let set = inspect_path(&dir, Some(LaunchGame::EldenRing)).unwrap();
        assert_eq!(set.kind, SetKind::Managed);
        assert_eq!(set.entries.len(), 1);
        assert_eq!(set.summary, "regulation, 2 models");
    }

    #[test]
    fn unwraps_extra_nested_zip_wrapper_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let outer = tmp.path().join("CoolMod-1.0");
        let inner = outer.join("CoolMod").join("chr");
        fs::create_dir_all(&inner).unwrap();
        fs::write(inner.join("c0000.chrbnd.dcx"), b"chr").unwrap();

        let set = inspect_path(&outer, Some(LaunchGame::EldenRing)).unwrap();
        assert_eq!(set.entries.len(), 1);
        assert_eq!(set.root_dir, outer.join("CoolMod"));
        assert_eq!(set.summary, "1 model");
    }

    #[test]
    fn recognizes_regulation_only_and_dcx_only_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let reg_dir = tmp.path().join("RegOnly");
        fs::create_dir_all(&reg_dir).unwrap();
        fs::write(reg_dir.join("regulation.bin"), b"reg").unwrap();
        let s1 = inspect_path(&reg_dir, Some(LaunchGame::EldenRing)).unwrap();
        assert_eq!(s1.summary, "regulation");

        let dcx_dir = tmp.path().join("DcxOnly");
        fs::create_dir_all(&dcx_dir).unwrap();
        fs::write(dcx_dir.join("item.msgbnd.dcx"), b"dcx").unwrap();
        let s2 = inspect_path(&dcx_dir, Some(LaunchGame::EldenRing)).unwrap();
        assert_eq!(s2.summary, "1 file");
    }

    #[test]
    fn recognizes_modengine2_toml_order_and_external_dlls() {
        let tmp = tempfile::tempdir().unwrap();
        let me2 = tmp.path().join("ModEngine-2.1.0.0-win64");
        fs::create_dir_all(me2.join("mod_a/parts")).unwrap();
        fs::create_dir_all(me2.join("mod_b/msg")).unwrap();
        fs::write(me2.join("mod_a/parts/a.partsbnd.dcx"), b"a").unwrap();
        fs::write(me2.join("mod_b/msg/b.msgbnd.dcx"), b"b").unwrap();
        fs::write(me2.join("custom.dll"), b"dll").unwrap();
        fs::write(
            me2.join("config_eldenring.toml"),
            r#"
[modengine]
external_dlls = ["custom.dll"]
[extension.mod_loader]
enabled = true
mods = [
    { enabled = true, name = "First", path = "mod_a" },
    { enabled = false, name = "Second", path = "mod_b" },
]
"#,
        )
        .unwrap();

        let set = inspect_path(&me2, Some(LaunchGame::EldenRing)).unwrap();
        assert_eq!(set.detected_game, Some(LaunchGame::EldenRing));
        assert_eq!(set.entries.len(), 3);
        assert_eq!(set.entries[0].name, "First");
        assert!(set.entries[0].enabled);
        assert_eq!(set.entries[1].name, "Second");
        assert!(!set.entries[1].enabled);
        assert_eq!(set.entries[2].name, "custom.dll");
    }

    #[test]
    fn recognizes_me3_profile_with_delay_and_savefile() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("er-mods/parts")).unwrap();
        fs::write(tmp.path().join("er-mods/parts/x.partsbnd.dcx"), b"x").unwrap();
        fs::write(tmp.path().join("hook.dll"), b"dll").unwrap();
        let profile = tmp.path().join("my-er.me3");
        fs::write(
            &profile,
            r#"
profileVersion = "v1"
savefile = "my-modded.sl2"
[[supports]]
game = "eldenring"
[[packages]]
id = "my-pack"
path = "er-mods"
[[natives]]
path = "hook.dll"
initializer = { delay = { ms = 2500 } }
"#,
        )
        .unwrap();

        let set = inspect_path(tmp.path(), Some(LaunchGame::EldenRing)).unwrap();
        assert_eq!(set.detected_game, Some(LaunchGame::EldenRing));
        assert_eq!(set.suggested_savefile.as_deref(), Some("my-modded.sl2"));
        assert_eq!(set.entries.len(), 2);
        assert!(matches!(
            set.entries[1].kind,
            ModEntryKind::Dll {
                load_delay_ms: 2500,
                ..
            }
        ));
    }

    #[test]
    fn recognizes_elden_mod_loader_dlls_and_delay_skipping_proxies() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("mods")).unwrap();
        fs::write(tmp.path().join("dinput8.dll"), b"proxy").unwrap();
        fs::write(tmp.path().join("mods/modengine2.dll"), b"me2").unwrap();
        fs::write(tmp.path().join("mods/unlock_fps.dll"), b"fps").unwrap();
        fs::write(
            tmp.path().join("mod_loader_config.ini"),
            "load_delay = 5000\n",
        )
        .unwrap();

        let set = inspect_path(tmp.path(), Some(LaunchGame::EldenRing)).unwrap();
        assert_eq!(set.entries.len(), 1);
        assert_eq!(set.entries[0].name, "unlock_fps.dll");
        assert!(matches!(
            set.entries[0].kind,
            ModEntryKind::Dll {
                load_delay_ms: 5000,
                ..
            }
        ));
    }

    #[test]
    fn recognizes_multi_mod_folder() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("Alpha/parts")).unwrap();
        fs::write(tmp.path().join("Alpha/parts/a.partsbnd.dcx"), b"a").unwrap();
        fs::create_dir_all(tmp.path().join("Beta/event")).unwrap();
        fs::write(tmp.path().join("Beta/event/e.emevd.dcx"), b"e").unwrap();

        let set = inspect_path(tmp.path(), Some(LaunchGame::EldenRing)).unwrap();
        assert_eq!(set.entries.len(), 2);
        assert_eq!(set.entries[0].name, "Alpha");
        assert_eq!(set.entries[1].name, "Beta");
        assert!(set.summary.contains("2 mods"));
    }

    #[test]
    fn recognizes_seamless_coop_and_rejects_wrong_game() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("ersc_launcher.exe"), b"exe").unwrap();

        let set = inspect_path(tmp.path(), Some(LaunchGame::EldenRing)).unwrap();
        assert_eq!(set.kind, SetKind::SeamlessCoop);
        assert_eq!(set.detected_game, Some(LaunchGame::EldenRing));

        let err = inspect_path(tmp.path(), Some(LaunchGame::DarkSouls3)).unwrap_err();
        assert_eq!(
            err,
            UnusableReason::WrongGame {
                detected: LaunchGame::EldenRing,
                expected: LaunchGame::DarkSouls3,
            }
        );
    }

    #[test]
    fn reports_clear_errors_for_unusable_and_packed_archives() {
        let tmp = tempfile::tempdir().unwrap();
        let empty = tmp.path().join("empty");
        fs::create_dir_all(&empty).unwrap();
        fs::write(empty.join("README.txt"), b"hi").unwrap();
        assert_eq!(
            inspect_path(&empty, Some(LaunchGame::EldenRing)).unwrap_err(),
            UnusableReason::NothingUsable
        );

        let seven_z = tmp.path().join("cool.7z");
        fs::write(&seven_z, b"7z").unwrap();
        assert_eq!(
            inspect_path(&seven_z, Some(LaunchGame::EldenRing)).unwrap_err(),
            UnusableReason::PackedArchive { ext: "7z".into() }
        );

        let zip = tmp.path().join("cool.zip");
        fs::write(&zip, b"PK").unwrap();
        assert!(matches!(
            inspect_path(&zip, Some(LaunchGame::EldenRing)).unwrap_err(),
            UnusableReason::ZipArchive(_)
        ));

        // Which of several is wanted, only the player knows.
        assert_eq!(
            inspect_path(tmp.path(), Some(LaunchGame::EldenRing)).unwrap_err(),
            UnusableReason::SeveralArchives(2)
        );
    }

    /// Makes files (`a/b.txt`), each with its name as content.
    fn tree(files: &[&str]) -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        for file in files {
            let path = tmp.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file).unwrap();
        }
        tmp
    }

    fn found(dir: &Path) -> Vec<(String, bool)> {
        let set = inspect_path(dir, Some(LaunchGame::EldenRing)).unwrap();
        let entries = set.entries.into_iter();
        entries.map(|entry| (entry.name, entry.enabled)).collect()
    }

    fn on(names: &[&str]) -> Vec<(String, bool)> {
        names
            .iter()
            .map(|name| ((*name).to_owned(), true))
            .collect()
    }

    #[test]
    fn finds_mods_in_whatever_folder_is_picked() {
        // Next to a readme, pictures and a program that made the mod.
        let dir = tree(&[
            "Pack/parts/a.partsbnd.dcx",
            "Pack/tool/run.exe",
            "readme.html",
        ]);
        assert_eq!(found(dir.path()), on(&["Pack"]));

        // Folders called `mod` and `mods`, a part of ModEngine, and what
        // somebody put aside.
        let dir = tree(&[
            "mod/regulation.bin",
            "mods/lua.dll",
            "mods/own.dll",
            "disabled mods/parts/b.partsbnd.dcx",
            "modengine2/bin/lib.dll",
            "modengine2/assets/icon.png",
        ]);
        let mut wanted = on(&["disabled mods", "mod", "own.dll"]);
        wanted[0].1 = false;
        assert_eq!(found(dir.path()), wanted);

        // Several mods inside `mods`, one of them with variants, one a DLL.
        let dir = tree(&[
            "readme.txt",
            "extra/notes.doc",
            "mods/A/chr/c0000.anibnd.dcx",
            "mods/B/Red/parts/r.partsbnd.dcx",
            "mods/B/Blue/parts/r.partsbnd.dcx",
            "mods/C/c.dll",
        ]);
        assert_eq!(
            found(dir.path()),
            on(&["A", "B / Blue", "B / Red", "c.dll"])
        );

        // Only DLLs, without the loaders and what belongs to the game.
        let dir = tree(&[
            "a.dll",
            "b.dll",
            "dinput8.dll",
            "steam_api64.dll",
            "ersc.dll",
        ]);
        assert_eq!(found(dir.path()), on(&["a.dll", "b.dll"]));
    }

    #[test]
    fn takes_the_mods_of_a_game_folder_but_not_the_game() {
        let game = [
            "eldenring.exe",
            "regulation.bin",
            "sd/a.bnk",
            "bink2w64.dll",
        ];
        let dir = tree(&game);
        let reason = inspect_path(dir.path(), Some(LaunchGame::EldenRing)).unwrap_err();
        assert_eq!(reason, UnusableReason::GameFolder);

        let mods = ["mod/parts/a.partsbnd.dcx", "mods/x.dll", "own.dll"];
        let with_mods = [&game[..], &mods[..]].concat();
        let dir = tree(&with_mods);
        assert_eq!(found(dir.path()), on(&["mod", "x.dll"]));

        // Picked one folder too high.
        let inside: Vec<_> = with_mods
            .iter()
            .map(|file| format!("Game/{file}"))
            .collect();
        let dir = tree(&inside.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(found(dir.path()), on(&["mod", "x.dll"]));
    }

    #[test]
    fn the_config_beside_the_game_wins_over_a_fresh_mod_engine() {
        let dir = tree(&[
            "eldenring.exe",
            "dinput8.dll",
            "own.dll",
            "mod/parts/a.partsbnd.dcx",
            "mods/lua.dll",
            "mods/modengine2.dll",
            "ModEngine-2.1/mod/README.txt",
        ]);
        let config = "[extension.mod_loader]\nmods = [{ name = 'Mine', path = 'mod' }]\n";
        let fresh = dir.path().join("ModEngine-2.1/config_eldenring.toml");
        fs::write(fresh, config).unwrap();
        let used = format!("modengine.external_dlls = ['own.dll']\n{config}");
        fs::write(dir.path().join("modengine.toml"), used).unwrap();
        assert_eq!(found(dir.path()), on(&["Mine", "own.dll"]));

        // Without a config, what the loader needs is no mod either.
        fs::remove_file(dir.path().join("modengine.toml")).unwrap();
        assert_eq!(found(dir.path()), on(&["mod"]));
    }

    #[test]
    fn looks_further_when_a_fresh_mod_engine_names_an_empty_folder() {
        let dir = tree(&[
            "ModEngine-2.1/mod/README.txt",
            "ModEngine-2.1/Mine/msg/a.msgbnd.dcx",
        ]);
        let config = "[extension.mod_loader]\nmods = [{ name = 'default', path = 'mod' }]";
        fs::write(
            dir.path().join("ModEngine-2.1/config_eldenring.toml"),
            config,
        )
        .unwrap();
        assert_eq!(found(dir.path()), on(&["Mine"]));

        fs::remove_dir_all(dir.path().join("ModEngine-2.1/Mine")).unwrap();
        let reason = inspect_path(dir.path(), Some(LaunchGame::EldenRing)).unwrap_err();
        assert_eq!(reason, UnusableReason::NothingUsable);

        // Made for Elden Ring, but another game is picked.
        let file = dir.path().join("ModEngine-2.1/mod/regulation.bin");
        fs::write(file, "x").unwrap();
        let reason = inspect_path(dir.path(), Some(LaunchGame::DarkSoulsRemastered)).unwrap_err();
        assert!(matches!(reason, UnusableReason::WrongGame { .. }));
        assert_eq!(
            reason.to_string(),
            "Made for Elden Ring, not Dark Souls Remastered"
        );
    }

    #[test]
    fn upper_entry_is_the_one_that_wins_in_me3() {
        let dir = tree(&["a/regulation.bin", "b/regulation.bin"]);
        let profile = "[[packages]]\nid = 'a'\npath = 'a'\n[[packages]]\nid = 'b'\npath = 'b'";
        fs::write(dir.path().join("x.me3"), profile).unwrap();
        assert_eq!(found(dir.path()), on(&["b", "a"]));
    }

    #[test]
    fn folders_that_only_look_like_a_mod_are_none() {
        for files in [
            &["sound/song.mp3", "menu/lunch.pdf"][..],
            &["mods2/notes.txt"],
            &["parts/readme.txt", "map/map.png"],
        ] {
            let dir = tree(files);
            let reason = inspect_path(dir.path(), Some(LaunchGame::EldenRing)).unwrap_err();
            assert_eq!(reason, UnusableReason::NothingUsable, "{files:?}");
        }
        // The name of a folder says nothing about the game.
        let dir = tree(&["mods2/parts/a.partsbnd.dcx"]);
        assert_eq!(infer_game_from_name("mods2"), None);
        assert_eq!(found(dir.path()), on(&["mods2"]));
    }

    #[test]
    fn a_save_name_from_a_profile_stays_in_the_save_folder() {
        let dir = tree(&["a/regulation.bin"]);
        for (name, wanted) in [
            ("mine.sl2", "mine.sl2"),
            ("..\\\\..\\\\ER0000.sl2", "vt-pack.sl2"),
            ("C:/x.sl2", "vt-pack.sl2"),
            ("notes.txt", "vt-pack.sl2"),
        ] {
            let profile = format!("savefile = \"{name}\"\n[[packages]]\npath = 'a'");
            fs::write(dir.path().join("pack.me3"), profile).unwrap();
            let set = inspect_path(&dir.path().join("pack.me3"), None).unwrap();
            let set = set.into_mod_set("x".into(), LaunchGame::EldenRing);
            assert_eq!(set.isolated_save.as_deref(), Some(wanted));
        }
    }
}
