//! Shared game selection and storage for the texture editor and launcher.
use crate::{
    launch::{self, LaunchGame},
    mods,
};
use anyhow::{Context, Result};
use std::path::PathBuf;
pub use veyveytool_texture_swap::*;

pub fn store(game: LaunchGame) -> Result<Store> {
    Ok(Store(
        veyveytool_storage::data_dir()?
            .join("textures")
            .join(game.id()),
    ))
}

pub fn cache(game: LaunchGame) -> Result<PathBuf> {
    Ok(veyveytool_folders::cache_dir()
        .context("Missing cache folder")?
        .join("veyveytool/textures")
        .join(game.id()))
}

pub fn files(game: LaunchGame) -> Result<GameFiles> {
    let path = launch::load()?
        .for_game(game)
        .executable
        .or_else(|| {
            launch::discover_steam()
                .games
                .remove(&game)
                .map(|d| d.exe_path)
        })
        .with_context(|| format!("{} isn't installed", game.label()))?;
    open(path.parent().context("Missing game folder")?)
}

pub fn roots(set: Option<&mods::ModSet>) -> Vec<PathBuf> {
    set.into_iter()
        .flat_map(|s| s.enabled_asset_dirs())
        .map(|e| e.kind.path().clone())
        .collect()
}

pub fn apply(game: LaunchGame, files: &GameFiles, changes: Vec<Change>) -> Result<Library> {
    let set = mods::pick(&mods::load()?, game, None)?;
    store(game)?.apply(files, &roots(set.as_ref()), changes)
}

/// What the chosen mods of `game` replace, with the name of each mod.
pub fn of_mods(
    game: LaunchGame,
    files: &GameFiles,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<OfMods> {
    let set = mods::pick(&mods::load()?, game, None)?;
    let entries = set.iter().flat_map(|set| set.enabled_asset_dirs());
    let names = entries.map(|entry| entry.name.clone()).collect();
    let roots = roots(set.as_ref());
    let textures = modded(files, &roots, &cache(game)?, cancel)?;
    Ok(OfMods {
        names,
        roots,
        textures,
    })
}

/// The textures that mods replace.
#[derive(Clone, Debug, Default)]
pub struct OfMods {
    /// The mods, as [`Modded::of`] counts them.
    pub names: Vec<String>,
    pub roots: Vec<PathBuf>,
    pub textures: Vec<Modded>,
}
