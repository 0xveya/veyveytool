//! Extracts the bundled Windows x64 mod host DLL + suspended-launch
//! bootstrapper into veyveytool's cache directory and writes the per-launch
//! JSON manifest (`VEYVEYTOOL_MOD_CONFIG`) without touching the game folder.

use crate::checks::{Support, support};
use crate::config::{ModEntryKind, ModSet, is_save_name};
use crate::pe;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use veyveytool_launch::LaunchGame;

const INIT_EXPORT: &str = "vt_mod_host_init";

static BUNDLED_BOOTSTRAP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mod-bootstrap.exe"));
static BUNDLED_DLL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mod-host.dll"));

/// Prepared runtime files and environment variables for a managed modded launch.
#[derive(Clone, Debug)]
pub struct PreparedModLaunch {
    /// Host path to the extracted `veyveytool-mod-bootstrap-*.exe` (passed to
    /// Proton on Linux or executed directly on Windows).
    pub bootstrap_exe: PathBuf,
    /// Environment variables to inject into the game process (`VEYVEYTOOL_MOD_*`).
    pub env: BTreeMap<String, String>,
    /// Host path to the mod host's diagnostic log inside veyveytool's cache dir.
    pub log_path: PathBuf,
    /// Host directories that Linux Proton containers should bind-mount
    /// (`STEAM_COMPAT_MOUNTS`) so mods outside `$HOME` remain readable.
    pub mount_dirs: Vec<PathBuf>,
}

#[derive(Serialize)]
struct RuntimeConfig {
    game_id: String,
    game_dir: String,
    msvc2012: bool,
    vfs_enabled: bool,
    asset_dirs: Vec<String>,
    dlls: Vec<DllSpec>,
    save_override: Option<SaveOverrideSpec>,
    log_path: Option<String>,
}

#[derive(Serialize)]
struct DllSpec {
    path: String,
    load_delay_ms: u64,
    optional: bool,
    init_symbol: Option<String>,
}

#[derive(Serialize)]
struct SaveOverrideSpec {
    file_name: String,
    extensions: Vec<String>,
}

/// Whether the build embedded both `mod-bootstrap.exe` and `mod-host.dll`.
pub fn is_bundled() -> bool {
    !BUNDLED_BOOTSTRAP.is_empty() && !BUNDLED_DLL.is_empty()
}

/// Validate the embedded binaries (ignoring runtime env overrides).
pub fn check_bundle() -> Result<()> {
    ensure!(
        !BUNDLED_BOOTSTRAP.is_empty(),
        "This build has no bundled mod bootstrapper"
    );
    ensure!(
        !BUNDLED_DLL.is_empty(),
        "This build has no bundled mod host DLL"
    );
    pe::export_rva(BUNDLED_DLL, INIT_EXPORT)?;
    pe::check_relocations(BUNDLED_DLL)
}

fn bootstrap_bytes() -> Result<Cow<'static, [u8]>> {
    if let Some(path) = std::env::var_os("VEYVEYTOOL_MOD_BOOTSTRAP_EXE") {
        let bytes =
            std::fs::read(&path).with_context(|| format!("read {}", Path::new(&path).display()))?;
        return Ok(Cow::Owned(bytes));
    }
    ensure!(
        !BUNDLED_BOOTSTRAP.is_empty(),
        "This build has no bundled mod host. Build with the `mods` feature and the \
         x86_64-pc-windows-gnu target"
    );
    Ok(Cow::Borrowed(BUNDLED_BOOTSTRAP))
}

fn dll_bytes() -> Result<Cow<'static, [u8]>> {
    if let Some(path) = std::env::var_os("VEYVEYTOOL_MOD_HOST_DLL") {
        let bytes =
            std::fs::read(&path).with_context(|| format!("read {}", Path::new(&path).display()))?;
        return Ok(Cow::Owned(bytes));
    }
    ensure!(
        !BUNDLED_DLL.is_empty(),
        "This build has no bundled mod host DLL. Build with the `mods` feature and the \
         x86_64-pc-windows-gnu target"
    );
    Ok(Cow::Borrowed(BUNDLED_DLL))
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

fn cache_dir() -> Result<PathBuf> {
    Ok(veyveytool_folders::cache_dir()
        .or_else(veyveytool_folders::data_local_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("veyveytool")
        .join("mods"))
}

fn install_blob(dir: &Path, prefix: &str, ext: &str, bytes: &[u8]) -> Result<PathBuf> {
    let path = dir.join(format!("{prefix}-{:016x}.{ext}", fnv1a(bytes)));
    if std::fs::read(&path).ok().as_deref() != Some(bytes) {
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, bytes).with_context(|| format!("write {}", tmp.display()))?;
        std::fs::rename(&tmp, &path)?;
    }
    Ok(path)
}

/// Convert a host path into the path string seen by the Windows/Proton game.
pub fn to_windows_path(path: &Path) -> String {
    let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    #[cfg(unix)]
    {
        let raw = abs.to_string_lossy();
        if raw.as_bytes().get(1) == Some(&b':') {
            raw.replace('/', "\\")
        } else {
            format!("Z:{}", raw.replace('/', "\\"))
        }
    }
    #[cfg(windows)]
    {
        // `\\\\?\\C:\\…` works for the file functions, but DLLs look for their own
        // settings next to themselves and rarely expect it.
        let text = abs.to_string_lossy();
        match text.strip_prefix(r"\\?\UNC\") {
            Some(share) => format!(r"\\{share}"),
            None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
        }
    }
}

/// Whether `game` reads its files from archives through the engine's device
/// manager. Dark Souls Remastered has them unpacked in its folder: redirecting
/// the file functions is enough there.
const fn reads_archives(game: LaunchGame) -> bool {
    !matches!(game, LaunchGame::DarkSoulsRemastered)
}

/// Prepare the bootstrapper, DLL, and JSON runtime manifest for launching
/// `game_exe` with managed mod `set`. Never writes to the game directory.
pub fn prepare_managed_launch(set: &ModSet, game_exe: &Path) -> Result<PreparedModLaunch> {
    let dir = cache_dir()?;
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;

    let boot_bytes = bootstrap_bytes()?;
    let host_bytes = dll_bytes()?;
    let bootstrap_exe = install_blob(&dir, "veyveytool-mod-bootstrap", "exe", &boot_bytes)?;
    let dll_path = install_blob(&dir, "veyveytool-mod-host", "dll", &host_bytes)?;

    let game_dir = game_exe
        .parent()
        .context("Game executable has no parent directory")?;
    let log_path = dir.join(format!("mod-host-{}.log", set.game.id()));

    ensure!(
        support(set.game) != Support::Nothing,
        "Mods can't be loaded in {}",
        set.game.label()
    );
    let asset_dirs: Vec<String> = set
        .enabled_asset_dirs()
        .into_iter()
        .map(|e| to_windows_path(e.kind.path()))
        .collect();
    let dlls: Vec<DllSpec> = set
        .enabled_dlls()
        .into_iter()
        .filter_map(|e| match &e.kind {
            ModEntryKind::Dll {
                path,
                load_delay_ms,
                optional,
                init_symbol,
            } => Some(DllSpec {
                path: to_windows_path(path),
                load_delay_ms: *load_delay_ms,
                optional: *optional,
                init_symbol: init_symbol.clone(),
            }),
            _ => None,
        })
        .collect();

    let save_override = set
        .isolated_save
        .as_deref()
        .map(str::trim)
        .filter(|name| is_save_name(name))
        .map(|name| SaveOverrideSpec {
            file_name: name.to_string(),
            extensions: vec!["sl2".into()],
        });

    let cfg = RuntimeConfig {
        game_id: set.game.id().to_string(),
        game_dir: to_windows_path(game_dir),
        msvc2012: set.game == LaunchGame::DarkSouls3,
        vfs_enabled: reads_archives(set.game) && !asset_dirs.is_empty(),
        asset_dirs,
        dlls,
        save_override,
        log_path: Some(to_windows_path(&log_path)),
    };

    // What it says is about this start, see `host_log`.
    let _ = std::fs::remove_file(&log_path);

    let cfg_json = serde_json::to_string_pretty(&cfg)?;
    let cfg_path = dir.join(format!("config-{}.json", set.game.id()));
    std::fs::write(&cfg_path, cfg_json).with_context(|| format!("write {}", cfg_path.display()))?;

    let mut env = BTreeMap::new();
    env.insert("VEYVEYTOOL_MOD_TARGET".into(), to_windows_path(game_exe));
    env.insert("VEYVEYTOOL_MOD_HOST_DLL".into(), to_windows_path(&dll_path));
    env.insert("VEYVEYTOOL_MOD_CONFIG".into(), to_windows_path(&cfg_path));
    #[cfg(unix)]
    {
        // Prevent any leftover `dinput8.dll` proxy (e.g. Elden Mod Loader /
        // ModEngine 2) in the game folder from double-hooking alongside
        // veyveytool's mod host.
        env.insert("WINEDLLOVERRIDES".into(), "dinput8=b".into());
    }

    let mut mount_dirs = vec![dir.clone()];
    for entry in set.enabled_asset_dirs() {
        let p = entry.kind.path();
        if !mount_dirs.contains(p) {
            mount_dirs.push(p.clone());
        }
    }
    for entry in set.enabled_dlls() {
        if let Some(parent) = entry.kind.path().parent() {
            let p = parent.to_path_buf();
            if !mount_dirs.contains(&p) {
                mount_dirs.push(p);
            }
        }
    }

    Ok(PreparedModLaunch {
        bootstrap_exe,
        env,
        log_path,
        mount_dirs,
    })
}

#[cfg(all(test, feature = "bundle-mod-host"))]
mod tests {
    #[test]
    fn bundled_mod_host_exports_init_with_clean_relocations() {
        super::check_bundle().expect("bundled mod-host.dll and mod-bootstrap.exe must be valid");
    }
}
