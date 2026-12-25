//! Photo-mode camera primitives: take the render camera away from the game
//! and hide the HUD.
//!
//! `SprjCameraImp` keeps the current `SprjPersCam` at +0x08 in the shared
//! layout (see [`veyveytool_memory::camera`]), like Elden Ring's `CSCameraImp`.
//! Each frame its update copies whichever source camera was set (flags at
//! +0x28) into the current one. Free camera turns that update into "drop the
//! pending flags and return", so writes from the tool stick.
use {
    crate::{chr_ins::modules_offset, offsets::module_offsets::BasePointer},
    anyhow::{Result, ensure},
    veyveytool_memory::attached::PerAttachment,
    veyveytool_memory::{
        address::ChainReadExt,
        attached::{self, version},
        camera::{is_patched, read_camera, scan, toggle_bytes, write_camera},
        game_version::{DarkSouls3Version, Game},
        sys::{read, read_pointer, write},
    },
};

veyveytool_game_macros::addresses!("src/camera.tsv");

pub use veyveytool_memory::camera::Camera;

/// `mov eax,[rcx+28h]; mov rdi,rcx; test al,20h; jz +61h`.
const UPDATE_ORIGINAL: [u8; 10] = [0x8b, 0x41, 0x28, 0x48, 0x8b, 0xf9, 0xa8, 0x20, 0x74, 0x61];
/// `and dword [rcx+28h],-40h; add rsp,60h; pop rdi; ret`: the same exit the
/// update takes once it has copied.
const UPDATE_FROZEN: [u8; 10] = [0x83, 0x61, 0x28, 0xc0, 0x48, 0x83, 0xc4, 0x60, 0x5f, 0xc3];

/// `GameDataMan` → options at +0x58; the HUD switch is the byte at +0x11.
const OPTIONS: u64 = 0x58;
const HUD: u64 = 0x11;
/// `ChrPhysicsModule`: facing angle at +0x74, position at +0x80.
const PHYSICS: u64 = 0x68;
pub(crate) const ANGLE: u64 = 0x74;
pub(crate) const POSITION: u64 = 0x80;

#[derive(Clone, Copy)]
struct Sites {
    update: u64,
    manager: u64,
}

static SITES: PerAttachment<Sites> = PerAttachment::new();

fn sites() -> Result<Sites> {
    SITES.get_or_try_init(|| {
        ensure!(
            attached::game()? == Game::DarkSouls3,
            "not attached to Dark Souls III"
        );
        Ok(Sites {
            update: scan(&CAMERA_UPDATE)?,
            manager: scan(&CAMERA_MANAGER)?,
        })
    })
}

/// Address of the static pointer to `SprjCameraImp`; the live camera is at
/// `*(*pointer + 0x08)`. For overlays that follow the camera themselves.
pub fn manager_pointer() -> Result<u64> {
    Ok(sites()?.manager)
}

pub fn camera_address() -> Result<u64> {
    let manager = read::<u64>(sites()?.manager)?;
    ensure!(manager != 0, "camera unavailable");
    let camera = read::<u64>(manager + 0x8)?;
    ensure!(camera != 0, "camera unavailable");
    Ok(camera)
}

/// The game's current render camera.
pub fn camera() -> Result<Camera> {
    read_camera(camera_address()?)
}

/// Write pose and FoV. Only sticks while [`set_free_camera`] is on.
pub fn set_camera(
    right: [f32; 3],
    up: [f32; 3],
    forward: [f32; 3],
    position: [f32; 3],
    fov: f32,
) -> Result<()> {
    write_camera(camera_address()?, right, up, forward, position, fov)
}

pub fn free_camera() -> Result<bool> {
    is_patched(sites()?.update, &UPDATE_ORIGINAL)
}

/// Stop (or resume) the game updating the render camera.
pub fn set_free_camera(on: bool) -> Result<()> {
    toggle_bytes(sites()?.update, &UPDATE_ORIGINAL, &UPDATE_FROZEN, on)
}

fn hud_address() -> Result<u64> {
    let options = read_pointer(BasePointer::GameDataMan).read_ptr(OPTIONS)?;
    ensure!(!options.is_null(), "options unavailable");
    Ok(u64::from(options) + HUD)
}

pub fn hud_hidden() -> Result<bool> {
    Ok(read::<u8>(hud_address()?)? == 0)
}

/// The game's own HUD switch (Settings → HUD).
pub fn set_hud_hidden(on: bool) -> Result<()> {
    write::<u8>(hud_address()?, u8::from(!on))?;
    Ok(())
}

fn player_physics() -> Result<u64> {
    let physics = read_pointer(BasePointer::WorldChrManImp)
        .read_ptr(0x80)
        .read_ptr(modules_offset())
        .read_ptr(PHYSICS)?;
    ensure!(!physics.is_null(), "player unavailable");
    Ok(u64::from(physics))
}

/// The player's position and facing angle (0 faces -Z, the camera's space).
pub fn player() -> Result<([f32; 3], f32)> {
    let at = player_physics()?;
    Ok((read::<[f32; 3]>(at + POSITION)?, read::<f32>(at + ANGLE)?))
}

/// Put the player at `position`, in the space of [`player`].
pub fn move_player(position: [f32; 3]) -> Result<()> {
    ensure!(position.iter().all(|v| v.is_finite()), "Invalid position");
    Ok(write::<[f32; 3]>(player_physics()? + POSITION, position)?)
}

/// Make the player face `angle`, as [`player`] gives it.
pub fn turn_player(angle: f32) -> Result<()> {
    ensure!(angle.is_finite(), "Invalid angle");
    Ok(write::<f32>(player_physics()? + ANGLE, angle)?)
}

/// The player model's opacity, found live on 1.15.2 (0.5 turns the model
/// translucent, 0 hides it, and the game leaves the value alone). Only
/// trusted on 1.13 and newer, where `ChrIns` keeps the 1.15.2 layout; older
/// patches moved fields and would get some other float zeroed.
const OPACITY: i32 = 0x1a44;

/// Only on a version positively identified as 1.13 or newer.
pub fn model_hide_supported() -> bool {
    matches!(version::<DarkSouls3Version>(), Some(v) if v >= DarkSouls3Version::Version1_13_0)
}

fn opacity_address() -> Result<u64> {
    ensure!(
        model_hide_supported(),
        "Hiding the model needs Dark Souls III 1.13 or newer"
    );
    let player = read_pointer(BasePointer::WorldChrManImp).read_ptr(0x80)?;
    ensure!(!player.is_null(), "player unavailable");
    Ok(u64::from(player) + OPACITY as u64)
}

pub fn player_opacity() -> Result<f32> {
    let value = read::<f32>(opacity_address()?)?;
    ensure!(
        (0.0..=1.0).contains(&value),
        "Player opacity is unavailable"
    );
    Ok(value)
}

pub fn set_player_opacity(value: f32) -> Result<()> {
    ensure!((0.0..=1.0).contains(&value), "Invalid player opacity");
    write(opacity_address()?, value)?;
    Ok(())
}

/// Undo every patch this module made. Safe to call when nothing is active.
pub fn restore() -> Result<()> {
    set_free_camera(false)
}
