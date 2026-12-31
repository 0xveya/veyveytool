//! Launch configuration persistence, cached Steam/tool discovery, and live
//! launch-and-attach state shared between the game service, UI, and CLI.

use crate::config as app_config;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

pub use veyveytool_launch::*;

/// How long to wait for a newly launched game process to appear (Proton
/// prefix initialization + shader pre-cache can take a while).
pub const WAIT_TIMEOUT: Duration = Duration::from_secs(90);

/// Load per-game launch settings from `launch.toml`.
pub fn load() -> Result<LaunchConfig> {
    app_config::load(app_config::LAUNCH_FILE)
}

/// Persist per-game launch settings atomically to `launch.toml`.
pub fn save(settings: &LaunchConfig) -> Result<()> {
    app_config::save(app_config::LAUNCH_FILE, settings)
}

/// Last modification time of `launch.toml`, for live reload on external edits.
pub fn modified() -> Option<SystemTime> {
    app_config::modified(app_config::LAUNCH_FILE)
}

/// What an `init.lua` can have of them.
pub(crate) fn to_export() -> Result<toml::Table> {
    Ok(toml::Table::try_from(load()?.portable())?)
}

/// Lifecycle phase of a game started through veyveytool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    #[default]
    Idle,
    Starting,
    WaitingForGame,
    Attaching,
    Running,
    Failed,
}

impl Phase {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle => "",
            Self::Starting => "Starting…",
            Self::WaitingForGame => "Waiting for game…",
            Self::Attaching => "Attaching…",
            Self::Running => "Running",
            Self::Failed => "Launch failed",
        }
    }

    pub const fn is_busy(self) -> bool {
        matches!(
            self,
            Self::Starting | Self::WaitingForGame | Self::Attaching
        )
    }

    pub const fn is_active(self) -> bool {
        matches!(
            self,
            Self::Starting | Self::WaitingForGame | Self::Attaching | Self::Running
        )
    }
}

/// Cached Steam/Proton/tool discovery snapshot.
#[derive(Clone, Debug, Default)]
pub struct DiscoveryCache {
    pub steam: SteamDiscovery,
    pub tools: SystemTools,
    pub steam_running: bool,
}

impl DiscoveryCache {
    /// Probe local Steam libraries, Proton installs, host wrappers, and whether
    /// Steam is currently running.
    pub fn probe() -> Self {
        Self {
            steam: discover_steam(),
            tools: SystemTools::detect(),
            steam_running: is_steam_running(),
        }
    }
}

/// Pre-launch issues that can be bypassed if the player confirms ("Start anyway")
/// without forgetting their saved preferences.
#[derive(Clone, Debug)]
pub struct PendingIssues {
    pub game: LaunchGame,
    pub issues: Vec<LaunchIssue>,
    pub restart: bool,
}

/// Read-only launch state published inside [`crate::service::Snapshot`].
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub phase: Phase,
    pub game: Option<LaunchGame>,
    pub pid: Option<u32>,
    /// `(sequence, workspace_id)` to open in the UI when a launch requests one.
    pub open_workspace: Option<(u64, u64)>,
    /// Pre-launch warnings awaiting player confirmation.
    pub pending_issues: Option<PendingIssues>,
    /// Last error summary, when `phase == Phase::Failed`.
    pub error: Option<String>,
    /// Last lines of Proton / runner output when a launch failed.
    pub log_tail: Option<String>,
    /// Remembered per-game launch settings (`launch.toml`).
    pub config: LaunchConfig,
    /// Cached Steam / Proton / host tool discovery.
    pub discovery: Arc<DiscoveryCache>,
    /// Games currently detected running on the machine (whether launched by
    /// veyveytool or externally).
    pub running_games: BTreeSet<LaunchGame>,
    /// Saved mod sets, nearby suggestions, and last import error.
    pub mods: crate::mods::Snapshot,
}

/// Optional one-shot mod override sent from CLI (`--mods` / `--vanilla`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IpcModOverride {
    /// Launch without mods even if a mod set is selected for this game.
    Vanilla,
    /// Launch with a saved mod set name/id or folder/profile/zip path.
    SetOrPath(String),
}

/// Request payload sent over IPC (`@launch`) from `veyveytool launch <GAME>`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IpcLaunch {
    pub game: LaunchGame,
    #[serde(default)]
    pub ignore_missing: bool,
    #[serde(default)]
    pub auto_attach_override: Option<bool>,
    #[serde(default)]
    pub restart: bool,
    #[serde(default)]
    pub mod_override: Option<IpcModOverride>,
}

/// Live worker-side tracking for a process spawned by veyveytool.
pub(crate) struct Active {
    pub game: LaunchGame,
    pub running: RunningLaunch,
    pub auto_attach: bool,
    pub skip_logos: bool,
    pub attached_pid: Option<u32>,
    pub retry_after: Option<Instant>,
    pub last_attach_error: Option<String>,
    pub mod_log_path: Option<std::path::PathBuf>,
    /// When to look at the mod host's log again; `None` once it said it all.
    pub mod_look_at: Option<Instant>,
    pub deadline: Instant,
}

/// Match the game itself, excluding Steam wrappers and the protected launcher.
pub fn game_process(game: LaunchGame) -> Option<veyveytool_games::attached::GameProcess> {
    use veyveytool_games::attached::{self, AddressSize, ParseState};
    let practice = game.practice_game()?;
    attached::refresh_processes();
    attached::game_processes()
        .iter()
        .find(|p| {
            p.game_version.game() == practice
                && matches!(p.parse_state, ParseState::Valid)
                && p.exe_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(game.exe_name()))
                && match game {
                    LaunchGame::DarkSouls2 => p.address_size == AddressSize::Bits32,
                    LaunchGame::DarkSouls2Scholar => p.address_size == AddressSize::Bits64,
                    _ => true,
                }
        })
        .cloned()
}
