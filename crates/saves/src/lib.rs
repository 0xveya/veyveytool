//! Save organizer on top of [`bawa_core`], the library bawa runs on.
//!
//! Both apps work on one state directory with one on-disk format, so saves,
//! folders, their order and the active save are the same in either. What only
//! veyveytool knows about a save lives in bawa's per-entry metadata, under
//! `veyveytool.` keys (see [`meta`]).
//!
//! [`Organizer`] does the work and blocks; [`Worker`] runs it on a thread and
//! publishes immutable [`View`]s a UI can draw from without waiting for a disk.
pub mod characters;
pub mod filter;
pub mod games;
pub mod icons;
pub mod import;
pub mod in_use;
pub mod keys;
pub mod meta;
mod migrate;
mod organizer;
mod origin;
pub mod paths;
pub mod prefix;
mod prefs;
pub mod quick;
pub mod settings;
pub mod tree;
mod view;
mod worker;

pub use bawa_core::{EntryId, GameId, Parent, Position, ProfileId, StoredEntryId, validate_name};
pub use migrate::{Migrated, migrate};
pub use organizer::{Imported, Loaded, Organizer, RunOrder, is_v0};
pub use origin::{Origin, Played};
pub use view::{GameRow, Linked, Node, Noted, Paired, ProfileRow, View};
pub use worker::{Answer, Describe, Event, Request, Worker};

/// The library that bawa uses too.
pub fn default_state_dir() -> Option<std::path::PathBuf> {
    match veyveytool_folders::home() {
        Some(home) => Some(veyveytool_folders::Kind::State.within(&home).join("bawa")),
        None => bawa_core::default_state_dir(),
    }
}
