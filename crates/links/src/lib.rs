#![doc = include_str!("../README.md")]
use serde::{Deserialize, Serialize};

/// Something in the app a save or a split is bound to.
///
/// `id` is stable within `kind` and `game`; `name` is what to show when the
/// target can't be found anymore.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Link {
    /// `place`, `boss`, `item`, `note`, `workspace`, `loadout` or `graces`.
    pub kind: String,
    /// The game id (`dark-souls-1`), empty for links that have none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub game: String,
    pub id: String,
    pub name: String,
}

impl Link {
    pub fn same_target(&self, other: &Self) -> bool {
        (&self.kind, &self.game, &self.id) == (&other.kind, &other.game, &other.id)
    }
}
