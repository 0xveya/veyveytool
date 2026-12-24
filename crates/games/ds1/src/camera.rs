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
    veyveytool_memory::{
        address::ChainReadExt,
        attached::PerAttachment,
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
    copy: u64,
    manager: u64,
}

static SITES: PerAttachment<Sites> = PerAttachment::new();

fn sites() -> Result<Sites> {
    SITES.get_or_try_init(|| {
        mem::ensure_game()?;
        Ok(Sites {
            copy: scan(&RENDER_COPY)?,
            manager: scan(&CAMERA_MANAGER)?,
        })
    })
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
    Ok(crate::travel::coords()?)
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
    operand: u64,
    normal: i32,
    custom: i32,
    seconds: u64,
}

fn frame_step() -> Result<FrameStep> {
    static STEP: PerAttachment<FrameStep> = PerAttachment::new();
    STEP.get_or_try_init(|| {
        mem::ensure_game()?;
        let operand = scan(&FRAME_DELTA)?;
        let normal = scan(&FRAME_DEFAULT)?;
        ensure!(
            read::<f32>(normal)? == 1.0 / 60.0,
            "Unexpected DSR frame time"
        );
        let seconds = mem::read_cave()?.address + 0xb00;
        Ok(FrameStep {
            operand,
            normal: i32::try_from(normal as i64 - (operand + 4) as i64)?,
            custom: i32::try_from(seconds as i64 - (operand + 4) as i64)?,
            seconds,
        })
    })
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

/// `FrpgRender`'s post filter: an override flag, then brightness RGB,
/// saturation, contrast RGB and hue, used while the flag is set.
const FILTER_ON: u64 = 0x34d;
const FILTER: u64 = 0x350;

/// A filter: brightness RGB, saturation, contrast RGB, hue.
pub type Grade = [f32; 8];

/// Hour, then the grade for it. Night is a dim blue moonlight, dawn cool
/// and pink, day close to neutral, dusk orange; midnight comes again at 24.
const GRADES: [(f32, Grade); 9] = [
    (0., [0.42, 0.52, 0.9, 0.5, 1.02, 1.02, 1.0, 0.]),
    (4.5, [0.42, 0.52, 0.9, 0.5, 1.02, 1.02, 1.0, 0.]),
    (6.5, [1.0, 0.86, 0.95, 0.8, 1.0, 1.0, 1.02, 0.]),
    (9., [1.12, 1.08, 1.02, 1.08, 1.05, 1.05, 1.05, 0.]),
    (12., [1.15, 1.12, 1.08, 1.15, 1.08, 1.08, 1.08, 0.]),
    (16., [1.15, 1.08, 1.0, 1.1, 1.06, 1.06, 1.04, 0.]),
    (18.5, [1.3, 0.82, 0.5, 1.05, 1.08, 1.05, 1.0, 0.]),
    (20., [0.7, 0.72, 1.0, 0.7, 1.02, 1.02, 1.0, 0.]),
    (21.5, [0.42, 0.52, 0.9, 0.5, 1.02, 1.02, 1.0, 0.]),
];

/// The grade for `hour`, blended between the nearest keys.
pub fn grade(hour: f32) -> Grade {
    let h = hour.rem_euclid(24.);
    let next = GRADES.iter().position(|k| k.0 > h).unwrap_or(GRADES.len());
    let (a_hour, a) = GRADES[next - 1];
    let (b_hour, b) = GRADES.get(next).copied().unwrap_or((24., GRADES[0].1));
    let t = (h - a_hour) / (b_hour - a_hour);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// What the game's filter held before [`set_light_hour`] took it, and for
/// which attachment.
static SAVED_FILTER: std::sync::Mutex<Option<(u64, u8, Grade)>> = std::sync::Mutex::new(None);

/// Grade the picture like `hour` of the day with the game's own filter, or
/// give the game its filter back with `None`. DSR has no clock or sun, so
/// this stands in for lighting without touching the game.
pub fn set_light_hour(hour: Option<f32>) -> Result<()> {
    use veyveytool_memory::attached;
    let render = crate::utility::render()?;
    let generation = attached::generation();
    let mut saved = SAVED_FILTER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match hour {
        Some(hour) => {
            ensure!(hour.is_finite(), "Invalid lighting hour");
            if saved.is_none_or(|(owner, ..)| owner != generation) {
                *saved = Some((
                    generation,
                    read::<u8>(render + FILTER_ON)?,
                    read::<Grade>(render + FILTER)?,
                ));
            }
            write(render + FILTER, grade(hour))?;
            write::<u8>(render + FILTER_ON, 1)?;
        }
        None => {
            if let Some((owner, on, filter)) = *saved
                && owner == generation
            {
                // What can't be given back stays saved for the next try.
                let switched = write::<u8>(render + FILTER_ON, on);
                write(render + FILTER, filter)?;
                switched?;
            }
            *saved = None;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grades_wrap_around_midnight_and_hit_their_keys() {
        assert_eq!(grade(0.), grade(24.));
        assert_eq!(grade(12.), GRADES[4].1);
        assert_eq!(grade(-1.), grade(23.));
        let dusk = grade(18.5);
        assert!(dusk[0] > dusk[2], "dusk is warm");
        let night = grade(2.);
        assert!(night[2] > night[0], "night is blue");
    }

    #[test]
    fn grades_blend_between_keys() {
        let half = grade(10.5);
        let (a, b) = (GRADES[3].1, GRADES[4].1);
        for i in 0..8 {
            assert!((half[i] - (a[i] + b[i]) / 2.).abs() < 1e-5);
        }
    }
}
