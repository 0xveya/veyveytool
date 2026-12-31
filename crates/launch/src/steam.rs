//! Read-only Steam discovery: libraries, installed games, Proton versions,
//! Steam Linux Runtimes, per-game `CompatToolMapping`, and existing
//! `LaunchOptions`. Never modifies any Steam file.

use crate::{LaunchGame, SteamLaunchOptions, vdf};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// A discovered Steam installation of one of the known games.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredGame {
    pub game: LaunchGame,
    /// Root Steam client folder (e.g. `~/.local/share/Steam`).
    pub steam_root: PathBuf,
    /// Steam library containing this game (may equal `steam_root`).
    pub library: PathBuf,
    /// Steam install directory (`steamapps/common/<installdir>`).
    pub install_dir: PathBuf,
    /// Full path to the main game executable (`eldenring.exe`, …).
    pub exe_path: PathBuf,
    /// Full path to the EAC launcher (`start_protected_game.exe`) if present.
    pub eac_exe_path: Option<PathBuf>,
    /// Proton prefix root (`<library>/steamapps/compatdata/<appid>`).
    pub compat_data: PathBuf,
    /// Steam shader cache dir (`<library>/steamapps/shadercache/<appid>`).
    pub shader_cache: Option<PathBuf>,
    /// Existing Steam launch options read from `localconfig.vdf`, if any.
    pub steam_launch_options: Option<SteamLaunchOptions>,
    /// Steam's configured compat tool id for this appid (from `config.vdf`).
    pub steam_proton_id: Option<String>,
    /// Local cover image cached by Steam (`appcache/librarycache`), if present.
    pub cover_art: Option<PathBuf>,
}

/// An installed Proton or compatible Wine layer (Linux).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtonTool {
    /// Internal Steam tool id (e.g. `proton_experimental`, `proton_9`, `GE-Proton11-6-x86_64`).
    pub id: String,
    /// Human-readable label shown in the UI.
    pub display_name: String,
    /// Directory containing the `proton` executable script.
    pub root: PathBuf,
    /// Executable command path (typically `<root>/proton`).
    pub proton_bin: PathBuf,
    /// Required Steam Linux Runtime appid from `toolmanifest.vdf`, if any.
    pub require_tool_appid: Option<u32>,
    /// Whether this came from `compatibilitytools.d` (custom) vs `steamapps/common`.
    pub is_custom: bool,
}

/// A discovered Steam Linux Runtime container (e.g. sniper, 4.0, soldier).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SteamRuntime {
    pub appid: u32,
    pub name: String,
    pub root: PathBuf,
    /// Entry-point binary (typically `<root>/_v2-entry-point`).
    pub entry_point: PathBuf,
    /// Raw commandline template from `toolmanifest.vdf`.
    pub commandline: String,
}

/// Everything discovered from local Steam installations.
#[derive(Clone, Debug, Default)]
pub struct SteamDiscovery {
    /// Primary Steam root directory (if Steam is installed).
    pub steam_root: Option<PathBuf>,
    /// All Steam library roots discovered from `libraryfolders.vdf`.
    pub libraries: Vec<PathBuf>,
    /// Installed games keyed by `LaunchGame`.
    pub games: BTreeMap<LaunchGame, DiscoveredGame>,
    /// Installed Proton versions, newest/preferred first.
    pub protons: Vec<ProtonTool>,
    /// Installed Steam Linux Runtimes keyed by appid.
    pub runtimes: BTreeMap<u32, SteamRuntime>,
    /// Global default compat tool id from `config.vdf` (`CompatToolMapping["0"]`).
    pub default_proton_id: Option<String>,
    /// Path to Steam's `reaper` helper binary on Linux, if present.
    pub reaper: Option<PathBuf>,
}

impl SteamDiscovery {
    /// Whether Steam is in offline mode, for the account used last. Read anew
    /// each time, as the player can change it at any moment.
    pub fn is_offline(&self) -> bool {
        let Some(root) = &self.steam_root else {
            return false;
        };
        let Ok(text) = std::fs::read_to_string(root.join("config/loginusers.vdf")) else {
            return false;
        };
        let doc = vdf::parse(&text);
        let users = doc.get("users").and_then(vdf::Value::as_table);
        let last = users.unwrap_or_default().iter().max_by_key(|(_, user)| {
            let time = user.get("timestamp").and_then(vdf::Value::as_str);
            time.and_then(|time| time.parse::<u64>().ok())
        });
        last.and_then(|(_, user)| user.get("WantsOfflineMode")?.as_str()) == Some("1")
    }

    /// Resolve which Proton version to use for `game`, given an optional
    /// user-selected tool id. Returns `None` if no Proton is installed or if an
    /// explicit choice is missing.
    pub fn resolve_proton(&self, game: LaunchGame, chosen: Option<&str>) -> Option<&ProtonTool> {
        if let Some(id) = chosen {
            return self.find_proton(id);
        }
        if let Some(steam_id) = self
            .games
            .get(&game)
            .and_then(|g| g.steam_proton_id.as_deref())
            && let Some(tool) = self.find_proton(steam_id)
        {
            return Some(tool);
        }
        if let Some(default_id) = self.default_proton_id.as_deref()
            && let Some(tool) = self.find_proton(default_id)
        {
            return Some(tool);
        }
        self.protons.first()
    }

    /// Look up a Proton tool by internal id or display name (case-insensitive).
    pub fn find_proton(&self, id: &str) -> Option<&ProtonTool> {
        self.protons
            .iter()
            .find(|p| p.id.eq_ignore_ascii_case(id) || p.display_name.eq_ignore_ascii_case(id))
    }

    /// Look up the Steam Linux Runtime required by `proton`.
    pub fn runtime_for(&self, proton: &ProtonTool) -> Option<&SteamRuntime> {
        let appid = proton.require_tool_appid?;
        self.runtimes.get(&appid)
    }
}

/// Discover Steam libraries, installed games, Proton versions, and runtimes.
pub fn discover_steam() -> SteamDiscovery {
    discover_steam_from(default_steam_roots())
}

/// Discover Steam state from explicit Steam root candidates (deterministic for tests).
pub fn discover_steam_from(roots: Vec<PathBuf>) -> SteamDiscovery {
    let mut existing_roots = Vec::new();
    for root in roots {
        if root.is_dir() {
            let canon = root.canonicalize().unwrap_or(root);
            if !existing_roots.contains(&canon) {
                existing_roots.push(canon);
            }
        }
    }
    let Some(primary_root) = existing_roots.first().cloned() else {
        return SteamDiscovery::default();
    };

    let libraries = collect_libraries(&existing_roots);
    let compat_map = read_compat_tool_mapping(&existing_roots);
    let launch_opts = read_all_launch_options(&existing_roots);
    let manifests = read_app_manifests(&libraries);
    let runtimes = discover_runtimes(&libraries, &manifests);
    let protons = discover_protons(&existing_roots, &libraries, &manifests);

    let mut games = BTreeMap::new();
    for game in LaunchGame::ALL {
        if let Some(found) = discover_game(
            game,
            &primary_root,
            &libraries,
            &manifests,
            &compat_map,
            &launch_opts,
        ) {
            games.insert(game, found);
        }
    }

    let reaper = find_reaper(&existing_roots);
    let default_proton_id = compat_map.get("0").cloned();

    SteamDiscovery {
        steam_root: Some(primary_root),
        libraries,
        games,
        protons,
        runtimes,
        default_proton_id,
        reaper,
    }
}

fn default_steam_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    #[cfg(target_os = "linux")]
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join(".local/share/Steam"));
        roots.push(home.join(".steam/steam"));
        roots.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join("Library/Application Support/Steam"));
    }
    #[cfg(windows)]
    {
        if let Some(path) = windows_steam_path() {
            roots.push(path);
        }
        roots.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
        roots.push(PathBuf::from(r"C:\Program Files\Steam"));
    }
    roots
}

#[cfg(windows)]
fn windows_steam_path() -> Option<PathBuf> {
    let output = std::process::Command::new("reg")
        .args(["query", r"HKCU\Software\Valve\Steam", "/v", "SteamPath"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        if let Some((_, rest)) = line.split_once("REG_SZ") {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                return Some(PathBuf::from(trimmed.replace('/', "\\")));
            }
        }
    }
    None
}

fn collect_libraries(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut libraries = Vec::new();
    for root in roots {
        if !libraries.contains(root) {
            libraries.push(root.clone());
        }
        let vdf_path = root.join("steamapps/libraryfolders.vdf");
        let Ok(text) = std::fs::read_to_string(&vdf_path) else {
            continue;
        };
        let doc = vdf::parse(&text);
        if let Some(entries) = doc.get("libraryfolders").and_then(vdf::Value::as_table) {
            for (_, entry) in entries {
                let path_str = entry
                    .get("path")
                    .and_then(vdf::Value::as_str)
                    .or_else(|| entry.as_str());
                if let Some(path_str) = path_str {
                    let path = PathBuf::from(path_str);
                    if path.is_dir() {
                        let canon = path.canonicalize().unwrap_or(path);
                        if !libraries.contains(&canon) {
                            libraries.push(canon);
                        }
                    }
                }
            }
        }
    }
    libraries
}

#[derive(Clone, Debug)]
struct AppManifest {
    appid: u32,
    name: String,
    installdir: String,
    library: PathBuf,
}

fn read_app_manifests(libraries: &[PathBuf]) -> BTreeMap<u32, AppManifest> {
    let mut manifests = BTreeMap::new();
    for library in libraries {
        let steamapps = library.join("steamapps");
        let Ok(entries) = std::fs::read_dir(&steamapps) else {
            continue;
        };
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let name = file_name.to_string_lossy();
            let Some(rest) = name
                .strip_prefix("appmanifest_")
                .and_then(|s| s.strip_suffix(".acf"))
            else {
                continue;
            };
            let Ok(appid) = rest.parse::<u32>() else {
                continue;
            };
            let Ok(text) = std::fs::read_to_string(entry.path()) else {
                continue;
            };
            let doc = vdf::parse(&text);
            let Some(state) = doc.get("AppState") else {
                continue;
            };
            let Some(installdir) = state.get("installdir").and_then(vdf::Value::as_str) else {
                continue;
            };
            let display = state
                .get("name")
                .and_then(vdf::Value::as_str)
                .unwrap_or(installdir);
            manifests.insert(
                appid,
                AppManifest {
                    appid,
                    name: display.to_owned(),
                    installdir: installdir.to_owned(),
                    library: library.clone(),
                },
            );
        }
    }
    manifests
}

fn read_compat_tool_mapping(roots: &[PathBuf]) -> BTreeMap<String, String> {
    let mut mapping = BTreeMap::new();
    for root in roots {
        let path = root.join("config/config.vdf");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let doc = vdf::parse(&text);
        let Some(entries) = doc
            .path(&[
                "InstallConfigStore",
                "Software",
                "Valve",
                "Steam",
                "CompatToolMapping",
            ])
            .and_then(vdf::Value::as_table)
        else {
            continue;
        };
        for (appid, entry) in entries {
            if let Some(name) = entry.get("name").and_then(vdf::Value::as_str)
                && !name.is_empty()
            {
                mapping
                    .entry(appid.clone())
                    .or_insert_with(|| name.to_owned());
            }
        }
    }
    mapping
}

fn read_all_launch_options(roots: &[PathBuf]) -> BTreeMap<u32, SteamLaunchOptions> {
    let mut config_files: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for root in roots {
        let userdata = root.join("userdata");
        let Ok(users) = std::fs::read_dir(&userdata) else {
            continue;
        };
        for user in users.flatten() {
            let file = user.path().join("config/localconfig.vdf");
            if let Ok(meta) = file.metadata() {
                let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                config_files.push((mtime, file));
            }
        }
    }
    // Prefer the most recently touched Steam account's localconfig.vdf first.
    config_files.sort_by_key(|a| std::cmp::Reverse(a.0));

    let mut out = BTreeMap::new();
    for (_, path) in config_files {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let doc = vdf::parse(&text);
        let Some(apps) = doc
            .path(&["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"])
            .and_then(vdf::Value::as_table)
        else {
            continue;
        };
        for (appid_str, entry) in apps {
            let Ok(appid) = appid_str.parse::<u32>() else {
                continue;
            };
            if out.contains_key(&appid) {
                continue;
            }
            if let Some(raw) = entry.get("LaunchOptions").and_then(vdf::Value::as_str)
                && let Some(parsed) = SteamLaunchOptions::parse(raw)
            {
                out.insert(appid, parsed);
            }
        }
    }
    out
}

fn discover_game(
    game: LaunchGame,
    steam_root: &Path,
    libraries: &[PathBuf],
    manifests: &BTreeMap<u32, AppManifest>,
    compat_map: &BTreeMap<String, String>,
    launch_opts: &BTreeMap<u32, SteamLaunchOptions>,
) -> Option<DiscoveredGame> {
    let appid = game.steam_appid();
    let candidates: Vec<(PathBuf, PathBuf)> = if let Some(manifest) = manifests.get(&appid) {
        vec![(
            manifest.library.clone(),
            manifest
                .library
                .join("steamapps/common")
                .join(&manifest.installdir),
        )]
    } else {
        libraries
            .iter()
            .map(|lib| {
                (
                    lib.clone(),
                    lib.join("steamapps/common").join(game.default_steam_dir()),
                )
            })
            .collect()
    };

    for (library, install_dir) in candidates {
        let exe_dir = if game.exe_subdir().is_empty() {
            install_dir.clone()
        } else {
            install_dir.join(game.exe_subdir())
        };
        let Some(exe_path) = find_file_ci(&exe_dir, game.exe_name()) else {
            continue;
        };
        let eac_exe_path = game
            .eac_exe_name()
            .and_then(|name| find_file_ci(&exe_dir, name));
        let compat_data = library.join("steamapps/compatdata").join(appid.to_string());
        let shader_dir = library
            .join("steamapps/shadercache")
            .join(appid.to_string());
        let shader_cache = shader_dir.is_dir().then_some(shader_dir);
        let steam_launch_options = launch_opts.get(&appid).cloned();
        let steam_proton_id = compat_map.get(&appid.to_string()).cloned();
        let cover_art = find_cover_art(steam_root, appid);
        return Some(DiscoveredGame {
            game,
            steam_root: steam_root.to_path_buf(),
            library,
            install_dir,
            exe_path,
            eac_exe_path,
            compat_data,
            shader_cache,
            steam_launch_options,
            steam_proton_id,
            cover_art,
        });
    }
    None
}

fn find_cover_art(steam_root: &Path, appid: u32) -> Option<PathBuf> {
    let cache = steam_root.join("appcache/librarycache");
    let dir = cache.join(appid.to_string());
    let candidates = [
        dir.join("header.jpg"),
        cache.join(format!("{appid}_header.jpg")),
        dir.join("library_hero.jpg"),
        cache.join(format!("{appid}_library_hero.jpg")),
        dir.join("library_600x900.jpg"),
        cache.join(format!("{appid}_library_600x900.jpg")),
    ];
    candidates.into_iter().find(|p| p.is_file())
}

fn discover_runtimes(
    libraries: &[PathBuf],
    manifests: &BTreeMap<u32, AppManifest>,
) -> BTreeMap<u32, SteamRuntime> {
    let mut runtimes = BTreeMap::new();
    for manifest in manifests.values() {
        let root = manifest
            .library
            .join("steamapps/common")
            .join(&manifest.installdir);
        let tool_vdf = root.join("toolmanifest.vdf");
        let Ok(text) = std::fs::read_to_string(&tool_vdf) else {
            continue;
        };
        let doc = vdf::parse(&text);
        let Some(m) = doc.get("manifest") else {
            continue;
        };
        let layer = m
            .get("compatmanager_layer_name")
            .and_then(vdf::Value::as_str)
            .unwrap_or_default();
        if layer != "container-runtime" {
            continue;
        }
        let commandline = m
            .get("commandline")
            .and_then(vdf::Value::as_str)
            .unwrap_or("/_v2-entry-point --verb=%verb% --")
            .to_owned();
        let bin_rel = commandline
            .split_whitespace()
            .next()
            .unwrap_or("/_v2-entry-point")
            .trim_start_matches('/');
        let entry_point = root.join(bin_rel);
        if entry_point.is_file() {
            runtimes.insert(
                manifest.appid,
                SteamRuntime {
                    appid: manifest.appid,
                    name: manifest.name.clone(),
                    root,
                    entry_point,
                    commandline,
                },
            );
        }
    }
    // Fallback check for standard runtime folders if manifests were missing.
    let known = [
        (4183110, "SteamLinuxRuntime_4", "Steam Linux Runtime 4.0"),
        (
            1628350,
            "SteamLinuxRuntime_sniper",
            "Steam Linux Runtime 3.0 (sniper)",
        ),
        (
            1391110,
            "SteamLinuxRuntime_soldier",
            "Steam Linux Runtime 2.0 (soldier)",
        ),
    ];
    for (appid, folder, name) in known {
        if runtimes.contains_key(&appid) {
            continue;
        }
        for lib in libraries {
            let root = lib.join("steamapps/common").join(folder);
            let entry_point = root.join("_v2-entry-point");
            if entry_point.is_file() {
                runtimes.insert(
                    appid,
                    SteamRuntime {
                        appid,
                        name: name.to_owned(),
                        root,
                        entry_point,
                        commandline: "/_v2-entry-point --verb=%verb% --".to_owned(),
                    },
                );
                break;
            }
        }
    }
    runtimes
}

fn discover_protons(
    roots: &[PathBuf],
    libraries: &[PathBuf],
    manifests: &BTreeMap<u32, AppManifest>,
) -> Vec<ProtonTool> {
    let mut protons = Vec::new();
    let mut seen_roots = Vec::new();

    // 1. Custom compatibility tools (e.g. GE-Proton) in compatibilitytools.d.
    let compat_dirs = roots.iter().map(|r| r.join("compatibilitytools.d"));
    #[cfg(target_os = "linux")]
    let compat_dirs = compat_dirs.chain([
        PathBuf::from("/usr/share/steam/compatibilitytools.d"),
        PathBuf::from("/usr/local/share/steam/compatibilitytools.d"),
    ]);
    for dir in compat_dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if let Some(tool) = parse_custom_proton(&path) {
                let canon = tool
                    .root
                    .canonicalize()
                    .unwrap_or_else(|_| tool.root.clone());
                if !seen_roots.contains(&canon) {
                    seen_roots.push(canon);
                    protons.push(tool);
                }
            }
        }
    }

    // 2. Official Steam Proton installations in steamapps/common.
    for library in libraries {
        let common = library.join("steamapps/common");
        let Ok(entries) = std::fs::read_dir(&common) else {
            continue;
        };
        for entry in entries.flatten() {
            let root = entry.path();
            if !root.is_dir() {
                continue;
            }
            let canon = root.canonicalize().unwrap_or_else(|_| root.clone());
            if seen_roots.contains(&canon) {
                continue;
            }
            if let Some(tool) = parse_steam_proton(&root, manifests) {
                seen_roots.push(canon);
                protons.push(tool);
            }
        }
    }

    // Order: Experimental, Hotfix, custom (GE-Proton newest first), versioned newest first.
    protons.sort_by_key(|a| std::cmp::Reverse(proton_sort_key(a)));
    protons
}

fn proton_sort_key(tool: &ProtonTool) -> (u8, String) {
    let tier = if tool.is_custom {
        3
    } else if tool.id == "proton_experimental" {
        4
    } else if tool.id == "proton_hotfix" {
        2
    } else {
        1
    };
    (tier, tool.display_name.clone())
}

fn parse_custom_proton(dir: &Path) -> Option<ProtonTool> {
    let compat_vdf = dir.join("compatibilitytool.vdf");
    let text = std::fs::read_to_string(&compat_vdf).ok()?;
    let doc = vdf::parse(&text);
    let tools = doc
        .path(&["compatibilitytools", "compat_tools"])
        .and_then(vdf::Value::as_table)?;
    let (id, entry) = tools.first()?;
    let install_rel = entry
        .get("install_path")
        .and_then(vdf::Value::as_str)
        .unwrap_or(".");
    let root = if install_rel == "." {
        dir.to_path_buf()
    } else {
        let p = PathBuf::from(install_rel);
        if p.is_absolute() { p } else { dir.join(p) }
    };
    let proton_bin = root.join("proton");
    if !proton_bin.is_file() {
        return None;
    }
    let display_name = entry
        .get("display_name")
        .and_then(vdf::Value::as_str)
        .unwrap_or(id)
        .to_owned();
    let require_tool_appid = read_require_tool_appid(&root);
    Some(ProtonTool {
        id: id.clone(),
        display_name,
        root,
        proton_bin,
        require_tool_appid,
        is_custom: true,
    })
}

fn parse_steam_proton(root: &Path, manifests: &BTreeMap<u32, AppManifest>) -> Option<ProtonTool> {
    let manifest_path = root.join("toolmanifest.vdf");
    let text = std::fs::read_to_string(&manifest_path).ok()?;
    let doc = vdf::parse(&text);
    let m = doc.get("manifest")?;
    let layer = m
        .get("compatmanager_layer_name")
        .and_then(vdf::Value::as_str)?;
    if layer != "proton" {
        return None;
    }
    let proton_bin = root.join("proton");
    if !proton_bin.is_file() {
        return None;
    }
    let dir_name = root.file_name()?.to_string_lossy().into_owned();
    let display_name = manifests
        .values()
        .find(|am| am.installdir == dir_name)
        .map(|am| am.name.clone())
        .unwrap_or_else(|| dir_name.clone());
    let id = steam_proton_internal_id(&display_name, &dir_name);
    let require_tool_appid = m
        .get("require_tool_appid")
        .and_then(vdf::Value::as_str)
        .and_then(|s| s.parse::<u32>().ok());
    Some(ProtonTool {
        id,
        display_name,
        root: root.to_path_buf(),
        proton_bin,
        require_tool_appid,
        is_custom: false,
    })
}

fn read_require_tool_appid(root: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(root.join("toolmanifest.vdf")).ok()?;
    vdf::parse(&text)
        .path(&["manifest", "require_tool_appid"])
        .and_then(vdf::Value::as_str)
        .and_then(|s| s.parse::<u32>().ok())
}

/// Map official Steam Proton display/folder names to Steam's `CompatToolMapping`
/// internal tool ids (`proton_experimental`, `proton_hotfix`, `proton_9`, `proton_10`, …).
fn steam_proton_internal_id(display_name: &str, dir_name: &str) -> String {
    let lower = display_name.to_ascii_lowercase();
    if lower.contains("experimental") {
        return "proton_experimental".into();
    }
    if lower.contains("hotfix") {
        return "proton_hotfix".into();
    }
    if let Some(rest) = lower.strip_prefix("proton ")
        && let Some(ver) = rest.split_whitespace().next()
    {
        let major = ver.split('.').next().unwrap_or(ver);
        if major.chars().all(|c| c.is_ascii_digit()) && !major.is_empty() {
            return format!("proton_{major}");
        }
    }
    dir_name.to_owned()
}

fn find_reaper(roots: &[PathBuf]) -> Option<PathBuf> {
    for root in roots {
        for rel in ["steamrt64/reaper", "ubuntu12_32/reaper"] {
            let p = root.join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Case-insensitive file lookup inside `dir`.
pub fn find_file_ci(dir: &Path, name: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
            && entry
                .file_type()
                .is_ok_and(|t| t.is_file() || t.is_symlink())
        {
            return Some(entry.path());
        }
    }
    None
}

/// Whether the Steam client is currently running on this machine.
pub fn is_steam_running() -> bool {
    #[cfg(target_os = "linux")]
    {
        // Fast path: check ~/.steam/steam.pid if it points to a live steam process.
        if let Some(home) = dirs::home_dir()
            && let Ok(pid_text) = std::fs::read_to_string(home.join(".steam/steam.pid"))
            && let Ok(pid) = pid_text.trim().parse::<u32>()
            && let Ok(comm) = std::fs::read_to_string(format!("/proc/{pid}/comm"))
            && comm.trim() == "steam"
        {
            return true;
        }
        // Fallback: scan /proc for a running `steam` client process (covers Flatpak Steam).
        if let Ok(entries) = std::fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if !name.to_string_lossy().chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                if let Ok(comm) = std::fs::read_to_string(entry.path().join("comm"))
                    && comm.trim() == "steam"
                {
                    return true;
                }
            }
        }
        false
    }
    #[cfg(windows)]
    {
        let output = std::process::Command::new("reg")
            .args([
                "query",
                r"HKCU\Software\Valve\Steam\ActiveProcess",
                "/v",
                "pid",
            ])
            .output();
        if let Ok(out) = output
            && out.status.success()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                if let Some((_, rest)) = line.split_once("REG_DWORD") {
                    let val = rest.trim().trim_start_matches("0x");
                    if let Ok(pid) = u32::from_str_radix(val, 16)
                        && pid > 0
                    {
                        return true;
                    }
                }
            }
        }
        false
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_offline_mode_of_the_last_account() {
        let tmp = tempfile::tempdir().unwrap();
        let steam = SteamDiscovery {
            steam_root: Some(tmp.path().into()),
            ..SteamDiscovery::default()
        };
        assert!(!steam.is_offline());
        std::fs::create_dir(tmp.path().join("config")).unwrap();
        for (new, old, expected) in [("1", "0", true), ("0", "1", false)] {
            let users = format!(
                r#""users" {{
                "1" {{ "WantsOfflineMode" "{old}" "timestamp" "100" }}
                "2" {{ "WantsOfflineMode" "{new}" "timestamp" "200" }} }}"#
            );
            std::fs::write(tmp.path().join("config/loginusers.vdf"), users).unwrap();
            assert_eq!(steam.is_offline(), expected);
        }
    }

    #[test]
    fn discovers_games_protons_runtimes_and_launch_options() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("Steam");
        let steamapps = root.join("steamapps");
        std::fs::create_dir_all(steamapps.join("common/ELDEN RING/Game"))?;
        std::fs::write(steamapps.join("common/ELDEN RING/Game/eldenring.exe"), b"")?;
        std::fs::write(
            steamapps.join("common/ELDEN RING/Game/start_protected_game.exe"),
            b"",
        )?;
        std::fs::write(
            steamapps.join("appmanifest_1245620.acf"),
            r#""AppState" { "appid" "1245620" "name" "ELDEN RING" "installdir" "ELDEN RING" }"#,
        )?;
        // Uninstalled leftover directory (no exe) must be ignored.
        std::fs::create_dir_all(steamapps.join("common/ELDEN RING NIGHTREIGN/Game"))?;

        // Steam Linux Runtime 4.0
        std::fs::create_dir_all(steamapps.join("common/SteamLinuxRuntime_4"))?;
        std::fs::write(
            steamapps.join("common/SteamLinuxRuntime_4/_v2-entry-point"),
            b"",
        )?;
        std::fs::write(
            steamapps.join("common/SteamLinuxRuntime_4/toolmanifest.vdf"),
            r#""manifest" { "commandline" "/_v2-entry-point --verb=%verb% --" "compatmanager_layer_name" "container-runtime" }"#,
        )?;
        std::fs::write(
            steamapps.join("appmanifest_4183110.acf"),
            r#""AppState" { "appid" "4183110" "name" "Steam Linux Runtime 4.0" "installdir" "SteamLinuxRuntime_4" }"#,
        )?;

        // Official Proton Experimental
        std::fs::create_dir_all(steamapps.join("common/Proton - Experimental"))?;
        std::fs::write(steamapps.join("common/Proton - Experimental/proton"), b"")?;
        std::fs::write(
            steamapps.join("common/Proton - Experimental/toolmanifest.vdf"),
            r#""manifest" { "commandline" "/proton %verb%" "require_tool_appid" "4183110" "compatmanager_layer_name" "proton" }"#,
        )?;
        std::fs::write(
            steamapps.join("appmanifest_1493710.acf"),
            r#""AppState" { "appid" "1493710" "name" "Proton Experimental" "installdir" "Proton - Experimental" }"#,
        )?;

        // Custom GE-Proton
        let ge = root.join("compatibilitytools.d/GE-Proton11-6");
        std::fs::create_dir_all(&ge)?;
        std::fs::write(ge.join("proton"), b"")?;
        std::fs::write(
            ge.join("compatibilitytool.vdf"),
            r#""compatibilitytools" { "compat_tools" { "GE-Proton11-6" { "install_path" "." "display_name" "GE-Proton11-6" } } }"#,
        )?;
        std::fs::write(
            ge.join("toolmanifest.vdf"),
            r#""manifest" { "commandline" "/proton %verb%" "require_tool_appid" "4183110" "compatmanager_layer_name" "proton" }"#,
        )?;

        // CompatToolMapping and localconfig.vdf
        std::fs::create_dir_all(root.join("config"))?;
        std::fs::write(
            root.join("config/config.vdf"),
            r#""InstallConfigStore" { "Software" { "Valve" { "Steam" { "CompatToolMapping" { "1245620" { "name" "GE-Proton11-6" } } } } } }"#,
        )?;
        std::fs::create_dir_all(root.join("userdata/12345/config"))?;
        std::fs::write(
            root.join("userdata/12345/config/localconfig.vdf"),
            r#""UserLocalConfigStore" { "Software" { "Valve" { "Steam" { "apps" { "1245620" { "LaunchOptions" "protonhax init %command%" } } } } } }"#,
        )?;

        std::fs::create_dir_all(root.join("appcache/librarycache/1245620"))?;
        std::fs::write(
            root.join("appcache/librarycache/1245620/header.jpg"),
            b"jpg",
        )?;

        let found = discover_steam_from(vec![root]);
        assert!(found.games.contains_key(&LaunchGame::EldenRing));
        assert!(!found.games.contains_key(&LaunchGame::EldenRingNightreign));
        let er = &found.games[&LaunchGame::EldenRing];
        assert!(er.eac_exe_path.is_some());
        assert!(
            er.cover_art
                .as_ref()
                .is_some_and(|p| p.ends_with("header.jpg"))
        );
        assert_eq!(er.steam_proton_id.as_deref(), Some("GE-Proton11-6"));
        assert_eq!(
            er.steam_launch_options
                .as_ref()
                .map(SteamLaunchOptions::summary)
                .as_deref(),
            Some("protonhax")
        );
        let proton = found.resolve_proton(LaunchGame::EldenRing, None).unwrap();
        assert_eq!(proton.id, "GE-Proton11-6");
        let rt = found.runtime_for(proton).unwrap();
        assert_eq!(rt.appid, 4183110);
        Ok(())
    }
}
