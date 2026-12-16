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
        aob_scanner::pattern::{AddressingMode, AobScan},
        attached,
        camera::{is_patched, nop, read_rows, scan, toggle_bytes, write_rows},
        game_version::Game,
        sys::{read, read_pointer},
    },
};

pub use veyveytool_memory::camera::Camera;

/// The manager's per-frame copy of the operator matrix: the four stack
/// stores before `lea rcx,[rdi+50h]; lea rdx,[rbp-69h]; …; add rcx,rax`.
/// Patched bytes are wildcarded so the scan also finds an active free camera.
const CAMERA_COPY: AobScan = AobScan {
    name: "CameraCopy",
    pattern: "0f 28 05 ? ? ? ? 66 0f 7f 4d a7 48 c1 e0 04 ? ? ? ? 48 8d 55 97 0f 28 0d ? ? ? ? \
              66 0f 7f 45 b7 ? ? ? 66 0f 7f 4d c7 0f 28 53 20 0f 28 4b 30",
    scan_origin: 0x49297b,
    offset: 0x10,
    scan_mode: AddressingMode::Absolute,
};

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

#[derive(Clone, Copy)]
struct Sites {
    base: u64,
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
    let base = attached::module_base();
    let mut cached = SITES.lock().unwrap();
    if let Some(sites) = *cached
        && sites.base == base
    {
        return Ok(sites);
    }
    let sites = Sites {
        base,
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

fn camera_address() -> Result<u64> {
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

/// The player's position and facing angle (0 faces -Z, the camera's space).
pub fn player() -> Result<([f32; 3], f32)> {
    sites()?;
    let ctrl = read_pointer(BasePointer::GameManagerImp).read_ptr(PLAYER_CTRL)?;
    ensure!(!ctrl.is_null(), "player unavailable");
    let at = u64::from(ctrl);
    let forward = read::<[f32; 3]>(at + PLAYER_FORWARD)?;
    let position = read::<[f32; 3]>(at + PLAYER_POSITION)?;
    Ok((position, (-forward[0]).atan2(-forward[2])))
}

/// Undo every patch this module made. Safe to call when nothing is active.
pub fn restore() -> Result<()> {
    set_free_camera(false)
}
