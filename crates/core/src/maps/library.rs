//! The 2D map of each game.
use super::{GameEdition, MapPack};
use anyhow::Result;
use std::sync::OnceLock;

mod schematic;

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
                let pack = schematic::pack(game)?;
                pack.validate()?;
                anyhow::Ok(pack)
            };
            load().map_err(|e| format!("{e:#}"))
        })
        .as_ref()
        .map_err(|e| anyhow::anyhow!("{e}"))
}
