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

veyveytool_game_macros::addresses!("src/camera.tsv");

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
    pid: u32,
    copy: u64,
    manager: u64,
}

static SITES: Mutex<Option<Sites>> = Mutex::new(None);

fn sites() -> Result<Sites> {
    mem::ensure_game()?;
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
        copy: scan(&RENDER_COPY)?,
        manager: scan(&CAMERA_MANAGER)?,
    };
    *cached = Some(sites);
    Ok(sites)
}

pub fn camera_address() -> Result<u64> {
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
/// Undo the free camera and the speed patch.
pub fn restore() -> Result<()> {
    let camera = set_free_camera(false);
    set_game_speed(1.).and(camera)
}

/// Address of the static pointer to the camera manager; the live camera is
/// at `*(*pointer + 0x10)`. For overlays that follow the camera themselves.
pub fn manager_pointer() -> Result<u64> {
    Ok(sites()?.manager)
}
// DSR passes a fixed 1/60 s step to the game managers. Only redirect the
// main loop's load. Other systems share the original constant.
#[derive(Clone, Copy)]
struct FrameStep {
    pid: u32,
    operand: u64,
    normal: i32,
    custom: i32,
    seconds: u64,
}

fn frame_step() -> Result<FrameStep> {
    static STEP: Mutex<Option<FrameStep>> = Mutex::new(None);
    mem::ensure_game()?;
    let pid = attached::pid()?.as_u32();
    let mut cached = STEP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(step) = *cached
        && step.pid == pid
    {
        return Ok(step);
    }
    let operand = scan(&FRAME_DELTA)?;
    let normal = scan(&FRAME_DEFAULT)?;
    ensure!(
        read::<f32>(normal)? == 1.0 / 60.0,
        "Unexpected DSR frame time"
    );
    let seconds = mem::read_cave()?.address + 0xb00;
    let step = FrameStep {
        pid,
        operand,
        normal: i32::try_from(normal as i64 - (operand + 4) as i64)?,
        custom: i32::try_from(seconds as i64 - (operand + 4) as i64)?,
        seconds,
    };
    *cached = Some(step);
    Ok(step)
}

impl FrameStep {
    fn active(self) -> Result<bool> {
        let current = read::<i32>(self.operand)?;
        ensure!(
            current == self.normal || current == self.custom,
            "Unexpected DSR frame time source"
        );
        Ok(current == self.custom)
    }
}

pub fn game_speed() -> Result<f32> {
    let step = frame_step()?;
    if !step.active()? {
        return Ok(1.);
    }
    let speed = read::<f32>(step.seconds)? * 60.;
    ensure!((0.0..=5.0).contains(&speed), "Unexpected DSR game speed");
    Ok(speed)
}

pub fn set_game_speed(speed: f32) -> Result<()> {
    ensure!((0.0..=5.0).contains(&speed), "Invalid DSR game speed");
    let step = frame_step()?;
    let active = step.active()?;
    if speed == 1. {
        if active {
            write(step.operand, step.normal)?;
        }
    } else {
        write(step.seconds, speed / 60.)?;
        if !active {
            write(step.operand, step.custom)?;
        }
    }
    Ok(())
}
/// The player model's fade multiplier. Hidden and Silent affect enemy perception.
pub fn player_opacity() -> Result<f32> {
    let value = read::<f32>(crate::player::pointer()? + crate::offsets::low(0x328))?;
    ensure!(
        (0.0..=1.0).contains(&value),
        "Player opacity is unavailable"
    );
    Ok(value)
}

pub fn set_player_opacity(value: f32) -> Result<()> {
    ensure!((0.0..=1.0).contains(&value), "Invalid player opacity");
    write(
        crate::player::pointer()? + crate::offsets::low(0x328),
        value,
    )?;
    Ok(())
}
