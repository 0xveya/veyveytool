//! Game adapters own all basis conversion, attachment and game resources.
use super::*;
use anyhow::{Result, bail};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Effect {
    /// Enemies can't see or hear the player.
    Stealth,
    /// The player model fades out.
    HiddenModel,
    Vignette,
    ChromaticAberration,
    Dither,
    HigherLods,
}

/// All reads and writes use the crate's basis. The backend must release input
/// and camera overrides on detach, even if a frame was interrupted.
pub trait CameraBackend {
    fn attached(&self) -> bool;
    /// Read the live game camera before taking control.
    fn game_pose(&self) -> Result<Pose>;
    fn pose(&self) -> Result<Pose>;
    fn enable_camera(&mut self, enabled: bool) -> Result<()>;
    fn write_pose(&mut self, pose: Pose) -> Result<()>;
    fn player(&self) -> Result<Option<Transform>>;
    fn paused(&self) -> Result<bool>;
    fn set_paused(&mut self, paused: bool) -> Result<()>;
    fn skip_frames(&mut self, count: u32) -> Result<()>;
    /// Configured multiplier, including while the override is disabled.
    fn speed(&self) -> Result<f32>;
    /// Whether the game speed override is currently enabled.
    fn speed_enabled(&self) -> Result<bool>;
    fn set_speed(&mut self, speed: f32) -> Result<()>;
    fn toggle_speed(&mut self) -> Result<bool>;
    fn toggle_hud(&mut self) -> Result<bool>;
    /// Clock hours in [0,24), or None when the game has no clock track.
    fn time_of_day(&self) -> Result<Option<f32>>;
    fn set_time_of_day(&mut self, hours: f32) -> Result<()>;
    fn toggle_time_override(&mut self) -> Result<bool>;
    /// Read before filtering input to the game and consume the mouse delta.
    fn input(&mut self) -> Result<Input>;
    /// None restores normal input.
    fn block_input(&mut self, device: Option<Device>) -> Result<()>;
    fn viewport(&self) -> UVec2;
    fn set_effect(&mut self, effect: Effect, _enabled: bool) -> Result<()> {
        bail!("{effect:?} unavailable")
    }
    /// Optional pawn mode takes precedence over path controls on a shared button.
    fn supports_pawn(&self) -> bool {
        false
    }
    fn move_pawn(&mut self, _pad: &Gamepad, _dt: f32) -> Result<()> {
        bail!("Pawn movement unavailable")
    }
    /// Implementations draw these primitives for one frame only.
    fn overlay(&mut self, _markers: &[Marker]) -> Result<()> {
        Ok(())
    }
}

#[derive(Debug)]
pub struct MockBackend {
    pub attached: bool,
    pub game_pose: Pose,
    pub pose: Pose,
    pub enabled: bool,
    pub player: Option<Transform>,
    pub paused: bool,
    pub skipped: u32,
    pub speed: f32,
    pub speed_enabled: bool,
    pub hud: bool,
    pub time: Option<f32>,
    pub time_override: bool,
    pub input: Input,
    pub blocked: Option<Device>,
    pub viewport: UVec2,
    pub markers: Vec<Marker>,
    pub effects: std::collections::BTreeSet<Effect>,
}
impl Default for MockBackend {
    fn default() -> Self {
        Self {
            attached: true,
            game_pose: Pose::default(),
            pose: Pose::default(),
            enabled: false,
            player: None,
            paused: false,
            skipped: 0,
            speed: 1.,
            speed_enabled: false,
            hud: true,
            time: None,
            time_override: false,
            input: Input::default(),
            blocked: None,
            viewport: UVec2::new(1920, 1080),
            markers: Vec::new(),
            effects: Default::default(),
        }
    }
}
impl CameraBackend for MockBackend {
    fn attached(&self) -> bool {
        self.attached
    }
    fn game_pose(&self) -> Result<Pose> {
        Ok(self.game_pose)
    }
    fn pose(&self) -> Result<Pose> {
        Ok(self.pose)
    }
    fn enable_camera(&mut self, enabled: bool) -> Result<()> {
        self.enabled = enabled;
        Ok(())
    }
    fn write_pose(&mut self, pose: Pose) -> Result<()> {
        self.pose = pose;
        Ok(())
    }
    fn player(&self) -> Result<Option<Transform>> {
        Ok(self.player)
    }
    fn paused(&self) -> Result<bool> {
        Ok(self.paused)
    }
    fn set_paused(&mut self, paused: bool) -> Result<()> {
        self.paused = paused;
        Ok(())
    }
    fn skip_frames(&mut self, count: u32) -> Result<()> {
        self.skipped += count;
        Ok(())
    }
    fn speed(&self) -> Result<f32> {
        Ok(self.speed)
    }
    fn speed_enabled(&self) -> Result<bool> {
        Ok(self.speed_enabled)
    }
    fn set_speed(&mut self, speed: f32) -> Result<()> {
        self.speed = speed;
        Ok(())
    }
    fn toggle_speed(&mut self) -> Result<bool> {
        self.speed_enabled = !self.speed_enabled;
        Ok(self.speed_enabled)
    }
    fn toggle_hud(&mut self) -> Result<bool> {
        self.hud = !self.hud;
        Ok(self.hud)
    }
    fn time_of_day(&self) -> Result<Option<f32>> {
        Ok(self.time)
    }
    fn set_time_of_day(&mut self, hours: f32) -> Result<()> {
        self.time = Some(hours);
        Ok(())
    }
    fn toggle_time_override(&mut self) -> Result<bool> {
        self.time_override = !self.time_override;
        Ok(self.time_override)
    }
    fn input(&mut self) -> Result<Input> {
        let input = self.input.clone();
        self.input.mouse_delta = Vec2::ZERO;
        Ok(input)
    }
    fn block_input(&mut self, device: Option<Device>) -> Result<()> {
        self.blocked = device;
        Ok(())
    }
    fn viewport(&self) -> UVec2 {
        self.viewport
    }
    fn set_effect(&mut self, effect: Effect, enabled: bool) -> Result<()> {
        if enabled {
            self.effects.insert(effect);
        } else {
            self.effects.remove(&effect);
        }
        Ok(())
    }
    fn overlay(&mut self, markers: &[Marker]) -> Result<()> {
        self.markers = markers.to_vec();
        Ok(())
    }
}
