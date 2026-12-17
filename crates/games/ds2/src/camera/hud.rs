//! Scholar display options are stored next to the game and controller settings.
use crate::offsets::{game_manager_imp::GAME_DATA_MANAGER, module_offsets::BasePointer};
use anyhow::{Result, ensure};
use std::sync::Mutex;
use veyveytool_memory::{
    address::{ChainReadExt, Pointer},
    attached,
    sys::{read, read_pointer, write},
};

pub const HUD_OFF: u8 = 2;

fn hud_address() -> Result<Pointer> {
    crate::mem::ensure_game()?;
    ensure!(
        !attached::is_32(),
        "HUD control needs Scholar of the First Sin"
    );
    let options = read_pointer(BasePointer::GameManagerImp)
        .read_ptr(GAME_DATA_MANAGER)
        .read_ptr(0xc8)?;
    ensure!(!options.is_null(), "Display options unavailable");
    Ok(options + 0x12)
}

pub fn hud_mode() -> Result<u8> {
    let mode = read::<u8>(hud_address()?)?;
    ensure!(mode <= HUD_OFF, "Unknown Scholar HUD mode");
    Ok(mode)
}

pub fn set_hud_mode(mode: u8) -> Result<()> {
    ensure!(mode <= HUD_OFF, "Unknown Scholar HUD mode");
    let at = hud_address()?;
    ensure!(read::<u8>(at)? <= HUD_OFF, "Unknown Scholar HUD mode");
    write(at, mode)?;
    Ok(())
}

/// The mode to go back to when the HUD is shown again (Scholar has an
/// automatic mode besides on and off).
static SHOWN: Mutex<Option<u8>> = Mutex::new(None);

pub fn set_hud_hidden(on: bool) -> Result<()> {
    let mut shown = SHOWN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if on {
        let mode = hud_mode()?;
        if mode != HUD_OFF {
            *shown = Some(mode);
        }
        set_hud_mode(HUD_OFF)
    } else {
        set_hud_mode(shown.take().unwrap_or(0))
    }
}
