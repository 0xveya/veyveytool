//! Photo mode for Dark Souls Remastered, Dark Souls II (Scholar of the First
//! Sin), Dark Souls III and Elden Ring. The game worker owns
//! the session and database; its frame thread only handles real-time input
//! and playback.
mod agent;
mod backend;
#[cfg(feature = "overlay")]
mod overlay;

use anyhow::{Context, Result, ensure};
use backend::Backend;
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;
use veyveytool_camera::*;
use veyveytool_games::Game;
use veyveytool_storage::{CameraData, Storage};

/// What a game's camera can do besides the free camera, FoV and HUD.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub hud: bool,
    pub pause: bool,
    pub speed: bool,
    pub time_of_day: bool,
    /// Time of day is simulated (a color grade or an overlay tint), not the
    /// game's lighting or clock.
    pub simulated_lighting: bool,
    pub stealth: bool,
    /// The game can fade the player model out (some versions may not).
    pub hide_model: bool,
    /// The player can be moved to the camera and back.
    pub move_player: bool,
    /// The camera can carry the player through walls.
    pub noclip: bool,
}

impl Capabilities {
    /// None when the game has no camera support. Pause falls back to a zero
    /// game speed and time of day to simulated lighting, so every supported
    /// game has every control except hiding the model.
    pub fn of(game: Game) -> Option<Self> {
        let api = veyveytool_games::camera::for_game(game)?;
        Some(Self {
            hud: true,
            pause: true,
            speed: true,
            time_of_day: true,
            simulated_lighting: api.clock.is_none(),
            stealth: true,
            hide_model: api.hide_model.is_some(),
            move_player: api.move_player.is_some(),
            noclip: api.move_player.is_some() && api.noclip.is_some(),
        })
    }
}

pub fn supported(game: Game) -> bool {
    Capabilities::of(game).is_some()
}

/// The storage and share-code key for a game's camera data.
pub fn key(game: Game) -> &'static str {
    crate::route::game_id(game)
}
/// Time between ticks while the game's own camera runs.
const IDLE_TICK: Duration = Duration::from_nanos(1_000_000_000 / 180);
/// Time between ticks while the camera flies. The game reads the camera once
/// per frame, at no fixed distance from our writes, so the steps it shows
/// differ by up to one tick: a third of a 60 fps frame at 180 Hz, a visible
/// hitch.
const FLYING_TICK: Duration = Duration::from_millis(1);

/// Gamepad input read outside the game. Keyboard and mouse come from the
/// in-game overlay (see `overlay.rs`), which also blocks them.
pub trait InputSource {
    fn sample(&mut self, block: Option<Device>) -> Result<Input>;
}
impl InputSource for veyveytool_controller::PadReader {
    fn sample(&mut self, _: Option<Device>) -> Result<Input> {
        let pad = self.poll();
        Ok(Input {
            gamepad: Gamepad {
                buttons: pad.buttons.iter().collect(),
                sticks: pad.sticks.map(Vec2::from),
                triggers: pad.triggers,
            },
            ..Input::default()
        })
    }
}

#[derive(Clone, Copy)]
pub struct Controls {
    pub paused: bool,
    pub hud: bool,
    /// Enemies can't see or hear the player.
    pub stealth: bool,
    pub model_hidden: bool,
    /// Hiding the model works on the attached game version.
    pub model_available: bool,
    /// The player was moved to the camera and can go back.
    pub player_moved: bool,
    /// The player follows the camera through walls.
    pub noclip: bool,
    pub speed: f32,
    pub speed_enabled: bool,
    pub sun: Option<f32>,
    pub clock: Option<(u8, u8)>,
}
impl Default for Controls {
    fn default() -> Self {
        Self {
            paused: false,
            hud: true,
            stealth: false,
            model_hidden: false,
            model_available: false,
            player_moved: false,
            noclip: false,
            speed: 1.,
            speed_enabled: false,
            sun: None,
            clock: Some((12, 0)),
        }
    }
}

pub struct Snapshot {
    pub game: Game,
    pub capabilities: Capabilities,
    pub enabled: bool,
    pub controls: Controls,
    pub pose: Pose,
    pub spots: Vec<String>,
    pub slots: Vec<Slot>,
    pub paths: Vec<String>,
    pub path: Option<CameraPath>,
    pub playback: Playback,
    pub bindings: Bindings,
    pub feel: Feel,
    pub markers: Vec<Marker>,
    /// The player in camera space, for placing paths on maps.
    pub player: Option<Transform>,
}

#[derive(Clone, Debug)]
pub enum Command {
    Enable(bool),
    Pause,
    Advance,
    Hud,
    Stealth,
    HideModel,
    /// Move the player to where the camera is.
    PlayerToCamera,
    /// Put the player back where it stood before [`Command::PlayerToCamera`].
    PlayerBack,
    NoClip,
    Speed(f32),
    ToggleSpeed,
    Fov(f32),
    Sun(f32),
    ToggleSun,
    Clock(u8, u8),
    Save(String),
    Recall(String),
    RenameSpot(String, String),
    DeleteSpot(String),
    SelectPath(String),
    RenamePath(String, String),
    ImportPath(CameraPath),
    Edit(Action),
    SelectNode(usize),
    Retime(f32),
    Shape(f32, f32),
    Mode(Mode),
    Loop,
    Constant,
    Duration(f32),
    Seek(f32),
    Bindings(Bindings),
    Feel(Feel),
    /// Light the world for an hour (0..24), or follow the game clock again.
    TimeOfDay(Option<f32>),
    /// Move keyframe `n` in time without selecting it.
    RetimeNode(usize, f32),
    /// Move keyframe `n` to a world-space pose.
    NodePose(usize, Pose),
    /// Set or clear one animated value of keyframe `n`.
    NodeValue(usize, Channel, Option<f32>),
    NodeCurve(usize, Channel, Curve),
    NodePreset(usize, Channel, CurvePreset),
}

impl Command {
    /// Whether it changes the selected path, which then has to be saved.
    fn edits_path(&self) -> bool {
        matches!(
            self,
            Self::Retime(_)
                | Self::Shape(..)
                | Self::Mode(_)
                | Self::Loop
                | Self::Constant
                | Self::Duration(_)
                | Self::RetimeNode(..)
                | Self::NodePose(..)
                | Self::NodeValue(..)
                | Self::NodeCurve(..)
                | Self::NodePreset(..)
        )
    }
}

enum Write {
    Path(CameraPath),
    RemovePath(String),
    Spot(String, Pose),
    RemoveSpot(String),
    Slot(Slot, Pose),
    Config(Config),
}

impl Write {
    fn write(&self, db: &Storage, game: Game) -> Result<()> {
        let key = key(game);
        match self {
            Self::Path(p) => db.save_camera_path(key, p),
            Self::RemovePath(name) => db.delete_camera_path(key, name),
            Self::Spot(name, p) => db.save_camera_pose(key, name, *p),
            Self::RemoveSpot(name) => db.delete_camera_pose(key, name),
            Self::Slot(slot, p) => db.save_camera_slot(key, *slot, Some(*p)),
            Self::Config(c) => db.save_camera_config(key, c),
        }
    }
}

/// What changed since it was last written to the storage.
pub(crate) struct Unsaved {
    game: Game,
    writes: Vec<Write>,
}

impl Unsaved {
    /// What can't be written waits for the next time.
    pub fn save(&mut self) -> Result<()> {
        if self.writes.is_empty() {
            return Ok(());
        }
        self.save_to(veyveytool_storage::global()?)
    }

    fn save_to(&mut self, db: &Storage) -> Result<()> {
        let mut saved = 0;
        let result = self.writes.iter().try_for_each(|write| {
            write.write(db, self.game)?;
            saved += 1;
            Ok(())
        });
        self.writes.drain(..saved);
        result
    }
}

pub(crate) struct Session {
    tool: CameraTool,
    backend: Backend,
    spots: BTreeMap<String, Pose>,
    pending: Vec<Write>,
    error: Option<String>,
    stopped: bool,
}

impl Session {
    fn new(game: Game, data: CameraData, mock: bool) -> Self {
        let mut tool = CameraTool::default();
        tool.config = data.config;
        tool.slots = data.slots;
        for path in data.paths {
            tool.add_path(path);
        }
        Self {
            tool,
            backend: Backend::new(game, mock),
            spots: data.poses,
            pending: vec![],
            error: None,
            stopped: false,
        }
    }

    fn snapshot(&mut self) -> Snapshot {
        self.backend.refresh();
        Snapshot {
            game: self.backend.game,
            capabilities: self.backend.caps,
            enabled: self.tool.enabled(),
            controls: self.backend.controls,
            pose: self.tool.controller.pose(),
            spots: self.spots.keys().cloned().collect(),
            slots: self.tool.slots.keys().copied().collect(),
            paths: self.tool.paths().iter().map(|p| p.name.clone()).collect(),
            path: self.tool.active_path().cloned(),
            playback: self.tool.playback.clone(),
            bindings: self.tool.config.bindings.clone(),
            feel: self.tool.config.settings.feel(),
            markers: self.backend.markers.clone(),
            player: self.backend.player().ok().flatten(),
        }
    }

    fn events(&mut self, events: Vec<Event>) {
        for event in events {
            match event {
                Event::Saved(slot) => self.pending.push(Write::Slot(slot, self.tool.slots[&slot])),
                Event::PathChanged => self.save_path(),
                Event::PathDeleted(name) => self.pending.push(Write::RemovePath(name)),
                _ => {}
            }
        }
    }
    fn save_path(&mut self) {
        if let Some(path) = self.tool.active_path() {
            self.pending.push(Write::Path(path.clone()));
        }
    }
    /// A slider changes it many times before it is written once.
    fn save_config(&mut self) {
        self.pending.retain(|w| !matches!(w, Write::Config(_)));
        self.pending.push(Write::Config(self.tool.config.clone()));
    }
    fn take_unsaved(&mut self) -> Unsaved {
        Unsaved {
            game: self.backend.game,
            writes: std::mem::take(&mut self.pending),
        }
    }

    fn path(&mut self) -> Result<&mut CameraPath> {
        self.tool.active_path_mut().context("Select a path")
    }

    pub(crate) fn apply(&mut self, command: Command) -> Result<()> {
        use Command::*;
        let caps = self.backend.caps;
        let edits_path = command.edits_path();
        match command {
            Speed(_) | ToggleSpeed if !caps.speed => {
                anyhow::bail!("This game has no speed control yet")
            }
            Sun(_) | ToggleSun | Clock(..) | TimeOfDay(_) if !caps.time_of_day => {
                anyhow::bail!("This game has no time of day")
            }
            Enable(on) => self.tool.set_enabled(&mut self.backend, on)?,
            Bindings(bindings) => {
                self.tool.config.bindings = bindings;
                self.save_config();
            }
            Feel(feel) => {
                self.tool.config.settings.set_feel(feel);
                self.save_config();
            }
            Pause => {
                let paused = self.backend.paused()?;
                self.backend.set_paused(!paused)?;
            }
            Advance => self.backend.skip_frames(1)?,
            Hud => {
                self.backend.toggle_hud()?;
            }
            Stealth => {
                let on = self.backend.controls.stealth;
                self.backend.set_effect(Effect::Stealth, !on)?;
            }
            HideModel => {
                let on = self.backend.controls.model_hidden;
                self.backend.set_effect(Effect::HiddenModel, !on)?;
            }
            PlayerToCamera => {
                let pose = self.view()?;
                self.backend.player_to(pose.position)?;
            }
            PlayerBack => self.backend.player_back()?,
            NoClip => {
                ensure!(self.tool.enabled(), "Turn the camera on first");
                let position = self.tool.controller.pose().position;
                let on = self.backend.controls.noclip;
                self.backend.set_noclip(!on, position)?;
            }
            ToggleSpeed => {
                self.backend.toggle_speed()?;
            }
            Speed(value) => self.backend.set_speed(value)?,
            ToggleSun => {
                self.backend.toggle_time_override()?;
            }
            Sun(hour) => self.backend.set_time_of_day(hour)?,
            Clock(h, m) => self.backend.clock(h, m)?,
            TimeOfDay(Some(hours)) => self.backend.set_time_of_day(hours.rem_euclid(24.))?,
            TimeOfDay(None) => {
                if self.backend.controls.sun.is_some() {
                    self.backend.toggle_time_override()?;
                }
            }
            Save(name) => self.save_spot(name)?,
            Recall(name) => self.recall_spot(&name)?,
            RenameSpot(old, name) => self.rename_spot(old, name)?,
            DeleteSpot(name) => {
                self.spots.remove(&name).context("Spot no longer exists")?;
                self.pending.push(Write::RemoveSpot(name));
            }
            SelectPath(name) => {
                let i = self
                    .tool
                    .paths()
                    .iter()
                    .position(|p| p.name == name)
                    .context("Path no longer exists")?;
                self.tool.select_path(i);
            }
            RenamePath(old, name) => self.rename_path(old, name)?,
            ImportPath(path) => {
                self.tool.import_path(path);
                self.save_path();
            }
            Edit(action) => {
                ensure!(
                    self.tool.enabled() || matches!(action, Action::AddPath | Action::DeletePath),
                    "Enable the camera first"
                );
                let events = self.tool.edit(&mut self.backend, action)?;
                self.events(events);
            }
            Fov(degrees) => {
                ensure!(
                    self.tool.enabled() && (1.0..=179.).contains(&degrees),
                    "Enable the camera and choose a valid FoV"
                );
                self.tool.playback.stop();
                let mut pose = self.tool.controller.pose();
                pose.fov = degrees.to_radians();
                self.tool.controller.set_pose(pose);
            }
            Seek(time) => {
                ensure!(self.tool.enabled(), "Enable the camera first");
                self.tool.seek(time);
                self.tool.playback.pause();
            }
            SelectNode(i) => self.select_node(i)?,
            Retime(time) => self.path()?.retime(time)?,
            RetimeNode(i, time) => self.path()?.retime_at(i, time)?,
            NodePose(i, pose) => self.pose_node(i, pose)?,
            NodeValue(i, channel, value) => self.path()?.set_value(i, channel, value)?,
            NodeCurve(i, channel, curve) => self.path()?.set_curve(i, channel, curve)?,
            NodePreset(i, channel, preset) => self.path()?.apply_preset(i, channel, preset)?,
            Shape(t, e) => self.path()?.shape(t, e)?,
            Mode(mode) => {
                let player = self.backend.player()?;
                self.path()?.set_mode(mode, player)?;
            }
            Loop => {
                let p = self.path()?;
                p.looping = !p.looping;
            }
            Constant => {
                let p = self.path()?;
                p.constant_speed = !p.constant_speed;
            }
            Duration(seconds) => self.path()?.set_duration(seconds)?,
        }
        if edits_path {
            self.save_path();
        }
        Ok(())
    }

    /// Where the picture is taken from: the free camera, or the game's own
    /// while that is off.
    fn view(&mut self) -> Result<Pose> {
        if self.tool.enabled() {
            Ok(self.tool.controller.pose())
        } else {
            self.backend.game_pose()
        }
    }

    fn ensure_new_spot(&self, name: &str) -> Result<()> {
        ensure!(
            !name.trim().is_empty() && !self.spots.contains_key(name),
            "Choose a unique spot name"
        );
        Ok(())
    }

    fn save_spot(&mut self, name: String) -> Result<()> {
        self.ensure_new_spot(&name)?;
        let pose = self.view()?;
        self.spots.insert(name.clone(), pose);
        self.pending.push(Write::Spot(name, pose));
        Ok(())
    }

    fn recall_spot(&mut self, name: &str) -> Result<()> {
        let pose = *self.spots.get(name).context("Spot no longer exists")?;
        self.tool.set_enabled(&mut self.backend, true)?;
        self.tool.playback.stop();
        self.tool.controller.set_pose(pose);
        Ok(())
    }

    fn rename_spot(&mut self, old: String, name: String) -> Result<()> {
        self.ensure_new_spot(&name)?;
        let pose = self.spots.remove(&old).context("Spot no longer exists")?;
        self.spots.insert(name.clone(), pose);
        self.pending.push(Write::Spot(name, pose));
        self.pending.push(Write::RemoveSpot(old));
        Ok(())
    }

    fn rename_path(&mut self, old: String, name: String) -> Result<()> {
        ensure!(
            !name.trim().is_empty() && self.tool.paths().iter().all(|p| p.name != name),
            "Choose a unique path name"
        );
        let path = self.path()?;
        ensure!(path.name == old, "Select the path again");
        path.name = name;
        self.save_path();
        self.pending.push(Write::RemovePath(old));
        Ok(())
    }

    /// Select keyframe `i` and, with the camera on, look through it.
    fn select_node(&mut self, i: usize) -> Result<()> {
        let enabled = self.tool.enabled();
        let path = self.tool.active_path_mut().context("Select a path")?;
        ensure!(path.select(i), "Node no longer exists");
        if !enabled {
            return Ok(());
        }
        let frame = path.nodes()[i].frame;
        let basis = if path.mode() == Mode::PlayerRelative {
            self.backend.player()?.context("Player unavailable")?
        } else {
            Transform::default()
        };
        self.tool.playback.stop();
        self.tool.controller.set_pose(basis.apply(frame.pose));
        if let Some(hour) = frame.time_of_day {
            self.backend.set_time_of_day(hour)?;
        }
        if let Some(speed) = frame.game_speed {
            self.backend.set_speed(speed)?;
        }
        Ok(())
    }

    /// Move keyframe `i` to a world-space pose.
    fn pose_node(&mut self, i: usize, pose: Pose) -> Result<()> {
        let player = self.backend.player()?;
        let path = self.path()?;
        let frame = Frame {
            pose,
            ..Default::default()
        };
        let local = path.record(frame, player)?;
        path.set_pose(i, local.pose)?;
        Ok(())
    }

    fn tick(&mut self, mut input: Input, dt: f32) -> Result<()> {
        self.backend.sample(&mut input);
        self.backend.step()?;
        self.backend.input = input;
        let events = self.tool.tick(&mut self.backend, dt)?;
        self.events(events);
        if self.tool.enabled() {
            self.backend.carry(self.tool.controller.pose().position)?;
        }
        // Simulated lighting outlives the free camera, like a sun override.
        if !self.tool.enabled() {
            self.backend.overlay(&[])?;
        }
        Ok(())
    }
}

pub(crate) struct Worker {
    pub session: Arc<Mutex<Session>>,
    thread: std::thread::JoinHandle<()>,
}

impl Worker {
    pub fn start(game: Game, mock: bool) -> Result<Self> {
        ensure!(
            supported(game),
            "The camera tool doesn't support this game yet"
        );
        let data = veyveytool_storage::global()?.camera(key(game))?;
        let mut session = Session::new(game, data, mock);
        // A crash mid-shot can leave the game paused or its camera frozen.
        let _ = session.backend.restore();
        Self::spawn(session)
    }

    fn spawn(session: Session) -> Result<Self> {
        let session = Arc::new(Mutex::new(session));
        let frames = Arc::downgrade(&session);
        let runtime = tokio::runtime::Handle::current();
        let thread = std::thread::Builder::new()
            .name("veyveytool-camera".into())
            .spawn(move || {
                let _context = runtime.enter();
                let mut reader = veyveytool_controller::PadReader::open()
                    .map_err(|error| {
                        if let Some(frames) = frames.upgrade() {
                            frames.blocking_lock().error = Some(error);
                        }
                    })
                    .ok();
                let mut previous = Instant::now();
                let mut block = None;
                loop {
                    let start = Instant::now();
                    let tick;
                    let input = reader
                        .as_mut()
                        .map_or_else(|| Ok(Input::default()), |source| source.sample(block));
                    {
                        let Some(frames) = frames.upgrade() else {
                            break;
                        };
                        let mut state = frames.blocking_lock();
                        if state.stopped {
                            break;
                        }
                        let now = Instant::now();
                        let dt = (now - previous).as_secs_f32().min(0.1);
                        previous = now;
                        if let Err(error) = input.and_then(|i| state.tick(i, dt)) {
                            state.error = Some(format!("{error:#}"));
                        }
                        block = state.backend.blocked;
                        tick = if state.tool.enabled() {
                            FLYING_TICK
                        } else {
                            IDLE_TICK
                        };
                    }
                    std::thread::sleep(tick.saturating_sub(start.elapsed()));
                }
            })?;
        Ok(Self { session, thread })
    }

    pub async fn publish(&self, snapshot: &mut crate::service::Snapshot) -> Result<()> {
        let error = {
            let mut state = self.session.lock().await;
            snapshot.camera = Some(Arc::new(state.snapshot()));
            state.error.take()
        };
        self.save().await?;
        if let Some(error) = error {
            anyhow::bail!("{error}");
        }
        Ok(())
    }

    /// Write what changed to the storage. What can't be written waits for the
    /// next time.
    pub async fn save(&self) -> Result<()> {
        let mut unsaved = self.session.lock().await.take_unsaved();
        let result = unsaved.save();
        let mut state = self.session.lock().await;
        state.pending.splice(..0, unsaved.writes);
        result
    }

    /// Give the game everything back and end the frames. When it doesn't take
    /// it, they go on and this can be called again.
    pub async fn release(&self) -> Result<()> {
        let mut state = self.session.lock().await;
        if state.backend.attached() {
            state.backend.restore()?;
        }
        state.stopped = true;
        Ok(())
    }

    /// Wait for the thread of a camera that was [released](Self::release).
    /// Returns what still has to be saved, and whether the thread failed.
    pub async fn end(self) -> (Unsaved, Result<()>) {
        let ended = self.thread.join();
        (
            self.session.lock().await.take_unsaved(),
            ended.map_err(|_| anyhow::anyhow!("Camera worker failed")),
        )
    }
}

#[cfg(test)]
mod tests;
