//! Photo-mode camera primitives for Scholar of the First Sin (64-bit): take
//! the render camera away from the game.
//!
//! `CameraManager` (`GameManagerImp` + 0x20) holds one camera per operator,
//! 0x90 bytes apart from +0x50, and renders the active operator's
//! (`+0x48`). Each slot is camera-to-world rows R, U, F, C at +0x00 (same
//! handedness as the later games), a look target at +0x40 and FoV, near and
//! far at +0x50. Every frame the manager copies the active operator's matrix
//! into its slot through a matrix-copy call and stores the FoV after it.
//! Free camera points that copy at its own source on the stack and NOPs the
//! FoV store, so writes from the tool stick.
use {
    crate::offsets::module_offsets::BasePointer,
    anyhow::{Result, ensure},
    std::sync::Mutex,
    veyveytool_memory::{
        address::ChainReadExt,
        attached,
        camera::{is_patched, nop, read_rows, scan, toggle_bytes, write_rows},
        game_version::Game,
        sys::{read, read_pointer, write},
    },
};

veyveytool_game_macros::addresses!("src/camera.tsv");
mod hud;
mod speed;
pub use hud::{HUD_OFF, hud_mode, set_hud_hidden, set_hud_mode};
pub use speed::{set_speed as set_game_speed, speed as game_speed};

pub use veyveytool_memory::camera::Camera;

/// (offset from the copy site, original, patched).
const PATCHES: [(u64, &[u8], &[u8]); 3] = [
    // lea rcx,[rdi+50h] → lea rcx,[rbp-69h]: copy the stack matrix onto itself.
    (0x00, &[0x48, 0x8d, 0x4f, 0x50], &[0x48, 0x8d, 0x4d, 0x97]),
    // add rcx,rax (the slot offset)
    (0x14, &[0x48, 0x03, 0xc8], &[0x0f, 0x1f, 0x00]),
    // mov [rdi+rcx*8+0A0h],eax (FoV)
    (0x56, &[0x89, 0x84, 0xcf, 0xa0, 0x00, 0x00, 0x00], &[0; 0]),
];

const CAMERA_MANAGER: u64 = 0x20;
const ACTIVE: u64 = 0x48;
const SLOTS: u64 = 0x50;
const SLOT_SIZE: u64 = 0x90;
const FOV: u64 = 0x50;
/// `ChrCtrl`: rows R, U, F at +0x60, position at +0x90.
const PLAYER_CTRL: u64 = 0xd0;
const PLAYER_FORWARD: u64 = 0x80;
const PLAYER_POSITION: u64 = 0x90;
/// Alpha of the RGBA tint `ChrCtrl` multiplies its model by (found live on
/// 1.03; 0 hides the model and the game leaves the value alone).
const PLAYER_ALPHA: u64 = 0x228c;

#[derive(Clone, Copy)]
struct Sites {
    pid: u32,
    copy: u64,
}

static SITES: Mutex<Option<Sites>> = Mutex::new(None);

fn sites() -> Result<Sites> {
    ensure!(
        attached::game()? == Game::DarkSouls2,
        "not attached to Dark Souls II"
    );
    ensure!(
        !attached::is_32(),
        "the camera needs Scholar of the First Sin (64-bit)"
    );
    let pid = attached::pid()?.as_u32();
    let mut cached = SITES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(sites) = *cached
        && sites.pid == pid
    {
        return Ok(sites);
    }
    let sites = Sites {
        pid,
        copy: scan(&CAMERA_COPY)?,
    };
    *cached = Some(sites);
    Ok(sites)
}

fn manager() -> Result<u64> {
    sites()?;
    let manager = read_pointer(BasePointer::GameManagerImp).read_ptr(CAMERA_MANAGER)?;
    ensure!(!manager.is_null(), "camera unavailable");
    Ok(manager.into())
}

pub fn camera_address() -> Result<u64> {
    let manager = manager()?;
    let active = read::<i32>(manager + ACTIVE)?;
    ensure!((0..4).contains(&active), "camera unavailable");
    Ok(manager + SLOTS + active as u64 * SLOT_SIZE)
}

/// The game's current render camera. The aspect is the game's 16:9.
pub fn camera() -> Result<Camera> {
    let at = camera_address()?;
    let [fov, near, far] = read::<[f32; 3]>(at + FOV)?;
    read_rows(at, fov, 16. / 9., near, far)
}

/// Write pose and FoV. Only sticks while [`set_free_camera`] is on.
pub fn set_camera(
    right: [f32; 3],
    up: [f32; 3],
    forward: [f32; 3],
    position: [f32; 3],
    fov: f32,
) -> Result<()> {
    let at = camera_address()?;
    write_rows(at, at + FOV, right, up, forward, position, fov)
}

pub fn free_camera() -> Result<bool> {
    is_patched(sites()?.copy, PATCHES[0].1)
}

/// Stop (or resume) the game updating the render camera.
pub fn set_free_camera(on: bool) -> Result<()> {
    let copy = sites()?.copy;
    for (offset, original, patched) in PATCHES {
        let patched = if patched.is_empty() {
            nop(original.len())
        } else {
            patched
        };
        toggle_bytes(copy + offset, original, patched, on)?;
    }
    Ok(())
}

fn player_ctrl() -> Result<u64> {
    sites()?;
    let ctrl = read_pointer(BasePointer::GameManagerImp).read_ptr(PLAYER_CTRL)?;
    ensure!(!ctrl.is_null(), "player unavailable");
    Ok(u64::from(ctrl))
}

/// The player's position and facing angle (0 faces -Z, the camera's space).
pub fn player() -> Result<([f32; 3], f32)> {
    let at = player_ctrl()?;
    let forward = read::<[f32; 3]>(at + PLAYER_FORWARD)?;
    let position = read::<[f32; 3]>(at + PLAYER_POSITION)?;
    Ok((position, (-forward[0]).atan2(-forward[2])))
}

pub fn player_opacity() -> Result<f32> {
    let value = read::<f32>(player_ctrl()? + PLAYER_ALPHA)?;
    ensure!(
        (0.0..=1.0).contains(&value),
        "Player opacity is unavailable"
    );
    Ok(value)
}

pub fn set_player_opacity(value: f32) -> Result<()> {
    ensure!((0.0..=1.0).contains(&value), "Invalid player opacity");
    write(player_ctrl()? + PLAYER_ALPHA, value)?;
    Ok(())
}

/// Undo the free camera and the speed patch. Safe to call when nothing is
/// active.
pub fn restore() -> Result<()> {
    let camera = set_free_camera(false);
    set_game_speed(1.).and(camera)
}
