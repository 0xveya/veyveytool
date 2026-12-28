//! Select a boss or enemy in an installed game and see its AI and animations
//! without unpacking the game: files are read loose (DSR) or as single
//! entries from the encrypted archives (feature `archives`).
//!
//! - AI: battle scripts are found by battle id, decompiled with
//!   `veyveytool-luadec` (Lua 5.0 games) into flowcharts and pseudo-Lua, and
//!   their `ActNN` functions become [`Act`]s keyed like act names in the
//!   target view (enemy key = battle id, act = NN).
//! - Animations: the character's TAE events via `veyveytool-tae`.
pub mod blows;
mod catalog;
mod chases;
#[cfg(feature = "viewer3d")]
mod common_effects;
#[cfg(feature = "viewer3d")]
pub mod effects;
mod encounters;
#[cfg(feature = "viewer3d")]
pub mod map3d;
#[cfg(feature = "viewer3d")]
pub mod model;
pub mod movement;
mod msb;
mod params;
mod signals;
#[cfg(feature = "viewer3d")]
pub mod simulation;
pub mod source;
mod state_ai;
mod states;
mod title;
mod windows;

pub use catalog::{Act, Catalog, Enemy, EnemyData, Script, SearchMatch, act_number};
pub use chases::Chase;
pub use signals::{Started, tie_follow_ups};
pub use source::Source;
pub use title::{
    Discovery, Installation, InstallationConfig, InstallationSource, Title, discover,
    steam_libraries, validate,
};
pub use veyveytool_fight::{self as fight, Fight, Situation};
pub use veyveytool_luadec::{self as luadec, Attack, FunctionView, Graph};
pub use veyveytool_params::overworld::{self, Overworld};
pub use veyveytool_tae::{self as tae, describe};
pub use veyveytool_tae::{Animation, Category, Event, Flavor, Tae};
pub use windows::{FirstHit, HitWindow, REACH_RATE};
