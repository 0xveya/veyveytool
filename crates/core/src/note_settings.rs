//! How notes are written.
use crate::config;
use serde::{Deserialize, Serialize};

pub const FILE: &str = "notes.toml";

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(default)]
pub struct NoteSettings {
    /// Vim's keys in the text boxes of notes.
    pub vim: bool,
}

impl NoteSettings {
    pub fn load() -> anyhow::Result<Self> {
        config::load(FILE)
    }

    pub fn save(self) -> anyhow::Result<()> {
        config::save(FILE, &self)
    }
}
