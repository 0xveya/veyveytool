//! FromSoftware cameras use +Z forward. Mirror world Z (including player
//! coordinates), then negate the look column since the lens looks down -Z.
//! Every supported game keeps its render camera in the same layout, so only
//! the patch sites and the extras (pause, speed, time of day) differ.
use super::*;
use anyhow::bail;
use gubtool_bindings::{
    Game, attached,
    darksouls1::camera as ds1,
    darksouls2::{camera as ds2, player as ds2_player},
    darksouls3::{camera as ds3, player as ds3_player, utility::GameSpeed as Ds3GameSpeed},
    eldenring::{camera as er, player, utility::GameSpeed},
};
use shared::command::{ToggleCommand, ValueCommand};
use std::time::{Duration, Instant};

/// The game-specific half: where the camera lives and how to free it.
mod game {
    use super::*;

    pub fn camera(game: Game) -> Result<er::Camera> {
        match game {
            Game::EldenRing => er::camera(),
            Game::DarkSouls1 => ds1::camera(),
            Game::DarkSouls3 => ds3::camera(),
            Game::DarkSouls2 => ds2::camera(),
            _ => bail!("No camera support for this game"),
        }
    }

    pub fn set_camera(game: Game, [r, u, f, c]: [[f32; 3]; 4], fov: f32) -> Result<()> {
        match game {
            Game::EldenRing => er::set_camera(r, u, f, c, fov),
            Game::DarkSouls1 => ds1::set_camera(r, u, f, c, fov),
            Game::DarkSouls3 => ds3::set_camera(r, u, f, c, fov),
            Game::DarkSouls2 => ds2::set_camera(r, u, f, c, fov),
            _ => bail!("No camera support for this game"),
        }
    }

    pub fn set_free_camera(game: Game, on: bool) -> Result<()> {
        match game {
            Game::EldenRing => er::set_free_camera(on),
            Game::DarkSouls1 => ds1::set_free_camera(on),
            Game::DarkSouls3 => ds3::set_free_camera(on),
            Game::DarkSouls2 => ds2::set_free_camera(on),
            _ => Ok(()),
        }
    }

    pub fn hud_hidden(game: Game) -> Result<bool> {
        match game {
            Game::EldenRing => er::hud_hidden(),
            Game::DarkSouls1 => ds1::hud_hidden(),
            Game::DarkSouls3 => ds3::hud_hidden(),
            _ => Ok(false),
        }
    }

    pub fn set_hud_hidden(game: Game, on: bool) -> Result<()> {
        match game {
            Game::EldenRing => er::set_hud_hidden(on),
            Game::DarkSouls1 => ds1::set_hud_hidden(on),
            Game::DarkSouls3 => ds3::set_hud_hidden(on),
            _ => Ok(()),
        }
    }

    /// The player's position in camera space and facing angle, where angle 0
    /// faces game -Z (map angle π faces +Z in Elden Ring's convention).
    pub fn player(game: Game) -> Result<(Vec3, f32)> {
        match game {
            Game::EldenRing => Ok((player::physics_coords()?.into(), player::map_angle()?)),
            Game::DarkSouls1 => {
                let (position, angle) = ds1::player()?;
                Ok((position.into(), angle))
            }
            Game::DarkSouls3 => {
                let (position, angle) = ds3::player()?;
                Ok((position.into(), angle))
            }
            Game::DarkSouls2 => {
                let (position, angle) = ds2::player()?;
                Ok((position.into(), angle))
            }
            _ => bail!("No camera support for this game"),
        }
    }

    pub fn speed(game: Game) -> Result<f32> {
        match game {
            Game::DarkSouls3 => Ok(Ds3GameSpeed.get()?),
            _ => Ok(GameSpeed.get()?),
        }
    }

    pub fn set_speed(game: Game, speed: f32) -> Result<()> {
        match game {
            Game::DarkSouls3 => Ds3GameSpeed.set(speed),
            _ => GameSpeed.set(speed),
        }
    }

    /// Whether the player is (hidden, silent).
    pub fn stealth(game: Game) -> Result<(bool, bool)> {
        match game {
            Game::DarkSouls3 => Ok((ds3_player::Hidden.is()?, ds3_player::Silent.is()?)),
            Game::DarkSouls2 => Ok((ds2_player::Hidden.is()?, ds2_player::Silent.is()?)),
            _ => Ok((player::Hidden.is()?, player::Silent.is()?)),
        }
    }

    pub fn set_stealth(game: Game, (hidden, silent): (bool, bool)) -> Result<()> {
        match game {
            Game::DarkSouls3 => ds3_player::Hidden
                .set(hidden)
                .and_then(|_| ds3_player::Silent.set(silent)),
            Game::DarkSouls2 => ds2_player::Hidden
                .set(hidden)
                .and_then(|_| ds2_player::Silent.set(silent)),
            _ => player::Hidden
                .set(hidden)
                .and_then(|_| player::Silent.set(silent)),
        }
    }

    /// Undo every patch, including Elden Ring's time of day.
    pub fn restore(game: Game) -> Result<()> {
        match game {
            Game::EldenRing => er::restore(),
            Game::DarkSouls1 => ds1::restore(),
            Game::DarkSouls3 => ds3::restore(),
            Game::DarkSouls2 => ds2::restore(),
            _ => Ok(()),
        }
    }
}

fn mirror(v: Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, -v.z)
}

fn basis(c: er::Camera) -> Mat3 {
    Mat3::from_cols(
        mirror(c.right.into()),
        mirror(c.up.into()),
        -mirror(c.forward.into()),
    )
}

fn read_pose(c: er::Camera) -> Result<Pose> {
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

pub(super) struct Backend {
    mock: bool,
    pub game: Game,
    pub caps: Capabilities,
    pub controls: Controls,
    pub input: Input,
    pub blocked: Option<Device>,
    pub markers: Vec<Marker>,
    original_speed: Option<f32>,
    original_flags: Option<(bool, bool)>,
    repause: Option<Instant>,
    aspect: f32,
    #[cfg(feature = "overlay")]
    pub overlay: Option<super::overlay::GameOverlay>,
}

impl Backend {
    pub fn new(game: Game, mock: bool) -> Self {
        let caps = Capabilities::of(game).unwrap_or_default();
        Self {
            mock,
            game,
            caps,
            controls: Controls {
                clock: caps.time_of_day.then_some((12, 0)),
                ..Controls::default()
            },
            input: Input::default(),
            blocked: None,
            markers: Vec::new(),
            original_speed: None,
            original_flags: None,
            repause: None,
            aspect: 16. / 9.,
            #[cfg(feature = "overlay")]
            overlay: (!mock).then(|| super::overlay::GameOverlay::new(game)),
        }
    }

    /// Give the game everything back, including the time of day.
    pub fn restore(&mut self) -> Result<()> {
        let camera = self.release_camera();
        let sun = if self.mock {
            Ok(())
        } else {
            game::restore(self.game)
        };
        self.controls.sun = None;
        camera.and(sun)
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
        let patches = if self.mock {
            Ok(())
        } else {
            let pause = if self.caps.pause {
                er::set_paused(false)
            } else {
                Ok(())
            };
            let hud = if self.caps.hud {
                game::set_hud_hidden(self.game, false)
            } else {
                Ok(())
            };
            game::set_free_camera(self.game, false).and(pause).and(hud)
        };
        let speed = self.restore_speed();
        let flags = self.restore_flags();
        self.controls = Controls {
            clock: self.controls.clock,
            sun: self.controls.sun,
            ..Controls::default()
        };
        patches.and(speed).and(flags)
    }

    fn restore_speed(&mut self) -> Result<()> {
        if let Some(value) = self.original_speed {
            game::set_speed(self.game, value)?;
            self.original_speed = None;
        }
        self.controls.speed_enabled = false;
        Ok(())
    }

    fn restore_flags(&mut self) -> Result<()> {
        if let Some(flags) = self.original_flags {
            game::set_stealth(self.game, flags)?;
            self.original_flags = None;
        }
        self.controls.invisible = false;
        Ok(())
    }

    pub fn refresh(&mut self) {
        if !self.mock && self.caps.time_of_day {
            self.controls.clock = er::clock().ok().map(|(h, m, _)| (h, m));
        }
    }

    pub fn clock(&mut self, h: u8, m: u8) -> Result<()> {
        ensure!(self.caps.time_of_day, "This game has no clock");
        ensure!(h < 24 && m < 60, "Use a time from 00:00 to 23:59");
        if !self.mock {
            er::set_clock(h, m, 0)?;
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
}

impl CameraBackend for Backend {
    fn attached(&self) -> bool {
        self.mock || attached::game().ok() == Some(self.game)
    }
    fn game_pose(&self) -> Result<Pose> {
        self.pose()
    }
    fn pose(&self) -> Result<Pose> {
        if self.mock {
            return Ok(Pose::default());
        }
        read_pose(game::camera(self.game)?)
    }
    fn enable_camera(&mut self, enabled: bool) -> Result<()> {
        if !enabled {
            return self.release_camera();
        }
        if !self.mock {
            self.aspect = game::camera(self.game)?.aspect;
            self.controls.paused = self.caps.pause && er::paused()?;
            self.controls.hud = !(self.caps.hud && game::hud_hidden(self.game)?);
            if let Err(error) = game::set_free_camera(self.game, true) {
                self.release_camera()?;
                return Err(error);
            }
        }
        Ok(())
    }
    fn write_pose(&mut self, pose: Pose) -> Result<()> {
        if self.mock {
            return Ok(());
        }
        game::set_camera(self.game, rows(pose), pose.fov)
    }
    fn player(&self) -> Result<Option<Transform>> {
        if self.mock {
            return Ok(Some(Transform::default()));
        }
        // Physics coordinates share the camera's space; map coordinates are
        // per map block. The map angle is π from the facing direction.
        let (position, angle) = game::player(self.game)?;
        Ok(Some(Transform {
            position: mirror(position),
            orientation: Quat::from_rotation_y(std::f32::consts::PI - angle),
        }))
    }
    fn paused(&self) -> Result<bool> {
        Ok(self.controls.paused)
    }
    fn set_paused(&mut self, paused: bool) -> Result<()> {
        ensure!(self.caps.pause, "This game can't be paused yet");
        if !self.mock {
            er::set_paused(paused)?;
        }
        self.repause = None;
        self.controls.paused = paused;
        Ok(())
    }
    fn skip_frames(&mut self, count: u32) -> Result<()> {
        ensure!(self.caps.pause, "This game can't be paused yet");
        ensure!(self.controls.paused, "Pause the game before advancing");
        // No frame counter in the backend yet. Use ER's nominal 60 Hz.
        if !self.mock {
            er::set_paused(false)?;
        }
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
        // Paths keep their speed track when shared between games.
        if !self.caps.speed {
            return Ok(());
        }
        let speed = speed.clamp(0.01, 5.);
        if !self.mock {
            if self.original_speed.is_none() {
                self.original_speed = Some(game::speed(self.game)?);
            }
            game::set_speed(self.game, speed)?;
        }
        self.controls.speed = speed;
        self.controls.speed_enabled = true;
        Ok(())
    }
    fn toggle_speed(&mut self) -> Result<bool> {
        ensure!(self.caps.speed, "This game has no speed control yet");
        if self.controls.speed_enabled {
            self.restore_speed()?;
        } else {
            self.set_speed(self.controls.speed)?;
        }
        Ok(self.controls.speed_enabled)
    }
    fn toggle_hud(&mut self) -> Result<bool> {
        ensure!(self.caps.hud, "This game's HUD can't be hidden yet");
        if !self.mock {
            game::set_hud_hidden(self.game, self.controls.hud)?;
        }
        self.controls.hud = !self.controls.hud;
        Ok(self.controls.hud)
    }
    fn time_of_day(&self) -> Result<Option<f32>> {
        if !self.caps.time_of_day {
            return Ok(None);
        }
        Ok(self
            .controls
            .sun
            .or_else(|| self.controls.clock.map(|(h, m)| h as f32 + m as f32 / 60.)))
    }
    fn set_time_of_day(&mut self, hours: f32) -> Result<()> {
        ensure!((0.0..=24.).contains(&hours), "Invalid lighting hour");
        if !self.caps.time_of_day {
            return Ok(());
        }
        if !self.mock {
            er::set_sun_hour(Some(hours))?;
        }
        self.controls.sun = Some(hours);
        Ok(())
    }
    fn toggle_time_override(&mut self) -> Result<bool> {
        ensure!(self.caps.time_of_day, "This game has no time of day");
        if self.controls.sun.is_some() {
            if !self.mock {
                er::set_sun_hour(None)?;
            }
            self.controls.sun = None;
        } else {
            self.set_time_of_day(self.time_of_day()?.unwrap_or(12.))?;
        }
        Ok(self.controls.sun.is_some())
    }
    fn set_effect(&mut self, effect: Effect, enabled: bool) -> Result<()> {
        ensure!(
            effect == Effect::Invisibility && self.caps.invisibility,
            "Unsupported camera effect"
        );
        if !enabled {
            return self.restore_flags();
        }
        if !self.mock {
            if self.original_flags.is_none() {
                self.original_flags = Some(game::stealth(self.game)?);
            }
            if let Err(error) = game::set_stealth(self.game, (true, true)) {
                self.restore_flags()?;
                return Err(error);
            }
        }
        self.controls.invisible = true;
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
        if let Some(overlay) = &mut self.overlay {
            overlay.draw(markers);
        }
        markers.clone_into(&mut self.markers);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_basis_round_trips() {
        // The displayed sample was rounded to three decimals. The game's
        // basis vectors are unit length, so remove that rounding error first.
        let unit = |v: Vec3| v.normalize().to_array();
        let camera = er::Camera {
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
        let back = read_pose(er::Camera {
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
