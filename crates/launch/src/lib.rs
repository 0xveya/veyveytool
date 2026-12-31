//! Game discovery, Steam/Proton resolution, launch configuration, and process
//! control for starting Souls games directly from veyveytool.

pub mod catalog;
pub mod config;
pub mod runner;
pub mod steam;
pub mod steam_options;
pub mod system;
pub mod vdf;

pub use catalog::LaunchGame;
pub use config::{GameLaunchOptions, LaunchConfig};
pub use runner::{
    IssueKind, LaunchCommand, LaunchIssue, LaunchOverride, RunningLaunch, build_plan,
    build_plan_with_override, log_dir, read_failure_log, resolve_game_executable, spawn_plan,
    stop_process, validate_plan,
};
pub use steam::{
    DiscoveredGame, ProtonTool, SteamDiscovery, SteamRuntime, discover_steam, is_steam_running,
};
pub use steam_options::SteamLaunchOptions;
pub use system::SystemTools;
