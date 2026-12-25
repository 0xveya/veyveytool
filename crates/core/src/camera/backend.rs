//! FromSoftware cameras use +Z forward. Mirror world Z (including player
//! coordinates), then negate the look column since the lens looks down -Z.
//! Every supported game keeps its render camera in the same layout; the
//! per-game sites and extras come from [`veyveytool_games::camera`].
use super::*;
use anyhow::Context as _;
use std::time::{Duration, Instant};
use veyveytool_games::{
    Game, attached,
    camera::{self as api, CameraApi},
};

fn mirror(v: Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, -v.z)
}

fn basis(c: api::Camera) -> Mat3 {
    Mat3::from_cols(
        mirror(c.right.into()),
        mirror(c.up.into()),
        -mirror(c.forward.into()),
    )
}

fn read_pose(c: api::Camera) -> Result<Pose> {
    let matrix = basis(c);
    ensure!(
        (matrix.determinant() - 1.).abs() < 0.01 && c.fov > 0.,
        "Camera is not ready"
    );
    Ok(Pose {
        position: mirror(c.position.into()),
        orientation: Quat::from_mat3(&matrix).normalize(),
        fov: c.fov,
    })
}

fn rows(p: Pose) -> [[f32; 3]; 4] {
    [
        p.orientation * Vec3::X,
        p.orientation * Vec3::Y,
        p.orientation * Vec3::NEG_Z,
        p.position,
    ]
    .map(|v| mirror(v).to_array())
}

/// `error`, and what couldn't be put back after it.
fn with_undo(error: anyhow::Error, undone: Result<()>) -> anyhow::Error {
    match undone {
        Ok(()) => error,
        Err(undo) => anyhow::anyhow!("{error:#}. Not everything could be put back: {undo:#}"),
    }
}

/// The player riding along with the camera.
struct Carry {
    /// Player minus camera position when noclip started, in camera space.
    offset: Vec3,
    /// The last position written, in game space.
    last: [f32; 3],
}

/// A player further than this from where noclip last put it has been moved
/// by the game: a load, a warp or a death.
const CARRY_SLIP: f32 = 12.;

pub(super) struct Backend {
    mock: bool,
    pub game: Game,
    api: Option<&'static CameraApi>,
    pub caps: Capabilities,
    pub controls: Controls,
    pub input: Input,
    pub blocked: Option<Device>,
    pub markers: Vec<Marker>,
    /// What the game had before the camera changed it. Kept until the game
    /// has it back, so what failed is tried again.
    original_speed: Option<f32>,
    original_hud: Option<bool>,
    original_stealth: Option<u32>,
    original_model: Option<u32>,
    original_noclip: Option<u32>,
    /// Where the player stood before the first move to the camera.
    player_home: Option<[f32; 3]>,
    noclip: Option<Carry>,
    repause: Option<Instant>,
    aspect: f32,
    #[cfg(feature = "overlay")]
    pub overlay: Option<super::overlay::GameOverlay>,
}

/// A full-screen tint that stands in for the sun in games without a
/// lighting override: warm at dawn and dusk, dark blue at night, none at
/// midday. RGBA.
#[cfg_attr(not(feature = "overlay"), allow(dead_code))]
pub fn simulated_light(hour: f32) -> Option<[u8; 4]> {
    let h = hour.rem_euclid(24.);
    // (hour, r, g, b, alpha), interpolated around the clock.
    const KEYS: [(f32, f32, f32, f32, f32); 7] = [
        (0., 10., 18., 60., 150.),
        (5., 20., 28., 80., 120.),
        (7., 255., 150., 80., 60.),
        (10., 255., 240., 220., 0.),
        (16., 255., 240., 220., 0.),
        (18.5, 255., 120., 60., 70.),
        (21., 10., 18., 60., 140.),
    ];
    // The first key is at midnight, so `h` always has one before it; after
    // the last key, blend back to midnight's.
    let n = KEYS.iter().position(|k| k.0 > h).unwrap_or(KEYS.len());
    let a = KEYS[n - 1];
    let b = match KEYS.get(n) {
        Some(&b) => b,
        None => (24., KEYS[0].1, KEYS[0].2, KEYS[0].3, KEYS[0].4),
    };
    let t = (h - a.0) / (b.0 - a.0);
    let mix = |x: f32, y: f32| (x + (y - x) * t).round() as u8;
    let alpha = mix(a.4, b.4);
    (alpha > 0).then(|| [mix(a.1, b.1), mix(a.2, b.2), mix(a.3, b.3), alpha])
}

impl Backend {
    pub fn new(game: Game, mock: bool) -> Self {
        let caps = Capabilities::of(game).unwrap_or_default();
        let api = api::for_game(game);
        Self {
            mock,
            game,
            api,
            caps,
            controls: Controls {
                clock: api.and_then(|a| a.clock.as_ref()).map(|_| (12, 0)),
                model_available: api
                    .and_then(|a| a.hide_model.as_ref())
                    .is_some_and(|h| mock || (h.available)()),
                ..Controls::default()
            },
            input: Input::default(),
            blocked: None,
            markers: Vec::new(),
            original_speed: None,
            original_hud: None,
            original_stealth: None,
            original_model: None,
            original_noclip: None,
            player_home: None,
            noclip: None,
            repause: None,
            aspect: 16. / 9.,
            #[cfg(feature = "overlay")]
            overlay: (!mock).then(|| super::overlay::GameOverlay::new(game)),
        }
    }

    /// The game's camera table, unless running against no game at all.
    fn live(&self) -> Result<Option<&'static CameraApi>> {
        if self.mock {
            return Ok(None);
        }
        self.api
            .context("No camera support for this game")
            .map(Some)
    }

    /// Give the game everything back, including the time of day.
    pub fn restore(&mut self) -> Result<()> {
        let camera = self.release_camera();
        let sun = self.release_sun();
        let patches = match self.live()? {
            Some(api) => (api.restore)(),
            None => Ok(()),
        };
        camera.and(sun).and(patches)
    }

    fn release_sun(&mut self) -> Result<()> {
        self.controls.sun = None;
        let Some(api) = self.live()? else {
            return Ok(());
        };
        match (&api.clock, api.grade) {
            (Some(clock), _) => (clock.light)(None),
            (None, Some(grade)) => grade(None),
            (None, None) => Ok(()),
        }
    }

    /// Turn the free camera off: the game gets its camera, pause, HUD, speed
    /// and player back. A time-of-day override stays until it is released,
    /// so lighting a scene survives switching the camera off and on.
    fn release_camera(&mut self) -> Result<()> {
        self.repause = None;
        self.blocked = None;
        self.markers.clear();
        #[cfg(feature = "overlay")]
        if let Some(overlay) = &mut self.overlay {
            overlay.release();
        }
        let mut result = self.stop_noclip();
        let mut paused = false;
        if let Some(api) = self.live()? {
            if let Some(pause) = &api.pause
                && self.controls.paused
            {
                let resumed = (pause.write)(false);
                paused = resumed.is_err();
                result = result.and(resumed);
            }
            if let Some(hidden) = self.original_hud {
                let shown = (api.hud_hidden.write)(hidden);
                if shown.is_ok() {
                    self.original_hud = None;
                }
                result = result.and(shown);
            }
            result = result.and((api.free)(false));
        }
        self.controls.paused = false;
        let speed = self.restore_speed();
        let flags = self.restore_flags();
        self.controls = Controls {
            paused,
            stealth: self.controls.stealth,
            model_hidden: self.controls.model_hidden,
            clock: self.controls.clock,
            sun: self.controls.sun,
            model_available: self.controls.model_available,
            player_moved: self.player_home.is_some(),
            ..Controls::default()
        };
        result.and(speed).and(flags)
    }

    /// Whether pause is a zero game speed rather than an engine pause.
    fn speed_pause(&self) -> bool {
        self.api.is_some_and(|a| a.pause.is_none())
    }

    /// Write the speed the controls ask for: zero while a speed pause holds,
    /// the override when one is on, otherwise what the game had.
    fn apply_speed(&mut self) -> Result<()> {
        let Some(api) = self.live()? else {
            return Ok(());
        };
        let wanted = if self.controls.paused && self.speed_pause() {
            Some(0.)
        } else if self.controls.speed_enabled {
            Some(self.controls.speed)
        } else {
            None
        };
        match (wanted, self.original_speed) {
            (Some(speed), original) => {
                if original.is_none() {
                    // A stopped game was left paused by a crash; resume it.
                    let current = (api.speed.read)()?;
                    self.original_speed = Some(if current > 0. { current } else { 1. });
                }
                (api.speed.write)(speed)
            }
            (None, Some(original)) => {
                (api.speed.write)(original)?;
                self.original_speed = None;
                Ok(())
            }
            (None, None) => Ok(()),
        }
    }

    fn restore_speed(&mut self) -> Result<()> {
        self.controls.speed_enabled = false;
        if !self.speed_pause() || !self.controls.paused {
            return self.apply_speed();
        }
        Ok(())
    }

    /// Move the player to `position` (camera space), remembering where it
    /// stood the first time so [`Self::player_back`] can return it.
    pub fn player_to(&mut self, position: Vec3) -> Result<()> {
        ensure!(self.caps.move_player, "This game can't move the player yet");
        let target = mirror(position).to_array();
        if let Some(api) = self.live()? {
            let mover = api
                .move_player
                .context("This game can't move the player yet")?;
            let home = match self.player_home {
                Some(home) => home,
                None => (api.player)()?.0,
            };
            mover(target)?;
            self.player_home = Some(home);
        } else {
            self.player_home.get_or_insert([0.; 3]);
        }
        // Noclip carries on from the camera itself.
        if let Some(carry) = &mut self.noclip {
            carry.offset = Vec3::ZERO;
            carry.last = target;
        }
        self.controls.player_moved = true;
        Ok(())
    }

    pub fn player_back(&mut self) -> Result<()> {
        let home = self.player_home.context("The player hasn't been moved")?;
        self.stop_noclip()?;
        if let Some(api) = self.live()? {
            let mover = api
                .move_player
                .context("This game can't move the player yet")?;
            mover(home)?;
        }
        self.player_home = None;
        self.controls.player_moved = false;
        Ok(())
    }

    /// Start or stop carrying the player with the camera at `camera`.
    pub fn set_noclip(&mut self, enabled: bool, camera: Vec3) -> Result<()> {
        if !enabled {
            return self.stop_noclip();
        }
        ensure!(self.caps.noclip, "This game can't noclip yet");
        if self.noclip.is_some() {
            return Ok(());
        }
        let carry = match self.live()? {
            Some(api) => {
                let hold = api.noclip.as_ref().context("This game can't noclip yet")?;
                let position = (api.player)()?.0;
                if self.original_noclip.is_none() {
                    self.original_noclip = Some((hold.save)()?);
                }
                if let Err(error) = (hold.hide)() {
                    return Err(with_undo(error, self.stop_noclip()));
                }
                self.player_home.get_or_insert(position);
                Carry {
                    offset: mirror(position.into()) - camera,
                    last: position,
                }
            }
            None => {
                self.player_home.get_or_insert([0.; 3]);
                Carry {
                    offset: Vec3::ZERO,
                    last: [0.; 3],
                }
            }
        };
        self.noclip = Some(carry);
        self.controls.noclip = true;
        self.controls.player_moved = true;
        Ok(())
    }

    /// Give the game its noclip switches back; the player stays put.
    fn stop_noclip(&mut self) -> Result<()> {
        self.controls.noclip = false;
        self.noclip = None;
        if let Some(saved) = self.original_noclip
            && let Some(hold) = self.live()?.and_then(|a| a.noclip.as_ref())
        {
            (hold.load)(saved)?;
        }
        self.original_noclip = None;
        Ok(())
    }

    /// Keep the player at the camera, as it was when noclip started.
    pub fn carry(&mut self, camera: Vec3) -> Result<()> {
        let (Some(carry), Some(api)) = (&self.noclip, self.live()?) else {
            return Ok(());
        };
        let target = mirror(camera + carry.offset).to_array();
        let step = (|| {
            let current = Vec3::from((api.player)()?.0);
            ensure!(
                current.distance(carry.last.into()) < CARRY_SLIP,
                "Noclip stopped: the player was moved"
            );
            // Every frame, even standing still: a game without a gravity
            // switch pulls the player down in between.
            (api.move_player
                .context("This game can't move the player yet")?)(target)
        })();
        match step {
            Ok(()) => {
                if let Some(carry) = &mut self.noclip {
                    carry.last = target;
                }
                Ok(())
            }
            Err(error) => Err(with_undo(error, self.stop_noclip())),
        }
    }

    fn restore_flags(&mut self) -> Result<()> {
        let stealth = self.restore_hide(Effect::Stealth);
        self.restore_hide(Effect::HiddenModel).and(stealth)
    }

    /// The game's way of doing `effect` and the state saved before it.
    fn hide_slot(&mut self, effect: Effect) -> (Option<&'static api::Hide>, &mut Option<u32>) {
        let api = self.api;
        match effect {
            Effect::HiddenModel => (
                api.and_then(|a| a.hide_model.as_ref()),
                &mut self.original_model,
            ),
            _ => (api.map(|a| &a.stealth), &mut self.original_stealth),
        }
    }

    fn restore_hide(&mut self, effect: Effect) -> Result<()> {
        let live = self.live()?.is_some();
        let (hide, saved) = self.hide_slot(effect);
        if let (true, Some(hide), Some(saved)) = (live, hide, *saved) {
            (hide.load)(saved)?;
        }
        *saved = None;
        match effect {
            Effect::HiddenModel => self.controls.model_hidden = false,
            _ => self.controls.stealth = false,
        }
        Ok(())
    }

    pub fn refresh(&mut self) {
        if let Ok(Some(clock)) = self.live().map(|a| a.and_then(|a| a.clock.as_ref())) {
            self.controls.clock = (clock.read)().ok().map(|(h, m, _)| (h, m));
        }
    }

    pub fn clock(&mut self, h: u8, m: u8) -> Result<()> {
        ensure!(
            !self.caps.simulated_lighting,
            "This game has no world clock; its lighting is simulated"
        );
        ensure!(h < 24 && m < 60, "Use a time from 00:00 to 23:59");
        if let Some(clock) = self.live()?.and_then(|a| a.clock.as_ref()) {
            (clock.set)(h, m, 0)?;
        }
        self.controls.clock = Some((h, m));
        Ok(())
    }

    /// The overlay's state for the UI and agents.
    pub fn overlay_status(&self) -> Option<String> {
        #[cfg(feature = "overlay")]
        return self.overlay.as_ref().map(|o| o.status.clone());
        #[cfg(not(feature = "overlay"))]
        None
    }

    /// Keyboard and mouse as the game window sees them.
    pub fn sample(&mut self, _input: &mut Input) {
        #[cfg(feature = "overlay")]
        if let Some(overlay) = &mut self.overlay {
            overlay.input(_input);
        }
    }

    pub fn step(&mut self) -> Result<()> {
        if self.repause.is_some_and(|t| t <= Instant::now()) {
            self.set_paused(true)?;
        }
        Ok(())
    }

    /// The tint to draw over the game, while simulated lighting is on.
    #[cfg_attr(not(feature = "overlay"), allow(dead_code))]
    pub fn tint(&self) -> Option<[u8; 4]> {
        if self.api.is_some_and(|a| a.grade.is_some()) {
            return None;
        }
        self.controls
            .sun
            .filter(|_| self.caps.simulated_lighting)
            .and_then(simulated_light)
    }
}

/// Whether the game's camera is still where it was before a map was loaded.
/// Dark Souls III takes seconds to move it after the player is there.
fn is_left_behind(api: &CameraApi) -> Result<bool> {
    const FAR: f32 = 100.;
    const FRAMES: Duration = Duration::from_millis(50);
    let place = || Ok::<_, anyhow::Error>(Vec3::from((api.read)()?.position));
    let camera = place()?;
    let (player, _) = (api.player)()?;
    if camera.distance(player.into()) < FAR {
        return Ok(false);
    }
    // In a cutscene it can be far away, too, but then it moves.
    std::thread::sleep(FRAMES);
    Ok(place()? == camera)
}

impl CameraBackend for Backend {
    fn attached(&self) -> bool {
        self.mock || attached::game().ok() == Some(self.game)
    }
    fn game_pose(&self) -> Result<Pose> {
        self.pose()
    }
    fn pose(&self) -> Result<Pose> {
        match self.live()? {
            Some(api) => read_pose((api.read)()?),
            None => Ok(Pose::default()),
        }
    }
    fn enable_camera(&mut self, enabled: bool) -> Result<()> {
        if !enabled {
            return self.release_camera();
        }
        if let Some(api) = self.live()? {
            ensure!(
                (veyveytool_games::lifecycle(self.game).is_player_loaded)()
                    && !is_left_behind(api)?,
                "Wait until the game has loaded"
            );
            self.aspect = (api.read)()?.aspect;
            self.controls.model_available =
                api.hide_model.as_ref().is_some_and(|h| (h.available)());
            self.controls.paused = match &api.pause {
                Some(pause) => (pause.read)()?,
                None => false,
            };
            self.controls.hud = !(api.hud_hidden.read)()?;
            if let Err(error) = (api.free)(true) {
                return Err(with_undo(error, self.release_camera()));
            }
        }
        Ok(())
    }
    fn write_pose(&mut self, pose: Pose) -> Result<()> {
        match self.live()? {
            Some(api) => (api.write)(rows(pose), pose.fov),
            None => Ok(()),
        }
    }
    fn player(&self) -> Result<Option<Transform>> {
        let Some(api) = self.live()? else {
            return Ok(Some(Transform::default()));
        };
        // Physics coordinates share the camera's space; map coordinates are
        // per map block. The map angle is π from the facing direction.
        let (position, angle) = (api.player)()?;
        Ok(Some(Transform {
            position: mirror(position.into()),
            orientation: Quat::from_rotation_y(std::f32::consts::PI - angle),
        }))
    }
    fn paused(&self) -> Result<bool> {
        Ok(self.controls.paused)
    }
    fn set_paused(&mut self, paused: bool) -> Result<()> {
        self.repause = None;
        let was = self.controls.paused;
        self.controls.paused = paused;
        let result = match self.live()?.and_then(|a| a.pause.as_ref()) {
            Some(pause) => (pause.write)(paused),
            None => self.apply_speed(),
        };
        if result.is_err() {
            self.controls.paused = was;
        }
        result
    }
    fn skip_frames(&mut self, count: u32) -> Result<()> {
        ensure!(self.controls.paused, "Pause the game before advancing");
        // No frame counter in the backend yet. Use the nominal 60 Hz.
        self.set_paused(false)?;
        self.repause = Some(Instant::now() + Duration::from_secs_f64(count as f64 / 60.));
        Ok(())
    }
    fn speed(&self) -> Result<f32> {
        Ok(self.controls.speed)
    }
    fn speed_enabled(&self) -> Result<bool> {
        Ok(self.controls.speed_enabled)
    }
    fn set_speed(&mut self, speed: f32) -> Result<()> {
        ensure!(speed.is_finite(), "Invalid game speed");
        self.controls.speed = veyveytool_camera::clamp_game_speed(speed);
        self.controls.speed_enabled = true;
        self.apply_speed()
    }
    fn toggle_speed(&mut self) -> Result<bool> {
        if self.controls.speed_enabled {
            self.restore_speed()?;
        } else {
            self.set_speed(self.controls.speed)?;
        }
        Ok(self.controls.speed_enabled)
    }
    fn toggle_hud(&mut self) -> Result<bool> {
        let shown = !self.controls.hud;
        if let Some(api) = self.live()? {
            if self.original_hud.is_none() {
                self.original_hud = Some((api.hud_hidden.read)()?);
            }
            (api.hud_hidden.write)(!shown)?;
        }
        self.controls.hud = shown;
        Ok(shown)
    }
    fn time_of_day(&self) -> Result<Option<f32>> {
        Ok(self
            .controls
            .sun
            .or_else(|| self.controls.clock.map(|(h, m)| h as f32 + m as f32 / 60.)))
    }
    fn set_time_of_day(&mut self, hours: f32) -> Result<()> {
        ensure!((0.0..=24.).contains(&hours), "Invalid lighting hour");
        if let Some(api) = self.live()? {
            match (&api.clock, api.grade) {
                (Some(clock), _) => (clock.light)(Some(hours))?,
                (None, Some(grade)) => grade(Some(hours))?,
                (None, None) => {}
            }
        }
        self.controls.sun = Some(hours);
        Ok(())
    }
    fn toggle_time_override(&mut self) -> Result<bool> {
        if self.controls.sun.is_some() {
            self.release_sun()?;
        } else {
            self.set_time_of_day(self.time_of_day()?.unwrap_or(12.))?;
        }
        Ok(self.controls.sun.is_some())
    }
    fn set_effect(&mut self, effect: Effect, enabled: bool) -> Result<()> {
        ensure!(
            matches!(effect, Effect::Stealth | Effect::HiddenModel),
            "Unsupported camera effect"
        );
        if effect == Effect::HiddenModel {
            ensure!(
                self.caps.hide_model,
                "This game can't hide the player model"
            );
            ensure!(
                self.controls.model_available,
                "Hiding the model doesn't work on this game version"
            );
        }
        if !enabled {
            return self.restore_hide(effect);
        }
        if self.live()?.is_some() {
            let (hide, saved) = self.hide_slot(effect);
            let hide = hide.context("Hiding is unavailable")?;
            if saved.is_none() {
                *saved = Some((hide.save)()?);
            }
            if let Err(error) = (hide.hide)() {
                return Err(with_undo(error, self.restore_hide(effect)));
            }
        }
        match effect {
            Effect::HiddenModel => self.controls.model_hidden = true,
            _ => self.controls.stealth = true,
        }
        Ok(())
    }
    fn input(&mut self) -> Result<Input> {
        Ok(std::mem::take(&mut self.input))
    }
    fn block_input(&mut self, device: Option<Device>) -> Result<()> {
        self.blocked = device;
        #[cfg(feature = "overlay")]
        if let Some(overlay) = &mut self.overlay {
            overlay.block(device);
        }
        Ok(())
    }
    fn viewport(&self) -> UVec2 {
        UVec2::new((1080. * self.aspect) as u32, 1080)
    }
    fn overlay(&mut self, markers: &[Marker]) -> Result<()> {
        #[cfg(feature = "overlay")]
        {
            let tint = self.tint();
            if let Some(overlay) = &mut self.overlay {
                overlay.draw(markers, tint);
            }
        }
        markers.clone_into(&mut self.markers);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        /// The switches of a made-up game, and whether it takes writes.
        static SWITCHES: Cell<u32> = const { Cell::new(0) };
        static WRITABLE: Cell<bool> = const { Cell::new(true) };
    }

    fn write(switches: u32) -> Result<()> {
        ensure!(WRITABLE.get(), "The game can't be written");
        SWITCHES.set(switches);
        Ok(())
    }

    static FAKE: CameraApi = CameraApi {
        read: || Ok(api::Camera::default()),
        write: |_, _| Ok(()),
        free: |_| Ok(()),
        restore: || Ok(()),
        player: || Ok(([0.; 3], 0.)),
        remote: api::Remote {
            base: || Ok(0),
            offsets: &[],
            matrix: 0,
            fov: 0,
        },
        hud_hidden: api::Control {
            read: || Ok(SWITCHES.get() & 4 != 0),
            write: |on| write(SWITCHES.get() & !4 | u32::from(on) << 2),
        },
        speed: api::Control {
            read: || Ok(1.),
            write: |_| Ok(()),
        },
        pause: None,
        clock: None,
        grade: None,
        stealth: api::Hide {
            available: || true,
            save: || Ok(SWITCHES.get() & 2),
            hide: || write(SWITCHES.get() | 2),
            load: |saved| write(SWITCHES.get() & !2 | saved),
        },
        hide_model: None,
        move_player: Some(|_| write(SWITCHES.get())),
        noclip: Some(api::Hide {
            available: || true,
            save: || Ok(SWITCHES.get() & 1),
            hide: || write(SWITCHES.get() | 1),
            load: |saved| write(SWITCHES.get() & !1 | saved),
        }),
    };

    #[test]
    fn what_could_not_be_given_back_is_tried_again() {
        let mut backend = Backend::new(Game::DarkSouls1, false);
        backend.api = Some(&FAKE);
        #[cfg(feature = "overlay")]
        {
            backend.overlay = None;
        }
        backend.set_noclip(true, Vec3::ZERO).unwrap();
        backend.set_effect(Effect::Stealth, true).unwrap();
        backend.toggle_hud().unwrap();
        assert_eq!(SWITCHES.get(), 7);

        WRITABLE.set(false);
        let error = backend.carry(Vec3::ONE).unwrap_err().to_string();
        assert!(error.contains("put back"), "{error}");
        assert!(backend.restore().is_err());
        assert!(backend.controls.stealth, "still hidden");
        assert_eq!(SWITCHES.get(), 7);

        // Starting again in between doesn't take the leftovers for the game's.
        WRITABLE.set(true);
        backend.set_noclip(true, Vec3::ZERO).unwrap();
        backend.restore().unwrap();
        assert_eq!(SWITCHES.get(), 0);
        assert!(!backend.controls.stealth);
    }

    #[test]
    fn a_camera_that_could_not_be_stopped_can_be_stopped_again() {
        use veyveytool_memory::{
            game_version::{DarkSouls1Version, GameVersion},
            testing::FakeGame,
        };
        let mut session = Session::new(Game::DarkSouls1, CameraData::default(), false);
        session.backend.api = Some(&FAKE);
        #[cfg(feature = "overlay")]
        {
            session.backend.overlay = None;
        }
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let version = GameVersion::DarkSouls1(DarkSouls1Version::Version1_0_3_1);
        FakeGame::new(version).run(|| {
            runtime.block_on(async {
                session.backend.set_effect(Effect::Stealth, true).unwrap();
                let worker = Worker::spawn(session).unwrap();
                WRITABLE.set(false);
                assert!(worker.release().await.is_err());
                assert_eq!(SWITCHES.get(), 2);
                WRITABLE.set(true);
                worker.release().await.unwrap();
                assert_eq!(SWITCHES.get(), 0);
                worker.end().await.1.unwrap();
            });
        });
    }

    #[test]
    fn simulated_light_follows_the_day() {
        assert_eq!(simulated_light(12.), None);
        let night = simulated_light(0.).unwrap();
        let late = simulated_light(23.).unwrap();
        let dawn = simulated_light(7.).unwrap();
        assert!(night[3] > 100 && night[2] > night[0]);
        assert!(late[3] > 100 && (late[3] as i32 - night[3] as i32).abs() < 30);
        assert!(dawn[0] > dawn[2]);
        assert_eq!(simulated_light(24.), simulated_light(0.));
    }

    #[test]
    fn live_basis_round_trips() {
        // The displayed sample was rounded to three decimals. The game's
        // basis vectors are unit length, so remove that rounding error first.
        let unit = |v: Vec3| v.normalize().to_array();
        let camera = api::Camera {
            right: unit(Vec3::new(-0.592, 0., -0.806)),
            up: Vec3::Y.to_array(),
            forward: unit(Vec3::new(0.806, 0., -0.592)),
            position: [1., 2., -3.],
            fov: 1.1,
            ..Default::default()
        };
        assert!((basis(camera).determinant() - 1.).abs() < 1e-5);
        let pose = read_pose(camera).unwrap();
        assert_eq!(pose.position, Vec3::new(1., 2., 3.));
        assert_eq!(pose.fov, camera.fov);
        for (row, want) in
            rows(pose)
                .into_iter()
                .zip([camera.right, camera.up, camera.forward, camera.position])
        {
            assert!(Vec3::from(row).abs_diff_eq(want.into(), 1e-5));
        }
        let tilted = Pose {
            orientation: Quat::from_rotation_x(0.4) * Quat::from_rotation_z(-0.8),
            ..pose
        };
        let [right, up, forward, position] = rows(tilted);
        let back = read_pose(api::Camera {
            right,
            up,
            forward,
            position,
            ..camera
        })
        .unwrap();
        assert!(back.orientation.abs_diff_eq(tilted.orientation, 1e-5));
    }
}
