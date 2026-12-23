//! The map pack bundled for each game.
//!
//! With the `schematic-maps` feature this is DS Map's hand-drawn layout. DS Map
//! publishes no license, so builds for distribution leave the feature out and
//! get the app's own travel catalog instead: every boss and checkpoint, without
//! a drawn layout, routes, NPCs or items.
use super::{GameEdition, MapPack};
use anyhow::Result;
use std::sync::OnceLock;

#[cfg(any(test, not(feature = "schematic-maps")))]
mod catalog;
#[cfg(feature = "schematic-maps")]
mod schematic;

#[cfg(not(feature = "schematic-maps"))]
use catalog::pack as build;
#[cfg(feature = "schematic-maps")]
use schematic::pack as build;

/// Whether the packs have drawn areas and routes for a 2D map.
pub const HAS_LAYOUTS: bool = cfg!(feature = "schematic-maps");

/// The bundled map of `game`, built and validated once.
pub fn pack(game: GameEdition) -> Result<&'static MapPack> {
    static PACKS: [OnceLock<Result<MapPack, String>>; 5] = [const { OnceLock::new() }; 5];
    let index = GameEdition::ALL
        .iter()
        .position(|g| *g == game)
        .unwrap_or_default();
    PACKS[index]
        .get_or_init(|| {
            let load = || {
                let pack = build(game)?;
                pack.validate()?;
                anyhow::Ok(pack)
            };
            load().map_err(|e| format!("{e:#}"))
        })
        .as_ref()
        .map_err(|e| anyhow::anyhow!("{e}"))
}
