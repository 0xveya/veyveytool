//! UI-independent Souls practice APIs.
//!
//! Game memory is process-global in Gubtool. Consumers must serialize attachment,
//! polling and actions, and keep a Tokio runtime active while attached.
pub mod action;
pub mod acts;
pub mod catalog;
pub mod config;
pub mod connection;
pub mod domain;
pub mod ds1_hotkeys;
pub mod ds1_practice;
pub mod hotkey;
pub mod ipc;
pub mod library;
pub mod route;
pub mod target;
pub use gubtool_bindings as game;
pub mod appearance;
pub mod events;
pub mod keybind;
pub mod layout;
pub mod search;
pub mod service;
pub mod share;
pub mod sidebar;
pub mod utility;
pub mod workspace;

#[cfg(feature = "terminal")]
pub use gubtool_tui as terminal;
pub mod tools;
