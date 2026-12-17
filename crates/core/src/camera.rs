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
const FRAME: Duration = Duration::from_nanos(1_000_000_000 / 180);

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
    fn path(&mut self) -> Result<&mut CameraPath> {
        self.tool.active_path_mut().context("Select a path")
    }

    pub(crate) fn apply(&mut self, command: Command) -> Result<()> {
        use Command::*;
        let b = &mut self.backend;
        let edit_path = matches!(
            command,
            Retime(_)
                | Shape(..)
                | Mode(_)
                | Loop
                | Constant
                | Duration(_)
                | RetimeNode(..)
                | NodePose(..)
                | NodeValue(..)
                | NodeCurve(..)
                | NodePreset(..)
        );
        let caps = b.caps;
        match command {
            Speed(_) | ToggleSpeed if !caps.speed => {
                anyhow::bail!("This game has no speed control yet")
            }
            Sun(_) | ToggleSun | Clock(..) | TimeOfDay(_) if !caps.time_of_day => {
                anyhow::bail!("This game has no time of day")
            }
            Enable(on) => self.tool.set_enabled(b, on)?,
            Bindings(bindings) => {
                self.tool.config.bindings = bindings;
                self.pending.push(Write::Config(self.tool.config.clone()));
            }
            Pause => b.set_paused(!b.paused()?)?,
            Advance => b.skip_frames(1)?,
            Hud => {
                b.toggle_hud()?;
            }
            Stealth => b.set_effect(Effect::Stealth, !b.controls.stealth)?,
            HideModel => b.set_effect(Effect::HiddenModel, !b.controls.model_hidden)?,
            PlayerToCamera => {
                let pose = if self.tool.enabled() {
                    self.tool.controller.pose()
                } else {
                    b.game_pose()?
                };
                b.player_to(pose.position)?;
            }
            PlayerBack => b.player_back()?,
            NoClip => {
                ensure!(self.tool.enabled(), "Turn the camera on first");
                let position = self.tool.controller.pose().position;
                b.set_noclip(!b.controls.noclip, position)?;
            }
            ToggleSpeed => {
                b.toggle_speed()?;
            }
            Speed(value) => b.set_speed(value)?,
            ToggleSun => {
                b.toggle_time_override()?;
            }
            Sun(hour) => b.set_time_of_day(hour)?,
            Clock(h, m) => b.clock(h, m)?,
            Save(name) => {
                ensure!(
                    !name.trim().is_empty() && !self.spots.contains_key(&name),
                    "Choose a unique spot name"
                );
                let pose = if self.tool.enabled() {
                    self.tool.controller.pose()
                } else {
                    b.game_pose()?
                };
                self.spots.insert(name.clone(), pose);
                self.pending.push(Write::Spot(name, pose));
            }
            RenameSpot(old, name) => {
                ensure!(
                    !name.trim().is_empty() && !self.spots.contains_key(&name),
                    "Choose a unique spot name"
                );
                let pose = self.spots.remove(&old).context("Spot no longer exists")?;
                self.spots.insert(name.clone(), pose);
                self.pending.push(Write::Spot(name, pose));
                self.pending.push(Write::RemoveSpot(old));
            }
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
            RenamePath(old, name) => {
                ensure!(
                    !name.trim().is_empty() && self.tool.paths().iter().all(|p| p.name != name),
                    "Choose a unique path name"
                );
                ensure!(self.path()?.name == old, "Select the path again");
                self.path()?.name = name;
                self.save_path();
                self.pending.push(Write::RemovePath(old));
            }
            ImportPath(path) => {
                self.tool.import_path(path);
                self.save_path();
            }
            Edit(action) => {
                ensure!(
                    self.tool.enabled() || matches!(action, Action::AddPath | Action::DeletePath),
                    "Enable the camera first"
                );
                let events = self.tool.edit(b, action)?;
                self.events(events);
            }
            Recall(name) => {
                let pose = *self.spots.get(&name).context("Spot no longer exists")?;
                self.tool.set_enabled(b, true)?;
                self.tool.playback.stop();
                self.tool.controller.set_pose(pose);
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
            SelectNode(i) => {
                let enabled = self.tool.enabled();
                let path = self.tool.active_path_mut().context("Select a path")?;
                ensure!(path.select(i), "Node no longer exists");
                if !enabled {
                    return Ok(());
                }
                let frame = path.nodes()[i].frame;
                let basis = if path.mode() == veyveytool_camera::Mode::PlayerRelative {
                    b.player()?.context("Player unavailable")?
                } else {
                    Transform::default()
                };
                self.tool.playback.stop();
                self.tool.controller.set_pose(basis.apply(frame.pose));
                if let Some(hour) = frame.time_of_day {
                    b.set_time_of_day(hour)?;
                }
                if let Some(speed) = frame.game_speed {
                    b.set_speed(speed)?;
                }
            }
            Retime(time) => self.path()?.retime(time)?,
            TimeOfDay(Some(hours)) => b.set_time_of_day(hours.rem_euclid(24.))?,
            TimeOfDay(None) => {
                if b.controls.sun.is_some() {
                    b.toggle_time_override()?;
                }
            }
            RetimeNode(i, time) => self.path()?.retime_at(i, time)?,
            NodePose(i, pose) => {
                let player = b.player()?;
                let path = self.path()?;
                let local = path.record(
                    veyveytool_camera::Frame {
                        pose,
                        ..Default::default()
                    },
                    player,
                )?;
                path.set_pose(i, local.pose)?;
            }
            NodeValue(i, channel, value) => self.path()?.set_value(i, channel, value)?,
            NodeCurve(i, channel, curve) => self.path()?.set_curve(i, channel, curve)?,
            NodePreset(i, channel, preset) => self.path()?.apply_preset(i, channel, preset)?,
            Shape(t, e) => self.path()?.shape(t, e)?,
            Mode(mode) => {
                let player = b.player()?;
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
        if edit_path {
            self.save_path();
        }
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
                    }
                    std::thread::sleep(FRAME.saturating_sub(start.elapsed()));
                }
            })?;
        Ok(Self { session, thread })
    }
    pub async fn publish(&self, snapshot: &mut crate::service::Snapshot) -> Result<()> {
        let mut state = self.session.lock().await;
        snapshot.camera = Some(Arc::new(state.snapshot()));
        let pending = std::mem::take(&mut state.pending);
        let error = state.error.take();
        let game = state.backend.game;
        drop(state);
        for (i, save) in pending.iter().enumerate() {
            if let Err(error) = save.write(veyveytool_storage::global()?, game) {
                self.session
                    .lock()
                    .await
                    .pending
                    .splice(..0, pending.into_iter().skip(i));
                return Err(error);
            }
        }
        if let Some(error) = error {
            anyhow::bail!("{error}");
        }
        Ok(())
    }
    pub async fn stop(self) -> Result<()> {
        let mut state = self.session.lock().await;
        state.stopped = true;
        let restore = if state.backend.attached() {
            state.backend.restore()
        } else {
            Ok(())
        };
        let pending = std::mem::take(&mut state.pending);
        let game = state.backend.game;
        drop(state);
        self.thread
            .join()
            .map_err(|_| anyhow::anyhow!("Camera worker failed"))?;
        for save in pending {
            save.write(veyveytool_storage::global()?, game)?;
        }
        restore
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Command::*;

    #[test]
    fn editor_and_pad_share_the_persisted_library() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let db = Storage::open(tmp.path(), None)?;
        let mut s = Session::new(Game::EldenRing, CameraData::default(), true);
        s.apply(Enable(true))?;
        s.apply(Save("Wide".into()))?;
        s.apply(RenameSpot("Wide".into(), "Bridge".into()))?;
        s.apply(Edit(Action::Save(Slot::Two)))?;
        s.apply(Edit(Action::AddNode))?;
        s.apply(Fov(45.))?;
        let mut input = Input::default();
        input.gamepad.buttons.insert(Button::South);
        s.tick(input, 0.01)?;
        s.apply(Mode(veyveytool_camera::Mode::PlayerRelative))?;
        s.apply(Duration(4.))?;
        s.apply(Seek(2.))?;
        s.tick(Input::default(), 0.01)?;
        let view = s.snapshot();
        assert!(!view.markers.is_empty());
        assert!((view.pose.fov.to_degrees() - 52.5).abs() < 0.001);
        s.apply(Shape(0.25, 0.7))?;
        s.apply(Pause)?;
        s.apply(Stealth)?;
        // Elden Ring has no way to fade the model.
        assert!(s.apply(HideModel).is_err());
        s.apply(Hud)?;
        s.apply(Speed(0.2))?;
        s.apply(Enable(false))?;
        let view = s.snapshot();
        assert!(view.controls.hud && !view.controls.stealth && !view.controls.paused);
        assert!(view.markers.is_empty() && !view.controls.speed_enabled);
        for write in s.pending {
            write.write(&db, Game::EldenRing)?;
        }
        let loaded = db.camera(key(Game::EldenRing))?;
        assert_eq!(loaded.paths[0].duration(), 4.);
        assert_eq!(loaded.paths[0].nodes()[1].ease, 0.7);
        assert_eq!(loaded.poses["Bridge"], loaded.slots[&Slot::Two]);
        assert!(!loaded.poses.contains_key("Wide"));
        Ok(())
    }

    #[test]
    fn dark_souls_simulates_lighting_and_pauses_by_speed() -> Result<()> {
        let mut s = Session::new(Game::DarkSouls1, CameraData::default(), true);
        s.apply(Enable(true))?;
        let caps = s.snapshot().capabilities;
        assert_eq!(Some(caps), Capabilities::of(Game::DarkSouls1));
        assert!(caps.pause && caps.speed && caps.hud && caps.stealth && caps.hide_model);
        assert!(caps.time_of_day && caps.simulated_lighting);
        // No world clock: lighting is simulated and never touches game time.
        assert!(s.apply(Clock(6, 0)).is_err());
        assert_eq!(s.snapshot().controls.clock, None);
        s.apply(TimeOfDay(Some(22.)))?;
        assert_eq!(s.snapshot().controls.sun, Some(22.));
        // DSR grades the picture with its own filter, so no overlay tint.
        assert_eq!(s.backend.tint(), None);
        let mut ds3 = Session::new(Game::DarkSouls3, CameraData::default(), true);
        ds3.apply(TimeOfDay(Some(22.)))?;
        assert!(ds3.backend.tint().is_some_and(|[_, _, _, a]| a > 100));
        ds3.apply(TimeOfDay(Some(12.)))?;
        assert_eq!(ds3.backend.tint(), None);
        for command in [Pause, Advance, Speed(0.5), Hud, Stealth, HideModel] {
            s.apply(command)?;
        }
        let view = s.snapshot();
        assert!(view.controls.speed_enabled && !view.controls.hud);
        assert!(view.controls.stealth && view.controls.model_hidden);
        // Each one turns off on its own.
        s.apply(Stealth)?;
        let view = s.snapshot();
        assert!(!view.controls.stealth && view.controls.model_hidden);
        // The player goes to the camera and back; DS2 can't move it yet.
        assert!(s.apply(PlayerBack).is_err());
        s.apply(PlayerToCamera)?;
        s.apply(PlayerToCamera)?;
        assert!(s.snapshot().controls.player_moved);
        s.apply(PlayerBack)?;
        assert!(!s.snapshot().controls.player_moved);
        // Noclip needs the free camera, ends with it, and leaves the player
        // where the camera took it.
        let mut er = Session::new(Game::EldenRing, CameraData::default(), true);
        assert!(er.apply(NoClip).is_err());
        er.apply(Enable(true))?;
        er.apply(NoClip)?;
        er.tick(Input::default(), 0.01)?;
        assert!(er.snapshot().controls.noclip && er.snapshot().controls.player_moved);
        er.apply(Enable(false))?;
        let controls = er.snapshot().controls;
        assert!(!controls.noclip && controls.player_moved);
        er.apply(Enable(true))?;
        er.apply(NoClip)?;
        er.apply(PlayerBack)?;
        assert!(!er.snapshot().controls.noclip && !er.snapshot().controls.player_moved);
        let mut ds2 = Session::new(Game::DarkSouls2, CameraData::default(), true);
        assert!(ds2.apply(PlayerToCamera).is_err());
        assert!(!ds2.snapshot().capabilities.noclip);
        ds2.apply(Enable(true))?;
        assert!(ds2.apply(NoClip).is_err());
        assert!(
            !Capabilities::of(Game::EldenRing)
                .unwrap()
                .simulated_lighting
        );
        assert_eq!(key(Game::DarkSouls1), "dark-souls-1");
        assert!(!supported(Game::Bloodborne));
        Ok(())
    }

    #[test]
    fn frame_worker_serializes_and_stops_before_detach() -> Result<()> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let mut session = Session::new(Game::EldenRing, CameraData::default(), true);
                session.apply(Enable(true))?;
                let mut path = CameraPath::default();
                path.add(Frame::default());
                path.add(Frame::default());
                session.tool.add_path(path);
                session.apply(Edit(Action::PlayPause))?;
                let worker = Worker::spawn(session)?;
                let shared = worker.session.clone();
                let guard = shared.lock().await;
                let position = guard.tool.playback.time();
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                assert_eq!(guard.tool.playback.time(), position);
                drop(guard);
                tokio::time::timeout(std::time::Duration::from_secs(2), async {
                    while shared.lock().await.tool.playback.time() <= position {
                        tokio::time::sleep(FRAME).await;
                    }
                })
                .await?;
                let mut snapshot = crate::service::Snapshot::default();
                worker.publish(&mut snapshot).await?;
                assert!(snapshot.camera.unwrap().enabled);
                worker.stop().await?;
                let guard = shared.lock().await;
                assert!(guard.stopped && guard.backend.blocked.is_none());
                Ok(())
            })
    }

    #[test]
    fn session_records_and_plays_per_keyframe_game_speed() -> Result<()> {
        let mut s = Session::new(Game::EldenRing, CameraData::default(), true);
        s.apply(Enable(true))?;
        s.apply(Speed(0.25))?;
        s.apply(Edit(Action::AddNode))?;
        s.apply(Speed(0.75))?;
        s.apply(Edit(Action::AddNode))?;
        let path = s.snapshot().path.unwrap();
        assert_eq!(path.nodes()[0].frame.game_speed, Some(0.25));
        assert_eq!(path.nodes()[1].frame.game_speed, Some(0.75));
        s.apply(SelectNode(0))?;
        assert!((s.snapshot().controls.speed - 0.25).abs() < 0.001);
        s.apply(Seek(0.5))?;
        s.tick(Input::default(), 0.01)?;
        assert!((s.snapshot().controls.speed - 0.5).abs() < 0.001);
        assert!(s.snapshot().controls.speed_enabled);
        s.apply(Enable(false))?;
        assert!(!s.snapshot().controls.speed_enabled);
        Ok(())
    }

    #[test]
    fn time_of_day_survives_camera_off_and_on_until_released() -> Result<()> {
        let mut s = Session::new(Game::EldenRing, CameraData::default(), true);
        s.apply(TimeOfDay(Some(18.5)))?;
        s.apply(Enable(true))?;
        s.apply(Enable(false))?;
        assert_eq!(s.snapshot().controls.sun, Some(18.5));
        s.apply(TimeOfDay(Some(25.)))?;
        assert_eq!(s.snapshot().controls.sun, Some(1.));
        s.apply(TimeOfDay(None))?;
        assert_eq!(s.snapshot().controls.sun, None);
        Ok(())
    }

    #[test]
    fn timeline_commands_edit_and_save_the_path() -> Result<()> {
        let mut s = Session::new(Game::EldenRing, CameraData::default(), true);
        s.apply(Enable(true))?;
        s.apply(Edit(Action::AddNode))?;
        s.apply(Edit(Action::AddNode))?;
        s.apply(Edit(Action::AddNode))?;
        s.pending.clear();
        s.apply(RetimeNode(1, 0.5))?;
        s.apply(NodeValue(1, Channel::Fov, Some(0.4)))?;
        s.apply(NodePreset(1, Channel::Fov, CurvePreset::Smooth))?;
        let pose = Pose {
            position: Vec3::new(3., 1., 2.),
            ..Pose::default()
        };
        s.apply(NodePose(2, pose))?;
        let path = s.snapshot().path.unwrap();
        assert_eq!(path.nodes()[1].time, 0.5);
        assert_eq!(path.nodes()[1].frame.pose.fov, 0.4);
        assert_eq!(
            path.curve(1, Channel::Fov).unwrap().interpolation,
            Interpolation::Bezier
        );
        assert_eq!(path.nodes()[2].frame.pose.position, pose.position);
        assert_eq!(s.pending.len(), 4);
        // Keys can be selected (and so inspected) with the camera off.
        s.apply(Enable(false))?;
        s.apply(SelectNode(0))?;
        assert_eq!(s.snapshot().path.unwrap().active(), Some(0));
        Ok(())
    }

    #[test]
    fn agent_export_and_import_round_trip_and_persist() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let db = Storage::open(tmp.path(), None)?;
        let file = tmp.path().join("my shot.json");

        let mut exporter = Session::new(Game::EldenRing, CameraData::default(), true);
        exporter.apply(Enable(true))?;
        exporter.apply(Edit(Action::AddPath))?;
        exporter.apply(RenamePath("Path 1".into(), "Erdtree Pan".into()))?;
        exporter.apply(Sun(19.5))?;
        exporter.apply(Speed(0.4))?;
        exporter.apply(Edit(Action::AddNode))?;
        exporter.apply(Fov(42.))?;
        exporter.apply(Sun(21.0))?;
        exporter.apply(Speed(0.8))?;
        exporter.apply(Edit(Action::AddNode))?;
        exporter.apply(Shape(0.3, 0.6))?;
        exporter.apply(Duration(5.0))?;
        exporter.apply(Loop)?;
        exporter.apply(Constant)?;
        exporter.apply(Mode(veyveytool_camera::Mode::PlayerRelative))?;

        let exported_state = exporter.agent(&format!("export {}", file.display()))?;
        assert_eq!(exported_state["path"]["name"], "Erdtree Pan");
        assert_eq!(exported_state["path"]["constant_speed"], true);

        let mut importer = Session::new(Game::EldenRing, CameraData::default(), true);
        let first = importer.agent(&format!("import {}", file.display()))?;
        assert_eq!(first["path"]["name"], "Erdtree Pan");
        assert_eq!(first["path"]["nodes"], 2);
        assert_eq!(first["path"]["duration"], 5.0);
        assert_eq!(first["path"]["mode"], "PlayerRelative");
        assert_eq!(first["path"]["looping"], true);
        assert_eq!(first["path"]["constant_speed"], true);

        // Importing the same path again gets a unique name and becomes active.
        let second = importer.agent(&format!("import {}", file.display()))?;
        assert_eq!(second["path"]["name"], "Erdtree Pan 2");
        assert_eq!(importer.tool.paths().len(), 2);

        // Persist via Write path and reload from SQLite.
        for write in importer.pending.drain(..) {
            write.write(&db, Game::EldenRing)?;
        }
        let loaded = db.camera(key(Game::EldenRing))?;
        assert_eq!(loaded.paths.len(), 2);
        let orig = exporter.snapshot().path.unwrap();
        let reloaded = loaded
            .paths
            .iter()
            .find(|p| p.name == "Erdtree Pan")
            .unwrap();
        assert_eq!(reloaded.mode(), orig.mode());
        assert_eq!(reloaded.looping, orig.looping);
        assert_eq!(reloaded.constant_speed, orig.constant_speed);
        assert_eq!(reloaded.nodes(), orig.nodes());

        // Wrong-game file is rejected cleanly.
        let other_file = tmp.path().join("other.json");
        let other = SharedPath::new("dark-souls-3", orig, None).to_json()?;
        std::fs::write(&other_file, other)?;
        assert!(
            importer
                .agent(&format!("import {}", other_file.display()))
                .is_err()
        );
        assert_eq!(importer.tool.paths().len(), 2);
        Ok(())
    }
}
