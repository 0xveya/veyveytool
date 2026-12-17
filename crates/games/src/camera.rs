//! Photo-mode camera controls, one table per game.
//!
//! The editor, the agent CLI and the in-game overlay all go through
//! [`for_game`], so a game's camera support lives in exactly one place. Every
//! supported game has a free camera, a HUD switch, a game speed and a way to
//! hide the player; pause and the game clock are optional and the caller
//! falls back to a zero game speed and simulated lighting.
use crate::{Game, darksouls1 as ds1, darksouls2 as ds2, darksouls3 as ds3, eldenring as er};
use anyhow::Result;
use veyveytool_game::command::{ToggleCommand, ValueCommand};
pub use veyveytool_memory::camera::Camera;

/// Camera-to-world rows right, up, forward and position.
pub type Rows = [[f32; 3]; 4];

pub struct Control<T> {
    pub read: fn() -> Result<T>,
    pub write: fn(T) -> Result<()>,
}

/// Where the overlay DLL finds the live camera on its own each frame:
/// `p = base(); for o in offsets { p = *p + o }`, rows at `p + matrix` and
/// the vertical FoV in radians at `p + fov`.
pub struct Remote {
    pub base: fn() -> Result<u64>,
    pub offsets: &'static [i32],
    pub matrix: u32,
    pub fov: i32,
}

/// The game's world clock and the sun override that leaves it alone.
pub struct Clock {
    pub read: fn() -> Result<(u8, u8, u8)>,
    pub set: fn(u8, u8, u8) -> Result<()>,
    /// Light the world for this hour, or by the clock again with `None`.
    pub light: fn(Option<f32>) -> Result<()>,
}

pub struct CameraApi {
    pub read: fn() -> Result<Camera>,
    pub write: fn(Rows, f32) -> Result<()>,
    /// Stop (or resume) the game updating its render camera.
    pub free: fn(bool) -> Result<()>,
    /// Undo every patch this game's camera module made.
    pub restore: fn() -> Result<()>,
    /// Player position in the camera's space and facing angle (0 faces -Z).
    pub player: fn() -> Result<([f32; 3], f32)>,
    pub remote: Remote,
    pub hud_hidden: Control<bool>,
    /// Game speed multiplier, 1 is normal.
    pub speed: Control<f32>,
    /// An engine pause. Without one, pause is a game speed of zero.
    pub pause: Option<Control<bool>>,
    /// The world clock. Without one, lighting is simulated.
    pub clock: Option<Clock>,
    /// Simulated lighting through the game's own color filter: grade the
    /// picture for an hour, or give the filter back with `None`. Without
    /// one (and without a clock) the overlay tints the screen.
    pub grade: Option<fn(Option<f32>) -> Result<()>>,
    pub hide_player: Hide,
}

/// Hiding the player model. `save` captures what the game had so `load` can
/// put back exactly that, never collapsing separate flags into one.
pub struct Hide {
    /// Whether hiding fades the model out, rather than making the player
    /// unseen and unheard.
    pub model: fn() -> bool,
    pub save: fn() -> Result<u32>,
    pub hide: fn() -> Result<()>,
    pub load: fn(u32) -> Result<()>,
}

/// Fade the model to nothing and put back the exact opacity it had.
macro_rules! opacity {
    ($camera:path) => {{
        use $camera as c;
        Hide {
            model: || true,
            save: || Ok(c::player_opacity()?.to_bits()),
            hide: || c::set_player_opacity(0.),
            load: |saved| c::set_player_opacity(f32::from_bits(saved)),
        }
    }};
}

/// Hidden and Silent together, each restored on its own.
macro_rules! stealth {
    ($player:path) => {{
        use $player as p;
        Hide {
            model: || false,
            save: || Ok(u32::from(p::Hidden.is()?) | u32::from(p::Silent.is()?) << 1),
            hide: || {
                p::Hidden.set(true)?;
                p::Silent.set(true)
            },
            load: |saved| {
                p::Hidden.set(saved & 1 != 0)?;
                p::Silent.set(saved & 2 != 0)
            },
        }
    }};
}

/// Games whose options keep the HUD as a byte where 0 is off and 1 is on.
macro_rules! options_hud {
    ($camera:path) => {{
        use $camera as c;
        Control {
            read: c::hud_hidden,
            write: c::set_hud_hidden,
        }
    }};
}

static DARK_SOULS_1: CameraApi = CameraApi {
    read: ds1::camera::camera,
    write: |[r, u, f, c], fov| ds1::camera::set_camera(r, u, f, c, fov),
    free: ds1::camera::set_free_camera,
    restore: ds1::camera::restore,
    player: ds1::camera::player,
    remote: Remote {
        base: ds1::camera::manager_pointer,
        offsets: &[0x10, 0],
        matrix: 0x10,
        fov: 0x50,
    },
    hud_hidden: options_hud!(ds1::camera),
    speed: Control {
        read: ds1::camera::game_speed,
        write: ds1::camera::set_game_speed,
    },
    pause: None,
    clock: None,
    grade: Some(ds1::camera::set_light_hour),
    // DSR's Hidden flag only changes enemy perception; fade the model out.
    hide_player: opacity!(ds1::camera),
};

static DARK_SOULS_2: CameraApi = CameraApi {
    read: ds2::camera::camera,
    write: |[r, u, f, c], fov| ds2::camera::set_camera(r, u, f, c, fov),
    free: ds2::camera::set_free_camera,
    restore: ds2::camera::restore,
    player: ds2::camera::player,
    // The active camera is one of four inline slots; the overlay follows the
    // slot that was active when the frame was published.
    remote: Remote {
        base: ds2::camera::camera_address,
        offsets: &[],
        matrix: 0,
        fov: 0x50,
    },
    hud_hidden: Control {
        read: || Ok(ds2::camera::hud_mode()? == ds2::camera::HUD_OFF),
        write: ds2::camera::set_hud_hidden,
    },
    speed: Control {
        read: ds2::camera::game_speed,
        write: ds2::camera::set_game_speed,
    },
    pause: None,
    clock: None,
    grade: None,
    hide_player: opacity!(ds2::camera),
};

/// Model opacity on DS3 1.13+, Hidden and Silent on older patches.
const DS3_HIDE: Hide = {
    const MODEL: Hide = opacity!(ds3::camera);
    const STEALTH: Hide = stealth!(ds3::player);
    fn pick() -> &'static Hide {
        if ds3::camera::model_hide_supported() {
            &MODEL
        } else {
            &STEALTH
        }
    }
    Hide {
        model: ds3::camera::model_hide_supported,
        save: || (pick().save)(),
        hide: || (pick().hide)(),
        load: |saved| (pick().load)(saved),
    }
};

static DARK_SOULS_3: CameraApi = CameraApi {
    read: ds3::camera::camera,
    write: |[r, u, f, c], fov| ds3::camera::set_camera(r, u, f, c, fov),
    free: ds3::camera::set_free_camera,
    restore: ds3::camera::restore,
    player: ds3::camera::player,
    remote: Remote {
        base: ds3::camera::manager_pointer,
        offsets: &[0x08, 0],
        matrix: 0x10,
        fov: 0x50,
    },
    hud_hidden: options_hud!(ds3::camera),
    speed: Control {
        read: || Ok(ds3::utility::GameSpeed.get()?),
        write: |v| ds3::utility::GameSpeed.set(v),
    },
    pause: None,
    clock: None,
    grade: None,
    hide_player: DS3_HIDE,
};

static ELDEN_RING: CameraApi = CameraApi {
    read: er::camera::camera,
    write: |[r, u, f, c], fov| er::camera::set_camera(r, u, f, c, fov),
    free: er::camera::set_free_camera,
    restore: er::camera::restore,
    player: || Ok((er::player::physics_coords()?, er::player::map_angle()?)),
    remote: Remote {
        base: er::camera::manager_pointer,
        offsets: &[0x08, 0],
        matrix: 0x10,
        fov: 0x50,
    },
    hud_hidden: options_hud!(er::camera),
    speed: Control {
        read: || Ok(er::utility::GameSpeed.get()?),
        write: |v| er::utility::GameSpeed.set(v),
    },
    pause: Some(Control {
        read: er::camera::paused,
        write: er::camera::set_paused,
    }),
    clock: Some(Clock {
        read: er::camera::clock,
        set: er::camera::set_clock,
        light: er::camera::set_sun_hour,
    }),
    grade: None,
    hide_player: stealth!(er::player),
};

/// The game's camera controls, or `None` when it has no free camera yet.
pub fn for_game(game: Game) -> Option<&'static CameraApi> {
    match game {
        Game::DarkSouls1 => Some(&DARK_SOULS_1),
        Game::DarkSouls2 => Some(&DARK_SOULS_2),
        Game::DarkSouls3 => Some(&DARK_SOULS_3),
        Game::EldenRing => Some(&ELDEN_RING),
        Game::Bloodborne => None,
    }
}
