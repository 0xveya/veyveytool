pub use offsets::module_offsets::scan::*;
use {
    crate::{is_dlc_available, is_player_loaded, offsets},
    thiserror::Error,
    veyveytool_memory::{
        attached::version,
        game_version::{EldenRingVersion, EldenRingVersion::*},
    },
};

#[derive(Error, Debug)]
#[error("DLC not found")]
pub struct DlcError;

#[derive(Error, Debug)]
#[error("Requires version 1.12 or above")]
pub struct DlcVersionError;

#[derive(Error, Debug)]
#[error("Requires version 1.17 or above")]
pub struct TarnishedPackError;

#[derive(Error, std::fmt::Debug)]
#[error("Player not loaded")]
pub struct LoadedError;

pub fn dlc_check() -> anyhow::Result<()> {
    crate::mem::ensure_game()?;
    if is_dlc_available() {
        Ok(())
    } else {
        Err(DlcError)
    }?;
    Ok(())
}

pub fn dlc_version_check() -> Result<(), DlcVersionError> {
    if matches!(version::<EldenRingVersion>(), Some(v) if v < Version2_2_0) {
        Err(DlcVersionError)
    } else {
        Ok(())
    }
}

pub fn tarnised_pack_version_check() -> Result<(), TarnishedPackError> {
    if matches!(version::<EldenRingVersion>(), Some(v) if v < Version2_7_0) {
        Err(TarnishedPackError)
    } else {
        Ok(())
    }
}

pub fn player_loaded_check() -> anyhow::Result<()> {
    crate::mem::ensure_game()?;
    if is_player_loaded() {
        Ok(())
    } else {
        Err(LoadedError)
    }?;
    Ok(())
}

