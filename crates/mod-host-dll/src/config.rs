//! JSON runtime manifest passed from `veyveytool-mods` to `veyveytool-mod-host.dll`
//! via `VEYVEYTOOL_MOD_CONFIG`.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RuntimeConfig {
    pub game_id: String,
    /// Game executable directory as the Windows process sees it (e.g. `Z:\...\ELDEN RING\Game`).
    pub game_dir: String,
    /// `true` for Dark Souls III (MSVC 2012 `DlVector`/`DlString` layout);
    /// `false` for Elden Ring, Sekiro, Armored Core VI, and Nightreign (MSVC 2015).
    #[serde(default)]
    pub msvc2012: bool,
    /// Enable FromSoftware `DlDeviceManager` VFS asset hooks.
    #[serde(default)]
    pub vfs_enabled: bool,
    /// Enabled asset override directories, highest priority first (index 0 wins).
    #[serde(default)]
    pub asset_dirs: Vec<String>,
    /// Native DLL mods to load into the game process.
    #[serde(default)]
    pub dlls: Vec<DllSpec>,
    /// Optional isolated save filename (e.g. `vt-cool-mods.sl2`).
    #[serde(default)]
    pub save_override: Option<SaveOverrideSpec>,
    /// Diagnostic log file path in veyveytool's cache dir (never in the game dir).
    #[serde(default)]
    pub log_path: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DllSpec {
    pub path: String,
    #[serde(default)]
    pub load_delay_ms: u64,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub init_symbol: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SaveOverrideSpec {
    /// Target filename in the game's save folder (e.g. `vt-cool-mods.sl2`).
    pub file_name: String,
    /// Lowercase extensions without leading dot (e.g. `["sl2"]`).
    #[serde(default)]
    pub extensions: Vec<String>,
}
