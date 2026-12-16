//! Photo-mode camera primitives: take the render camera away from the game
//! and hide the HUD.
//!
//! The camera manager (`[CameraManager]`) keeps its current camera at +0x10,
//! in the shared layout (see [`veyveytool_memory::camera`]). Each frame the
//! character camera's update copies the chase camera's FoV and rows into it
//! and, while an event camera is active, copies that one over it. Free
//! camera NOPs the FoV and row stores and skips the event copy, so writes
//! from the tool stick; aspect, near and far still follow the game.
use {
    crate::{mem, offsets::Offset},
    anyhow::{Result, ensure},
    std::sync::Mutex,
    veyveytool_memory::{
        address::ChainReadExt,
        attached,
        camera::{is_patched, read_camera, scan, toggle_bytes, toggle_stores, write_camera},
        sys::{self, read, write},
    },
};

macros::addresses!("src/camera.tsv");

pub use veyveytool_memory::camera::Camera;

/// (offset from the copy site, original store): FoV, then rows R, U, F, C.
const CAMERA_STORES: [(u64, &[u8]); 5] = [
    (0x09, &[0xf3, 0x0f, 0x11, 0x47, 0x50]),
    (0x38, &[0x66, 0x0f, 0x7f, 0x47, 0x10]),
    (0x41, &[0x66, 0x0f, 0x7f, 0x4f, 0x20]),
    (0x4a, &[0x66, 0x0f, 0x7f, 0x47, 0x30]),
    (0x53, &[0x66, 0x0f, 0x7f, 0x4f, 0x40]),
];
/// `jz` over the event-camera copy becomes `jmp`.
const EVENT_COPY: u64 = 0x72;
const EVENT_ORIGINAL: [u8; 2] = [0x74, 0x14];
const EVENT_SKIPPED: [u8; 2] = [0xeb, 0x14];

/// `GameDataMan` → options at +0x58 (1.03.1); the HUD switch is the byte at +0x11.
const OPTIONS: u64 = 0x58;
const HUD: u64 = 0x11;

#[derive(Clone, Copy)]
struct Sites {
    base: u64,
    copy: u64,
    manager: u64,
}

static SITES: Mutex<Option<Sites>> = Mutex::new(None);

fn sites() -> Result<Sites> {
    mem::ensure_game()?;
    let base = attached::module_base();
    let mut cached = SITES.lock().unwrap();
    if let Some(sites) = *cached
        && sites.base == base
    {
        return Ok(sites);
    }
    let sites = Sites {
        base,
        copy: scan(&RENDER_COPY)?,
        manager: scan(&CAMERA_MANAGER)?,
    };
    *cached = Some(sites);
    Ok(sites)
}

fn camera_address() -> Result<u64> {
    let manager = read::<u64>(sites()?.manager)?;
    ensure!(manager != 0, "camera unavailable");
    let camera = read::<u64>(manager + 0x10)?;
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
    let copy = sites()?.copy;
    is_patched(copy + CAMERA_STORES[0].0, CAMERA_STORES[0].1)
}

/// Stop (or resume) the game updating the render camera.
pub fn set_free_camera(on: bool) -> Result<()> {
    let copy = sites()?.copy;
    toggle_stores(copy, &CAMERA_STORES, on)?;
    toggle_bytes(copy + EVENT_COPY, &EVENT_ORIGINAL, &EVENT_SKIPPED, on)
}

fn hud_address() -> Result<u64> {
    mem::ensure_game()?;
    let game_data = mem::non_null(sys::read_pointer(Offset::GameDataMan.get()?));
    let options = mem::non_null(game_data.read_ptr(OPTIONS))?;
    Ok(u64::from(options) + HUD)
}

pub fn hud_hidden() -> Result<bool> {
    Ok(read::<u8>(hud_address()?)? == 0)
}

/// The game's own HUD switch (Options → HUD), so it also hides the
/// lock-on dot and boss bars.
pub fn set_hud_hidden(on: bool) -> Result<()> {
    write::<u8>(hud_address()?, u8::from(!on))?;
    Ok(())
}

/// The player's position and facing angle (0 faces -Z, the camera's space).
pub fn player() -> Result<([f32; 3], f32)> {
    let position = crate::travel::position()?;
    Ok((position.coords, position.angle))
}

/// Undo every patch this module made. Safe to call when nothing is active.
pub fn restore() -> Result<()> {
    set_free_camera(false)
}

/// Address of the static pointer to the camera manager; the live camera is
/// at `*(*pointer + 0x10)`. For overlays that follow the camera themselves.
pub fn manager_pointer() -> Result<u64> {
    Ok(sites()?.manager)
}
