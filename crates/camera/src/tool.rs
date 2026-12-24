//! Frame dispatch. The caller handles persistence off the frame thread.
use super::*;
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Camera(bool),
    InputBlocked(bool),
    Locked(bool),
    Paused(bool),
    HudVisible(bool),
    SpeedEnabled(bool),
    TimeOverride(bool),
    Saved(Slot),
    Recalled(Slot),
    PathChanged,
    PathDeleted(String),
    Playback(State),
    Detached,
}

#[derive(Default)]
pub struct CameraTool {
    pub config: Config,
    pub controller: Controller,
    pub playback: Playback,
    pub slots: BTreeMap<Slot, Pose>,
    paths: Vec<CameraPath>,
    active: Option<usize>,
    enabled: bool,
    blocked: Option<Device>,
    previous: Input,
    pub hide_overlay: bool,
}

impl CameraTool {
    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn paths(&self) -> &[CameraPath] {
        &self.paths
    }
    pub fn seek(&mut self, time: f32) {
        if let Some(i) = self.active
            && !self.paths[i].nodes().is_empty()
        {
            self.playback.seek(&self.paths[i], time);
        }
    }
    pub fn active_path(&self) -> Option<&CameraPath> {
        self.paths.get(self.active?)
    }
    pub fn active_path_mut(&mut self) -> Option<&mut CameraPath> {
        self.paths.get_mut(self.active?)
    }
    pub fn select_path(&mut self, i: usize) -> bool {
        if i >= self.paths.len() {
            return false;
        }
        self.playback.stop();
        self.active = Some(i);
        true
    }
    pub fn add_path(&mut self, path: CameraPath) {
        self.paths.push(path);
        self.select_path(self.paths.len() - 1);
    }
    /// Add an imported path with a unique name, making it the active path.
    pub fn import_path(&mut self, mut path: CameraPath) -> String {
        let existing: Vec<&str> = self.paths.iter().map(|p| p.name.as_str()).collect();
        let name = unique_path_name(&existing, &path.name);
        path.name = name.clone();
        self.add_path(path);
        name
    }
    pub fn delete_path(&mut self) -> Option<CameraPath> {
        let i = self.active?;
        self.playback.stop();
        let path = self.paths.remove(i);
        self.active = self.paths.len().checked_sub(1).map(|last| last.min(i));
        Some(path)
    }
    fn new_path(&mut self) {
        let mut n = self.paths.len() + 1;
        while self.paths.iter().any(|p| p.name == format!("Path {n}")) {
            n += 1;
        }
        self.add_path(CameraPath::new(format!("Path {n}"), Mode::World));
    }

    pub fn set_enabled(&mut self, b: &mut impl CameraBackend, enabled: bool) -> Result<()> {
        if self.enabled == enabled {
            return Ok(());
        }
        if enabled {
            let pose = b.game_pose()?;
            b.enable_camera(true)?;
            self.enabled = true;
            self.controller = Controller::new(pose);
            let block = Some(self.config.settings.device);
            if let Err(error) = b.block_input(block) {
                b.enable_camera(false)?;
                self.enabled = false;
                return Err(error);
            }
            self.blocked = block;
        } else {
            b.block_input(None)?;
            self.blocked = None;
            b.enable_camera(false)?;
            self.enabled = false;
            self.playback.stop();
            b.overlay(&[])?;
        }
        Ok(())
    }

    /// Drive one frame using real elapsed seconds, independent of game speed and pause.
    pub fn tick(&mut self, b: &mut impl CameraBackend, dt: f32) -> Result<Vec<Event>> {
        use Action::*;
        ensure!(dt.is_finite() && dt >= 0., "Invalid frame interval");
        let mut events = vec![];
        if !b.attached() {
            if self.enabled {
                events.push(Event::Detached);
            }
            self.enabled = false;
            self.playback.stop();
            self.blocked = None;
            self.previous = Input::default();
            return Ok(events);
        }
        let input = b.input()?;
        let device = self.config.settings.device;
        let mut actions = self.config.bindings.actions(&input, &self.previous, device);
        // While the game gets the keyboard, letters walk the player, so they
        // must not fly the camera too.
        if self.enabled
            && !matches!(self.blocked, Some(Device::KeyboardMouse | Device::Both))
            && input.keys.iter().any(|k| matches!(k, Key::Char(_)))
        {
            let mut no_letters = input.clone();
            no_letters.keys.retain(|k| !matches!(k, Key::Char(_)));
            let flying = self
                .config
                .bindings
                .actions(&no_letters, &self.previous, device);
            actions.retain(|a| !a.continuous_camera() || flying.contains(a));
        }
        self.previous = input;
        if actions.contains(&ToggleCamera) {
            self.set_enabled(b, !self.enabled)?;
            events.push(Event::Camera(self.enabled));
        }
        if actions.contains(&TogglePause) {
            let paused = !b.paused()?;
            b.set_paused(paused)?;
            events.push(Event::Paused(paused));
        }
        if actions.contains(&ToggleHud) {
            events.push(Event::HudVisible(b.toggle_hud()?));
        }
        if actions.contains(&SkipFrames) {
            b.skip_frames(self.config.settings.skip_frames)?;
        }
        if actions.contains(&ToggleSpeed) {
            events.push(Event::SpeedEnabled(b.toggle_speed()?));
        }
        if actions.contains(&ToggleTimeOverride) {
            events.push(Event::TimeOverride(b.toggle_time_override()?));
        }
        let axis =
            |a, b| i32::from(actions.contains(&a)) as f32 - i32::from(actions.contains(&b)) as f32;
        let speed = axis(IncreaseSpeed, DecreaseSpeed);
        if speed != 0. {
            b.set_speed((b.speed()? + dt * speed).max(0.01))?;
        }
        let hours = axis(Later, Earlier);
        if hours != 0.
            && let Some(time) = b.time_of_day()?
        {
            let rate = if self.previous.modifiers.shift {
                0.1
            } else {
                1.
            };
            b.set_time_of_day((time + hours * dt * rate).rem_euclid(24.))?;
        }
        if !self.enabled {
            return Ok(events);
        }
        if actions.contains(&ToggleInput) || self.blocked.is_some_and(|d| d != device) {
            let block = if actions.contains(&ToggleInput) && self.blocked.is_some() {
                None
            } else {
                Some(device)
            };
            b.block_input(block)?;
            self.blocked = block;
            events.push(Event::InputBlocked(block.is_some()));
        }
        if actions.contains(&MovePlayer) {
            if b.supports_pawn() {
                actions.remove(&AddNode);
                b.move_pawn(&self.previous.gamepad, dt)?;
            } else {
                actions.remove(&MovePlayer);
            }
        }
        let player = if self
            .active_path()
            .is_some_and(|p| p.mode() == Mode::PlayerRelative)
        {
            b.player()?
        } else {
            None
        };
        for &action in &actions {
            self.dispatch(b, action, player, &mut events)?;
        }
        let pose = if self.playback.state != State::Stopped {
            let path = &self.paths[self.active.context("No active path")?];
            let basis = path.basis(player).context("Player unavailable")?;
            let state = self.playback.state;
            self.playback.advance(path, dt);
            if self.playback.state != state {
                events.push(Event::Playback(self.playback.state));
            }
            let frame = path
                .frame(self.playback.time())
                .context("Empty camera path")?;
            self.controller.set_pose(basis.apply(frame.pose));
            if let Some(hours) = frame.time_of_day {
                b.set_time_of_day(hours)?;
            }
            if let Some(speed) = frame.game_speed {
                b.set_speed(speed)?;
            }
            self.controller.output(&self.config.settings, dt)
        } else {
            let pose = self
                .controller
                .update(&self.previous, &actions, &self.config.settings, dt);
            if actions.contains(&ToggleLock) {
                events.push(Event::Locked(self.controller.locked));
            }
            pose
        };
        b.write_pose(pose)?;
        let viewport = b.viewport();
        let markers = if !self.hide_overlay
            && let Some(path) = self.active_path()
        {
            let aspect = viewport.x as f32 / viewport.y.max(1) as f32;
            let time = (self.playback.state != State::Stopped).then_some(self.playback.time());
            path.overlay(player, time, aspect)
        } else {
            vec![]
        };
        b.overlay(&markers)?;
        Ok(events)
    }

    /// Run a discrete editor command through the same path as a binding.
    pub fn edit(&mut self, b: &mut impl CameraBackend, action: Action) -> Result<Vec<Event>> {
        let player = if self
            .active_path()
            .is_some_and(|p| p.mode() == Mode::PlayerRelative)
        {
            b.player()?
        } else {
            None
        };
        let mut events = Vec::new();
        self.dispatch(b, action, player, &mut events)?;
        Ok(events)
    }

    fn dispatch(
        &mut self,
        b: &mut impl CameraBackend,
        action: Action,
        player: Option<Transform>,
        events: &mut Vec<Event>,
    ) -> Result<()> {
        use Action::*;
        match action {
            Save(slot) => {
                self.slots.insert(slot, self.controller.pose());
                events.push(Event::Saved(slot));
            }
            Recall(slot) => {
                if let Some(&pose) = self.slots.get(&slot) {
                    self.playback.stop();
                    self.controller.set_pose(pose);
                    events.push(Event::Recalled(slot));
                }
            }
            AddPath => {
                self.new_path();
                events.push(Event::PathChanged);
            }
            DeletePath => {
                if let Some(path) = self.delete_path() {
                    events.push(Event::PathDeleted(path.name));
                }
            }
            Stop => {
                self.playback.stop();
                events.push(Event::Playback(State::Stopped));
            }
            PlayPause => {
                if let Some(i) = self.active {
                    if self.playback.state == State::Playing {
                        self.playback.pause();
                    } else {
                        self.playback.play(&self.paths[i]);
                    }
                    events.push(Event::Playback(self.playback.state));
                }
            }
            AddNode | InsertBefore | InsertAfter | ReplaceNode => {
                if self.active.is_none() && action == AddNode {
                    self.new_path();
                }
                let frame = Frame {
                    pose: self.controller.pose(),
                    time_of_day: b.time_of_day()?,
                    game_speed: b.speed_enabled()?.then(|| b.speed()).transpose()?,
                };
                let Some(path) = self.active_path_mut() else {
                    return Ok(());
                };
                let frame = path.record(frame, player)?;
                match action {
                    AddNode => path.add(frame)?,
                    InsertBefore => path.insert_before(frame)?,
                    InsertAfter => path.insert_after(frame)?,
                    _ => {
                        if path.replace(frame).is_none() {
                            return Ok(());
                        }
                    }
                }
                self.playback.stop();
                events.push(Event::PathChanged);
            }
            FirstNode | LastNode | PreviousNode | NextNode | DeleteNode => {
                let Some(path) = self.active_path_mut() else {
                    return Ok(());
                };
                let basis = path.basis(player).context("Player unavailable")?;
                let changed = match action {
                    FirstNode => path.first(),
                    LastNode => path.last(),
                    PreviousNode => path.previous_node(),
                    NextNode => path.next_node(),
                    _ => path.delete().is_some(),
                };
                if !changed {
                    return Ok(());
                }
                let frame = path.active().map(|i| path.nodes()[i].frame);
                self.playback.stop();
                if let Some(frame) = frame {
                    self.controller.set_pose(basis.apply(frame.pose));
                    if let Some(hours) = frame.time_of_day {
                        b.set_time_of_day(hours)?;
                    }
                    if let Some(speed) = frame.game_speed {
                        b.set_speed(speed)?;
                    }
                }
                events.push(Event::PathChanged);
            }
            _ => {}
        }
        Ok(())
    }
}
