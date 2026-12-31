//! Mod set persistence (`mods.toml`), safe zip unpacking directory, nearby
//! suggestions cache, and runtime launch preparation shared by the service,
//! desktop app, and CLI.

use crate::config as app_config;
use crate::launch::IpcModOverride;
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::SystemTime,
};
use veyveytool_launch::{
    GameLaunchOptions, LaunchGame, LaunchOverride, SteamDiscovery, resolve_game_executable,
};

pub use veyveytool_mods::*;

/// Resolve textures after the mod selection so changes to a lower-priority
/// binder are reflected in the file the game will actually open.
pub fn for_launch(
    config: &ModsConfig,
    game: LaunchGame,
    instead: Option<&IpcModOverride>,
) -> Result<Option<ModSet>> {
    let picked = pick(config, game, instead)?;
    #[cfg(feature = "unpacker")]
    if !matches!(instead, Some(IpcModOverride::Vanilla))
        && support(game) == Support::Full
        && picked.as_ref().is_none_or(|s| s.kind == SetKind::Managed)
    {
        use crate::textures;
        let store = textures::store(game)?;
        if store.load()?.active() {
            let files = textures::files(game)?;
            let library = store.apply(&files, &textures::roots(picked.as_ref()), Vec::new())?;
            if library.active() {
                return Ok(Some(with_textures(picked, game, store.folder(&library)?)));
            }
        }
    }
    Ok(picked)
}

/// Keep the textures of `set` in place while the game runs. Call it once
/// nothing stands in the way of the start.
pub fn keep_textures(set: &ModSet) -> Result<()> {
    #[cfg(feature = "unpacker")]
    if let Some(entry) = set.entries.first().filter(|e| e.id == TEXTURES) {
        crate::textures::store(set.game)?.mount(entry.kind.path())?;
    }
    #[cfg(not(feature = "unpacker"))]
    let _ = set;
    Ok(())
}

#[cfg(feature = "unpacker")]
const TEXTURES: &str = "my-textures";

#[cfg(feature = "unpacker")]
fn with_textures(picked: Option<ModSet>, game: LaunchGame, folder: PathBuf) -> ModSet {
    const NAME: &str = "My textures";
    let mut set = picked.unwrap_or_else(|| ModSet {
        id: TEXTURES.into(),
        name: NAME.into(),
        game,
        root_dir: folder.clone(),
        source: None,
        kind: SetKind::Managed,
        entries: Vec::new(),
        // Pictures don't change what's saved.
        isolated_save: None,
        accepted: None,
        summary: String::new(),
    });
    set.entries.insert(
        0,
        ModEntry {
            id: TEXTURES.into(),
            name: NAME.into(),
            enabled: true,
            kind: ModEntryKind::AssetDir { path: folder },
        },
    );
    set
}

/// The saved mods of every game. They aren't set in Lua: such a file is passed
/// around, and DLLs in a mods folder run in the game.
pub fn load() -> Result<ModsConfig> {
    app_config::load(app_config::MODS_FILE)
}

/// Persist saved per-game mod sets atomically to `mods.toml`.
pub fn save(config: &ModsConfig) -> Result<()> {
    app_config::save(app_config::MODS_FILE, config)
}

/// Take over what's in the folder of a set now. Switches, order and the save
/// stay as they are; what's new comes last.
pub fn merge(known: &mut ModSet, mut now: ModSet) {
    let mut entries = Vec::new();
    for old in &known.entries {
        if let Some(at) = (now.entries.iter()).position(|e| e.kind.path() == old.kind.path()) {
            let mut entry = now.entries.remove(at);
            entry.enabled = old.enabled;
            entry.id.clone_from(&old.id);
            entry.name.clone_from(&old.name);
            entries.push(entry);
        }
    }
    for mut entry in now.entries {
        while entries.iter().any(|e| e.id == entry.id) {
            entry.id.push('+');
        }
        entries.push(entry);
    }
    known.entries = entries;
    known.summary = now.summary;
}

/// Remember that the player starts with `set` although it's made for another
/// version of the game. Returns whether that's new.
pub fn accept(config: &mut ModsConfig, set: &ModSet, checks: &[ModCheck]) -> bool {
    let wrong = (checks.iter()).find(|check| check.kind == CheckKind::RegulationMismatch);
    let (Some(known), Some(check)) = (config.get_mut(&set.id), wrong) else {
        return false;
    };
    let is_new = !known.has_accepted(check);
    known.accepted = Some(check.message.clone());
    is_new
}

/// What's wrong with a game's chosen mods, and which files are in several.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub checks: Vec<ModCheck>,
    pub clashes: Vec<FileClash>,
}

/// What a look at the folders found.
pub struct Found {
    pub suggestions: BTreeMap<LaunchGame, Vec<ModSuggestion>>,
    /// The saved sets with what's in their folders now.
    sets: Vec<ModSet>,
}

impl Found {
    /// Bring `config` up to date. Returns whether anything is new.
    pub fn update(self, config: &mut ModsConfig) -> bool {
        let before = config.sets.clone();
        for set in self.sets {
            if let Some(known) = config.get_mut(&set.id) {
                merge(known, set);
            }
        }
        config.sets != before
    }
}

/// Look for mods on another thread: a full download folder can take a while.
pub fn look(steam: &SteamDiscovery, config: &ModsConfig) -> std::sync::mpsc::Receiver<Found> {
    let (steam, config) = (steam.clone(), config.clone());
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let sets = (config.sets.iter())
            .filter_map(|set| look_again(set).ok())
            .collect();
        let suggestions = scan_suggestions(&steam, &config);
        let _ = sender.send(Found { suggestions, sets });
    });
    receiver
}

/// The mods a game starts with: the chosen ones, or what the command line says.
/// With what's in the folder now.
pub fn pick(
    config: &ModsConfig,
    game: LaunchGame,
    instead: Option<&IpcModOverride>,
) -> Result<Option<ModSet>> {
    let known = match instead {
        Some(IpcModOverride::Vanilla) => return Ok(None),
        Some(IpcModOverride::SetOrPath(wanted)) => (config.sets_for(game).into_iter())
            .find(|s| s.id.eq_ignore_ascii_case(wanted) || s.name.eq_ignore_ascii_case(wanted)),
        None => match config.active_for(game) {
            Some(set) => Some(set),
            None => return Ok(None),
        },
    };
    if let Some(known) = known {
        let mut set = known.clone();
        if let Ok(now) = look_again(&set) {
            merge(&mut set, now);
        }
        return Ok(Some(set));
    }
    let Some(IpcModOverride::SetOrPath(path)) = instead else {
        return Ok(None);
    };
    let set = import_mod_path(Path::new(path), game).map_err(|e| anyhow::anyhow!(e))?;
    ensure!(
        set.game == game,
        "{} is made for {}",
        set.name,
        set.game.label()
    );
    // The same folder may have been picked in the app, with its switches.
    Ok(Some(match (config.sets.iter()).find(|s| s.id == set.id) {
        Some(known) => {
            let mut known = known.clone();
            merge(&mut known, set);
            known
        }
        None => set,
    }))
}

/// The set as its folder is now.
pub fn look_again(set: &ModSet) -> Result<ModSet, UnusableReason> {
    let found = inspect_path(set.source.as_ref().unwrap_or(&set.root_dir), Some(set.game))?;
    let mut now = found.into_mod_set(set.id.clone(), set.game);
    now.source.clone_from(&set.source);
    Ok(now)
}

/// Last modification time of `mods.toml`, for live reload on external edits.
pub fn modified() -> Option<SystemTime> {
    app_config::modified(app_config::MODS_FILE)
}

/// Directory inside veyveytool's own data folder where `.zip` mod archives are
/// unpacked safely (never touches the game's folder).
pub fn unpacked_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("VEYVEYTOOL_CONFIG_DIR").filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(dir).join("mods-unpacked"));
    }
    Ok(veyveytool_folders::data_local_dir()
        .or_else(veyveytool_folders::config_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("veyveytool")
        .join("mods-unpacked"))
}

/// Scan nearby game folders, `~/Mods` and `~/Downloads` for ready-to-use mod folders
/// across all discovered games.
pub fn scan_suggestions(
    steam: &SteamDiscovery,
    config: &ModsConfig,
) -> BTreeMap<LaunchGame, Vec<ModSuggestion>> {
    let (home, downloads) = (dirs::home_dir(), dirs::download_dir());
    let unpacked = unpacked_dir().ok();
    let mut out = BTreeMap::new();
    for game in LaunchGame::ALL {
        let Some(discovered) = steam.games.get(&game) else {
            continue;
        };
        let game_dir = discovered.exe_path.parent();
        let saved_roots: Vec<PathBuf> = config
            .sets_for(game)
            .into_iter()
            .flat_map(|s| [Some(s.root_dir.clone()), s.source.clone()])
            .flatten()
            .collect();
        let mut found = discover_suggestions(
            game,
            game_dir,
            home.as_deref(),
            downloads.as_deref(),
            &saved_roots,
        );
        // An archive that was picked before is in the list by its folder.
        found.retain(|s| {
            let folder = unpacked
                .as_ref()
                .and_then(|u| unpacked_folder(&s.path, u).ok());
            !s.path.is_file() || folder.is_none_or(|folder| !saved_roots.contains(&folder))
        });
        if !found.is_empty() {
            out.insert(game, found);
        }
    }
    out
}

/// Turn a picked or dropped folder, `.zip`, profile or DLL into a [`ModSet`].
/// If its files are clearly for another game than `game`, the set is for that.
pub fn import_mod_path(path: &Path, game: LaunchGame) -> Result<ModSet, String> {
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    // Whatever is downloaded later would be loaded with the next start.
    if dirs::download_dir().is_some_and(|downloads| downloads == path) {
        return Err("Pick one of the mods in your downloads".into());
    }
    let is_zip = |path: &Path| {
        path.is_file() && (path.extension()).is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    };
    let mut archive = is_zip(&path).then(|| path.clone());
    let mut source = path.clone();
    let found = loop {
        if let Some(zip) = &archive {
            let base = unpacked_dir().map_err(|e| format!("{e:#}"))?;
            source =
                unpack_zip(zip, &base, UnpackLimits::default()).map_err(|e| format!("{e:#}"))?;
        }
        let found = match inspect_path(&source, Some(game)) {
            Err(UnusableReason::WrongGame { detected, .. }) => {
                inspect_path(&source, Some(detected))
            }
            other => other,
        };
        match found {
            // A folder with nothing but an archive in it.
            Err(UnusableReason::ZipArchive(zip)) if archive.is_none() => archive = Some(zip),
            other => break other.map_err(|reason| reason.to_string())?,
        }
    };
    let game = found.detected_game.unwrap_or(game);
    let id = make_set_id(game, &found.name, &found.root_dir);
    let mut set = found.into_mod_set(id, game);
    if let Some(zip) = &archive {
        name_after(&mut set, &source, archive_name(zip));
    }
    set.source = Some(source);
    Ok(set)
}

/// Call what is named after the folder an archive was unpacked into `name`.
fn name_after(set: &mut ModSet, unpacked: &Path, name: String) {
    let folder = unpacked.file_name().unwrap_or_default().to_string_lossy();
    for entry in &mut set.entries {
        if entry.name == folder {
            entry.name.clone_from(&name);
        }
    }
    if set.name == folder {
        if set.isolated_save.is_some() {
            set.isolated_save = Some(default_isolated_save_name(&name));
        }
        set.name = name;
    }
}

fn make_set_id(game: LaunchGame, name: &str, root: &Path) -> String {
    let mut slug = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if matches!(ch, ' ' | '-' | '_') && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= 24 {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    let slug = if slug.is_empty() { "mods" } else { slug };
    let hash = root
        .to_string_lossy()
        .as_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        });
    format!("{}-{slug}-{:06x}", game.id(), hash & 0xff_ffff)
}

/// Build a [`LaunchOverride`] for a [`ModSet`] (used by both the desktop service
/// and the standalone CLI).
pub fn build_mod_override(
    game: LaunchGame,
    set: &ModSet,
    options: &GameLaunchOptions,
    steam: &SteamDiscovery,
    ignore_missing: bool,
) -> Result<(Option<LaunchOverride>, Option<PathBuf>)> {
    match set.kind {
        SetKind::SeamlessCoop | SetKind::ExternalLauncher => {
            let (exe, args) = set
                .active_launcher()
                .context("No enabled launcher executable in this mod set")?;
            let cwd = exe.parent().map(Path::to_path_buf);
            let mut extra_mounts = Vec::new();
            if let Some(dir) = &cwd {
                extra_mounts.push(dir.clone());
            }
            Ok((
                Some(LaunchOverride {
                    executable: Some(exe.to_path_buf()),
                    cwd,
                    extra_args: args.to_vec(),
                    extra_env: Default::default(),
                    extra_mounts,
                    force_offline: false,
                }),
                None,
            ))
        }
        SetKind::Managed => {
            let mut offline_opts = options.clone();
            offline_opts.offline_no_eac = true;
            let game_exe = resolve_game_executable(game, &offline_opts, steam, ignore_missing)?;
            let prepared = prepare_managed_launch(set, &game_exe)?;
            Ok((
                Some(LaunchOverride {
                    executable: Some(prepared.bootstrap_exe),
                    cwd: game_exe.parent().map(Path::to_path_buf),
                    extra_args: Vec::new(),
                    extra_env: prepared.env,
                    extra_mounts: prepared.mount_dirs,
                    force_offline: true,
                }),
                Some(prepared.log_path),
            ))
        }
    }
}

/// Service-side actions for managing saved mod sets.
#[derive(Clone, Debug)]
pub enum ModRequest {
    Select {
        game: LaunchGame,
        set_id: Option<String>,
    },
    AddPath {
        game: LaunchGame,
        path: PathBuf,
    },
    ToggleEntry {
        set_id: String,
        entry_id: String,
    },
    ReorderEntry {
        set_id: String,
        from: usize,
        to: usize,
    },
    SetIsolatedSave {
        set_id: String,
        enabled: bool,
    },
    RemoveSet {
        set_id: String,
    },
    /// Look at the folders again.
    Look,
    ClearError,
}

/// Read-only mod state published inside [`crate::launch::Snapshot`].
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub config: ModsConfig,
    pub suggestions: BTreeMap<LaunchGame, Vec<ModSuggestion>>,
    /// One-line error from the last unusable picked/dropped mod folder or archive.
    pub last_error: Option<String>,
    /// Something to know about the last pick, which worked.
    pub notice: Option<String>,
    /// What there is to say about the chosen mods of each game.
    pub reports: BTreeMap<LaunchGame, Report>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(root: &Path, file: &str) {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, file).unwrap();
    }

    fn names(set: &ModSet) -> Vec<(&str, bool)> {
        let entries = set.entries.iter();
        entries.map(|e| (e.name.as_str(), e.enabled)).collect()
    }

    #[test]
    fn a_mod_added_to_the_folder_later_is_there_and_the_order_stays() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a", "b", "gone"] {
            write(dir.path(), &format!("{name}/parts/x.partsbnd.dcx"));
        }
        let mut set = import_mod_path(dir.path(), LaunchGame::EldenRing).unwrap();
        set.isolated_save = None;
        set.move_entry(1, 0);
        set.entries[1].enabled = false;
        assert_eq!(names(&set), [("b", true), ("a", false), ("gone", true)]);

        fs::remove_dir_all(dir.path().join("gone")).unwrap();
        write(dir.path(), "0 new/regulation.bin");
        let now = look_again(&set).unwrap();
        merge(&mut set, now);
        assert_eq!(names(&set), [("b", true), ("a", false), ("0 new", true)]);
        assert_eq!(set.isolated_save, None);
        let ids: std::collections::BTreeSet<_> = set.entries.iter().map(|e| &e.id).collect();
        assert_eq!(ids.len(), 3);
    }

    #[test]
    fn a_mod_from_an_archive_has_the_name_of_the_archive() {
        let dir = tempfile::tempdir().unwrap();
        let unpacked = dir.path().join("Cool-Mod-0123abcd");
        write(&unpacked, "mod/regulation.bin");
        let mut set = import_mod_path(&unpacked, LaunchGame::EldenRing).unwrap();
        name_after(&mut set, &unpacked, "Cool Mod".into());
        assert_eq!(set.name, "Cool Mod");
        assert_eq!(set.isolated_save.as_deref(), Some("vt-cool-mod.sl2"));

        // It keeps it when the folder is looked at again.
        let names_before = set.entries.clone();
        let now = look_again(&set).unwrap();
        merge(&mut set, now);
        assert_eq!(set.entries, names_before);
        assert!(!set.entries[0].name.contains("0123abcd"));
    }

    #[test]
    fn another_version_is_only_asked_about_once() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "One/regulation.bin");
        let set = import_mod_path(&dir.path().join("One"), LaunchGame::EldenRing).unwrap();
        let mut config = ModsConfig::default();
        config.upsert_set(set.clone());
        let check = |kind, message: &str| ModCheck {
            kind,
            message: message.into(),
            can_continue: true,
        };
        let online = check(CheckKind::Online, "Steam is online");
        let old = check(CheckKind::RegulationMismatch, "made for 1.16, not 1.17");
        let newer = check(CheckKind::RegulationMismatch, "made for 1.16, not 1.18");

        assert!(!accept(&mut config, &set, std::slice::from_ref(&online)));
        assert!(accept(&mut config, &set, &[online.clone(), old.clone()]));
        assert!(!accept(&mut config, &set, std::slice::from_ref(&old)));
        let known = pick(&config, set.game, Some(&IpcModOverride::SetOrPath(set.id)));
        let known = known.unwrap().unwrap();
        assert!(known.has_accepted(&old));
        assert!(!known.has_accepted(&newer) && !known.has_accepted(&online));
    }

    #[test]
    fn the_command_line_can_name_a_set_a_folder_or_nothing() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "One/regulation.bin");
        write(dir.path(), "Two/regulation.bin");
        let game = LaunchGame::EldenRing;
        let one = import_mod_path(&dir.path().join("One"), game).unwrap();
        let mut config = ModsConfig::default();
        let id = config.upsert_set(one);
        config.set_active(game, Some(id));

        let name = |instead: Option<IpcModOverride>| {
            pick(&config, game, instead.as_ref())
                .unwrap()
                .map(|set| set.name)
        };
        assert_eq!(name(None).as_deref(), Some("One"));
        assert_eq!(name(Some(IpcModOverride::Vanilla)), None);
        let two = dir.path().join("Two").to_string_lossy().into_owned();
        let two = Some(IpcModOverride::SetOrPath(two));
        assert_eq!(name(two).as_deref(), Some("Two"));
        let by_name = Some(IpcModOverride::SetOrPath("one".into()));
        assert_eq!(name(by_name).as_deref(), Some("One"));
    }
}
