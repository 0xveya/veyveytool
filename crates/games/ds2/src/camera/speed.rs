//! Scholar updates both a shared frame delta and an XMM copy (SilkySouls2).
use crate::{offsets::code_cave::CaveAddr, resources::asm_function};
use anyhow::{Result, ensure};
use veyveytool_memory::{
    attached,
    camera::toggle_bytes,
    slice_ops::get_hook_bytes,
    sys::{read, write, write_bytes},
};

const ORIGINAL: [u8; 6] = [0xf3, 0x0f, 0x10, 0x32, 0x33, 0xdb];

fn state() -> Result<(u64, Vec<u8>, bool)> {
    crate::mem::ensure_game()?;
    ensure!(
        !attached::is_32(),
        "Game speed needs Scholar of the First Sin"
    );
    let site = veyveytool_memory::aob_scanner::cached_scan(&super::GAME_DELTA)?;
    let patch = get_hook_bytes(CaveAddr::CameraDelta, site, ORIGINAL.len() as u64)?;
    let bytes = read::<[u8; 6]>(site)?;
    ensure!(
        bytes == ORIGINAL || bytes == patch.as_slice(),
        "Unexpected Scholar frame update"
    );
    Ok((site, patch, bytes != ORIGINAL))
}

pub fn speed() -> Result<f32> {
    if state()?.2 {
        Ok(read::<f32>(CaveAddr::CameraSpeed)?)
    } else {
        Ok(1.)
    }
}

pub fn set_speed(value: f32) -> Result<()> {
    ensure!((0.0..=5.0).contains(&value), "Invalid game speed");
    let (site, patch, active) = state()?;
    if value == 1. {
        if active {
            toggle_bytes(site, &ORIGINAL, &patch, false)?;
        }
        return Ok(());
    }
    write(CaveAddr::CameraSpeed, value)?;
    if !active {
        let mut delta = asm_function("camera_delta");
        delta.patch_rel32("speed", CaveAddr::CameraDelta, CaveAddr::CameraSpeed, 4)?;
        delta.patch_rel32(
            "resume",
            CaveAddr::CameraDelta,
            site + ORIGINAL.len() as u64,
            4,
        )?;
        write_bytes(CaveAddr::CameraDelta, &delta.bytes)?;
        toggle_bytes(site, &ORIGINAL, &patch, true)?;
    }
    Ok(())
}
