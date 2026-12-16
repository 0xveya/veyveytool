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
    std::sync::Mutex,
    veyveytool_memory::{
        address::ChainReadExt,
        aob_scanner::pattern::{AddressingMode, AobScan},
        attached,
        camera::{is_patched, read_camera, scan, toggle_bytes, write_camera},
        game_version::Game,
        sys::{read, read_pointer, write},
    },
};

pub use veyveytool_memory::camera::Camera;

/// `SprjCameraImp` update: `push rdi; sub rsp,60h; mov eax,[rcx+28h];
/// mov rdi,rcx; test al,20h; jz …; mov rcx,[rcx+20h]; …`. The patched bytes
/// are wildcarded so the scan also finds an active free camera.
const CAMERA_UPDATE: AobScan = AobScan {
    name: "CameraUpdate",
    pattern: "40 57 48 83 ec 60 ? ? ? ? ? ? ? ? ? ? 48 8b 49 20 48 89 5c 24 70 48 8b 5f 08",
    scan_origin: 0x989f90,
    offset: 6,
    scan_mode: AddressingMode::Absolute,
};

const CAMERA_MANAGER: AobScan = AobScan {
    name: "CameraManager",
    pattern: "48 8b 0d ? ? ? ? 48 8d 97 d0 00 00 00 e8 ? ? ? ? 90",
    scan_origin: 0x93afd7,
    offset: 3,
    scan_mode: AddressingMode::Relative {
        bytes_to_next_instr: 4,
    },
};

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
const ANGLE: u64 = 0x74;
const POSITION: u64 = 0x80;

#[derive(Clone, Copy)]
struct Sites {
    base: u64,
    update: u64,
    manager: u64,
}

static SITES: Mutex<Option<Sites>> = Mutex::new(None);

fn sites() -> Result<Sites> {
    ensure!(
        attached::game()? == Game::DarkSouls3,
        "not attached to Dark Souls III"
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
        update: scan(&CAMERA_UPDATE)?,
        manager: scan(&CAMERA_MANAGER)?,
    };
    *cached = Some(sites);
    Ok(sites)
}

/// Address of the static pointer to `SprjCameraImp`; the live camera is at
/// `*(*pointer + 0x08)`. For overlays that follow the camera themselves.
pub fn manager_pointer() -> Result<u64> {
    Ok(sites()?.manager)
}

fn camera_address() -> Result<u64> {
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

/// The player's position and facing angle (0 faces -Z, the camera's space).
pub fn player() -> Result<([f32; 3], f32)> {
    let physics = read_pointer(BasePointer::WorldChrManImp)
        .read_ptr(0x80)
        .read_ptr(modules_offset())
        .read_ptr(PHYSICS)?;
    ensure!(!physics.is_null(), "player unavailable");
    let at = u64::from(physics);
    Ok((read::<[f32; 3]>(at + POSITION)?, read::<f32>(at + ANGLE)?))
}

/// Undo every patch this module made. Safe to call when nothing is active.
pub fn restore() -> Result<()> {
    set_free_camera(false)
}
