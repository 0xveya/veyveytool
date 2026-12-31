//! Mod folder discovery, clash and regulation version checks, safe zip
//! unpacking, persistent mod sets (`mods.toml`), and nearby-folder suggestions.

pub mod archive;
pub mod checks;
pub mod clashes;
pub mod config;
pub mod discover;
pub mod host_log;
pub mod pe;
pub mod regulation;
pub mod runtime;
pub mod suggest;

pub use archive::{UnpackLimits, archive_name, unpack_zip, unpacked_folder};
pub use checks::{CheckKind, ModCheck, Support, check_set, support};
pub use clashes::{FileClash, find_clashes, is_ignored_file};
pub use config::{
    FILE, ModEntry, ModEntryKind, ModSet, ModsConfig, SetKind, default_isolated_save_name,
    is_save_name,
};
pub use discover::{DiscoveredSet, UnusableReason, inspect_path};
pub use host_log::{HostState, failed_dlls_text, host_state};
pub use regulation::{RegulationCheck, RegulationVersion, check_regulation_version, read_version};
pub use runtime::{PreparedModLaunch, check_bundle, is_bundled, prepare_managed_launch};
pub use suggest::{ModSuggestion, discover_suggestions};
