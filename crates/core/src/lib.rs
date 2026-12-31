//! UI-independent Souls practice APIs.
//!
//! Game memory access is process-global. Consumers must serialize attachment,
//! polling and actions, and keep a Tokio runtime active while attached.
pub mod action;
pub mod acts;
pub mod agent;
pub mod camera;
pub mod catalog;
pub mod config;
pub mod connection;
pub mod controls;
pub mod custom;
mod damage;
pub mod desktop_hotkeys;
pub mod domain;
pub mod ds1_hotkeys;
pub mod ds1_practice;
pub mod ds1_skin;
pub mod game_hud;
#[cfg(feature = "overlay")]
pub mod game_message;
#[cfg(feature = "overlay")]
mod game_overlay;
#[cfg(feature = "overlay")]
pub mod game_panel;
pub mod groups;
pub mod hits;
pub mod home;
pub mod hotkey;
pub mod icons;
pub mod input;
pub mod ipc;
#[cfg(feature = "launch")]
pub mod launch;
pub mod library;
pub mod maps;
#[cfg(feature = "launch")]
pub mod mods;
pub mod note_settings;
#[cfg(feature = "overlay")]
pub mod overlay;
pub mod own;
#[cfg(feature = "overlay")]
pub mod practice_status;
pub mod presets;
pub mod ready;
pub mod route;
pub mod save_settings;
pub mod saves;
pub mod target;
pub use veyveytool_games as game;
/// Toolkit-independent layouts and share codes, re-exported for compatibility.
pub use veyveytool_workspaces::{layout, scope, share};
pub mod appearance;
pub mod arrangement;
pub mod events;
pub mod facts;
pub mod fights;
pub mod keybind;
pub mod looks;
pub mod ranges;
pub mod search;
pub mod service;
pub mod settings;
pub mod sidebar;
pub mod startup_spawn;
pub mod step;
#[cfg(all(feature = "unpacker", feature = "launch"))]
pub mod textures;
pub mod themes;
pub mod utility;
pub mod workspace;

#[cfg(test)]
mod stored_tests;
