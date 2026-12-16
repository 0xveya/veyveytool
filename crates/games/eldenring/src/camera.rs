//! Photo-mode camera primitives: take the render camera away from the game,
//! pause the engine, hide the HUD and override the sun and clock.
//!
//! Every site is found by an AOB scan of the running image (the patterns have
//! been stable since 1.02) and checked against its expected original bytes
//! before it is patched, so a game update fails loudly instead of corrupting
//! code. Turning a feature off restores the original bytes.
//!
//! The camera is `CSCameraImp` (`mgr`): `mgr+0x08` is the current
//! `CSPersCam`, whose camera-to-world rows R, U, F and position C are four
//! f32x4 at +0x10..+0x50 (left-handed, +Y up, +Z forward), followed by the
//! vertical FoV in radians, aspect, near and far. The game refreshes that
//! camera from its source cameras in one copy routine; free camera NOPs the
//! routine's FoV and row stores so writes from the tool stick, while aspect,
//! near and far still follow resolution changes.
use {
    crate::{
        offsets::{code_cave::CaveAddr, module_offsets::BasePointer},
        resources::ASM,
    },
    anyhow::{Result, bail, ensure},
    std::sync::Mutex,
    veyveytool_memory::{
        aob_scanner::pattern::{AddressingMode, AobScan},
        attached,
        camera::{is_patched, read_camera, scan, toggle_bytes, toggle_stores, write_camera},
        sys::{install_hook, read, write, write_bytes},
    },
};

const CAMERA_COPY: AobScan = AobScan {
    name: "CameraCopy",
    pattern: "8b 41 28 4c 8b c9 a8 20 74 ? 48 8b 51 20 4c 8b 41 08",
    scan_origin: 0x3bb3e0,
    offset: 0,
    scan_mode: AddressingMode::Absolute,
};

const CAMERA_MANAGER: AobScan = AobScan {
    name: "CameraManager",
    pattern: "48 8b 0d ? ? ? ? 48 8d 97 e0 00 00 00 e8 ? ? ? ? 90",
    scan_origin: 0x29964a,
    offset: 3,
    scan_mode: AddressingMode::Relative {
        bytes_to_next_instr: 4,
    },
};

const ENGINE_PAUSE: AobScan = AobScan {
    name: "EnginePause",
    pattern: "c1 e8 12 a8 01 ? ? 48 8b 0d ? ? ? ? c6 05 ? ? ? ? 01 48 85 c9 74 05",
    scan_origin: 0x555778,
    offset: 5,
    scan_mode: AddressingMode::Absolute,
};

const HUD_OPACITY: AobScan = AobScan {
    name: "HudOpacity",
    pattern: "41 0f 28 00 48 8b c2 41 0f 28 48 ? 0f 29 02 0f 29 4a",
    scan_origin: 0x1163c40,
    offset: 0,
    scan_mode: AddressingMode::Absolute,
};

/// The same getter after [`set_hud_hidden`], for a tool that attaches later.
const HUD_OPACITY_HIDDEN: AobScan = AobScan {
    name: "HudOpacityHidden",
    pattern: "0f 57 c0 48 89 d0 0f 29 02 0f 29 42 10 c3 02 0f 29 4a 10 c3",
    scan_origin: 0x1163c40,
    offset: 0,
    scan_mode: AddressingMode::Absolute,
};

const SUN_HOUR_WRITE: AobScan = AobScan {
    name: "SunHourWrite",
    pattern: "? ? ? ? ? ? ? 48 8d 54 24 10 48 0f 46 c2 8b 00 89 81 04 01 00 00",
    scan_origin: 0xab9138,
    offset: 0,
    scan_mode: AddressingMode::Absolute,
};

/// (offset from the copy routine, original store). Two branches copy a
/// source camera into the current one; both get their FoV and row stores
/// replaced with NOPs of the same length.
const CAMERA_STORES: [(u64, &[u8]); 10] = [
    (0x15, &[0x41, 0x89, 0x40, 0x50]),
    (0x32, &[0x41, 0x0f, 0x29, 0x40, 0x10]),
    (0x3b, &[0x41, 0x0f, 0x29, 0x48, 0x20]),
    (0x44, &[0x41, 0x0f, 0x29, 0x40, 0x30]),
    (0x4d, &[0x41, 0x0f, 0x29, 0x48, 0x40]),
    (0x78, &[0x89, 0x42, 0x50]),
    (0x91, &[0x0f, 0x29, 0x42, 0x10]),
    (0x99, &[0x0f, 0x29, 0x4a, 0x20]),
    (0xa1, &[0x0f, 0x29, 0x42, 0x30]),
    (0xa9, &[0x0f, 0x29, 0x4a, 0x40]),
];
const PAUSE_ORIGINAL: [u8; 2] = [0x74, 0x3e];
const PAUSE_PATCHED: [u8; 2] = [0x90, 0x90];
const HUD_ORIGINAL: [u8; 14] = [
    0x41, 0x0f, 0x28, 0x00, 0x48, 0x8b, 0xc2, 0x41, 0x0f, 0x28, 0x48, 0x10, 0x0f, 0x29,
];
/// xorps xmm0, xmm0; mov rax, rdx; movaps [rdx], xmm0; movaps [rdx+0x10], xmm0; ret
const HUD_HIDDEN: [u8; 14] = [
    0x0f, 0x57, 0xc0, 0x48, 0x89, 0xd0, 0x0f, 0x29, 0x02, 0x0f, 0x29, 0x42, 0x10, 0xc3,
];
const SUN_ORIGINAL: [u8; 7] = [0xc6, 0x81, 0x00, 0x01, 0x00, 0x00, 0x01];

/// `WorldAreaTimeImpl`: packed clock at +0x08, pending hour/minute/second
/// request at +0x28 (-1 when idle), non-zero +0x114 blocks requests.
mod world_area_time {
    pub const PACKED: i32 = 0x08;
    pub const REQUEST: i32 = 0x28;
    pub const BLOCKED: i32 = 0x114;
}
const SUN_HOUR: i32 = 0x104;
const SUN_DIRTY: i32 = 0x100;

#[derive(Clone, Copy)]
struct Sites {
    base: u64,
    copy: u64,
    manager: u64,
    pause: u64,
    hud: u64,
    sun: u64,
}

static SITES: Mutex<Option<Sites>> = Mutex::new(None);

fn sites() -> Result<Sites> {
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
        manager: scan(&CAMERA_MANAGER)?,
        pause: scan(&ENGINE_PAUSE)?,
        hud: scan(&HUD_OPACITY).or_else(|_| scan(&HUD_OPACITY_HIDDEN))?,
        sun: scan(&SUN_HOUR_WRITE)?,
    };
    *cached = Some(sites);
    Ok(sites)
}

pub use veyveytool_memory::camera::Camera;

/// Address of the static pointer to `CSCameraImp`; the live `CSPersCam` is
/// at `*(*pointer + 0x08)`. For overlays that follow the camera themselves.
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
    toggle_stores(sites()?.copy, &CAMERA_STORES, on)
}

pub fn paused() -> Result<bool> {
    is_patched(sites()?.pause, &PAUSE_ORIGINAL)
}

/// The engine pause the tutorial pop-ups use: simulation, animation, cloth
/// and particles all stop, the renderer keeps running.
pub fn set_paused(on: bool) -> Result<()> {
    toggle_bytes(sites()?.pause, &PAUSE_ORIGINAL, &PAUSE_PATCHED, on)
}

pub fn hud_hidden() -> Result<bool> {
    is_patched(sites()?.hud, &HUD_ORIGINAL)
}

pub fn set_hud_hidden(on: bool) -> Result<()> {
    toggle_bytes(sites()?.hud, &HUD_ORIGINAL, &HUD_HIDDEN, on)
}

fn sun_hook_installed(sites: Sites) -> Result<bool> {
    is_patched(sites.sun, &SUN_ORIGINAL)
}

fn install_sun_hook(sites: Sites) -> Result<()> {
    if sun_hook_installed(sites)? {
        return Ok(());
    }
    let current = read::<[u8; 7]>(sites.sun)?;
    ensure!(
        current == SUN_ORIGINAL,
        "unexpected code at {:#x}; unsupported game version",
        sites.sun
    );
    let code = CaveAddr::CameraSunHook;
    let mut fun = ASM.get_function("camera_sun_hook");
    fun.patch_rel32("sun_object", code, CaveAddr::CameraSunObject, 4);
    fun.patch_rel32("sun_override", code, CaveAddr::CameraSunOverride, 5);
    fun.patch_rel32("sun_hour", code, CaveAddr::CameraSunHour, 4);
    write::<u64>(CaveAddr::CameraSunObject, 0)?;
    install_hook(&fun.bytes, code, sites.sun, 7)?;
    Ok(())
}

/// The hour (0..24) the sky and sun are lit for, once the game has set it
/// at least once since the override hook went in.
pub fn sun_hour() -> Result<Option<f32>> {
    let sites = sites()?;
    if !sun_hook_installed(sites)? {
        return Ok(None);
    }
    let object = read::<u64>(CaveAddr::CameraSunObject)?;
    if object == 0 {
        return Ok(None);
    }
    Ok(Some(read::<f32>(object + SUN_HOUR as u64)?))
}

/// Light the world as if it were `hour` (0..24) without changing the game's
/// clock, or follow the clock again with `None`.
pub fn set_sun_hour(hour: Option<f32>) -> Result<()> {
    let sites = sites()?;
    match hour {
        Some(hour) => {
            ensure!(
                (0.0..=24.0).contains(&hour),
                "hour must be between 0 and 24"
            );
            install_sun_hook(sites)?;
            write::<f32>(CaveAddr::CameraSunHour, hour)?;
            write::<u8>(CaveAddr::CameraSunOverride, 1)?;
            let object = read::<u64>(CaveAddr::CameraSunObject)?;
            if object != 0 {
                write::<f32>(object + SUN_HOUR as u64, hour)?;
                write::<u8>(object + SUN_DIRTY as u64, 1)?;
            }
        }
        None => {
            if sun_hook_installed(sites)? {
                write::<u8>(CaveAddr::CameraSunOverride, 0)?;
                write_bytes(sites.sun, &SUN_ORIGINAL)?;
            }
        }
    }
    Ok(())
}

fn world_area_time() -> Result<u64> {
    let at = read::<u64>(BasePointer::WorldAreaTimeImpl)?;
    ensure!(at != 0, "clock unavailable");
    Ok(at)
}

/// The in-game clock as (hour, minute, second).
pub fn clock() -> Result<(u8, u8, u8)> {
    let packed = read::<u64>(world_area_time()? + world_area_time::PACKED as u64)?;
    Ok((
        ((packed >> 34) & 31) as u8,
        ((packed >> 39) & 63) as u8,
        ((packed >> 45) & 63) as u8,
    ))
}

/// Ask the game to set its clock. It applies on the next update; NPC
/// schedules and night-only events follow, the lighting fades over.
pub fn set_clock(hour: u8, minute: u8, second: u8) -> Result<()> {
    ensure!(hour < 24 && minute < 60 && second < 60, "invalid time");
    let at = world_area_time()?;
    if read::<u32>(at + world_area_time::BLOCKED as u64)? != 0 {
        bail!("the game is not accepting a time change right now");
    }
    write::<[i32; 3]>(
        at + world_area_time::REQUEST as u64,
        [hour as i32, minute as i32, second as i32],
    )?;
    Ok(())
}

/// Undo every patch this module made. Safe to call when nothing is active.
pub fn restore() -> Result<()> {
    let mut first_error = None;
    let mut keep = |result: Result<()>| {
        if let Err(error) = result {
            first_error.get_or_insert(error);
        }
    };
    keep(set_free_camera(false));
    keep(set_paused(false));
    keep(set_hud_hidden(false));
    keep(set_sun_hour(None));
    first_error.map_or(Ok(()), Err)
}
