//! `veyveytool agent camera er …`: drive the camera tool from the command
//! line and report what the game shows.
use super::*;
use anyhow::bail;
use serde_json::{Value, json};

fn game(v: Vec3) -> [f32; 3] {
    [v.x, v.y, -v.z]
}

fn number(word: Option<&str>, what: &str) -> Result<f32> {
    let value: f32 = word
        .with_context(|| format!("needs {what}"))?
        .parse()
        .with_context(|| format!("{what} must be a number"))?;
    ensure!(value.is_finite(), "{what} must be finite");
    Ok(value)
}

fn channel(word: Option<&str>) -> Result<Channel> {
    Ok(match word {
        Some("motion") => Channel::Motion,
        Some("fov") => Channel::Fov,
        Some("time") => Channel::TimeOfDay,
        Some("speed") => Channel::GameSpeed,
        _ => bail!("channel motion|fov|time|speed"),
    })
}

fn node_index(word: Option<&str>) -> Result<usize> {
    let n: usize = word.context("needs a keyframe number")?.parse()?;
    ensure!(n >= 1, "Keyframes count from 1");
    Ok(n - 1)
}

fn pose_json(pose: Pose) -> Value {
    json!({
        "position": game(pose.position),
        "forward": game(pose.orientation * Vec3::NEG_Z),
        "fov": pose.fov.to_degrees(),
    })
}

impl Session {
    fn state_json(&mut self) -> Value {
        let view = self.snapshot();
        let live = self.backend.pose().ok().map(pose_json);
        let player = self.backend.player().ok().flatten().map(|t| {
            json!({
                "position": game(t.position),
                "forward": game(t.orientation * Vec3::NEG_Z),
            })
        });
        let c = view.controls;
        let caps = view.capabilities;
        json!({
            "game": crate::route::game_id(view.game),
            "capabilities": {
                "hud": caps.hud, "pause": caps.pause, "speed": caps.speed,
                "time_of_day": caps.time_of_day, "simulated_lighting": caps.simulated_lighting,
                "stealth": caps.stealth,
                "move_player": caps.move_player,
                "noclip": caps.noclip,
                "hide_model": caps.hide_model,
            },
            "enabled": view.enabled,
            "pose": pose_json(view.pose),
            "game_camera": live,
            "player": player,
            "controls": {
                "paused": c.paused, "hud": c.hud, "stealth": c.stealth, "model_hidden": c.model_hidden, "player_moved": c.player_moved, "noclip": c.noclip,
                "speed": c.speed_enabled.then_some(c.speed), "sun": c.sun, "clock": c.clock,
            },
            "spots": view.spots,
            "paths": view.paths,
            "path": view.path.as_ref().map(|p| json!({
                "name": p.name,
                "nodes": p.nodes().len(),
                "active": p.active(),
                "duration": p.duration(),
                "mode": format!("{:?}", p.mode()),
                "looping": p.looping,
                "constant_speed": p.constant_speed,
                "keys": p.nodes().iter().map(|n| json!({
                    "time": n.time,
                    "fov": n.frame.pose.fov.to_degrees(),
                    "time_of_day": n.frame.time_of_day,
                    "game_speed": n.frame.game_speed,
                    "curves": Channel::ALL.iter().map(|&c| {
                        let curve = n.curves.get(c);
                        json!([format!("{c:?}"), format!("{:?}", curve.interpolation)])
                    }).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })),
            "playback": {
                "state": format!("{:?}", view.playback.state),
                "time": view.playback.time(),
            },
            "markers": view.markers.len(),
            "overlay": self.backend.overlay_status(),
            "error": self.error.clone(),
        })
    }

    fn nudge(&mut self, change: impl FnOnce(&mut Pose)) -> Result<()> {
        ensure!(self.tool.enabled(), "Enable the camera first");
        self.tool.playback.stop();
        let mut pose = self.tool.controller.pose();
        change(&mut pose);
        self.tool.controller.set_pose(pose);
        Ok(())
    }

    /// One agent step; always answers with the state afterwards.
    pub(crate) fn agent(&mut self, args: &str) -> Result<Value> {
        use Command::*;
        let words: Vec<&str> = args.split_whitespace().collect();
        let arg = |i: usize| words.get(i).copied();
        let rest = args
            .trim()
            .split_once(char::is_whitespace)
            .map(|(_, tail)| tail.trim())
            .filter(|tail| !tail.is_empty());
        let action = arg(0).unwrap_or("state");
        match action {
            "state" => {}
            "on" | "off" => self.apply(Enable(action == "on"))?,
            "pause" => self.apply(Pause)?,
            "step" => self.apply(Advance)?,
            "hud" => self.apply(Hud)?,
            "stealth" => self.apply(Stealth)?,
            "invisible" | "hide-model" => self.apply(HideModel)?,
            "player-here" | "player-to-camera" => self.apply(PlayerToCamera)?,
            "player-back" => self.apply(PlayerBack)?,
            "noclip" => {
                let wanted = match arg(1) {
                    Some("on") => true,
                    Some("off") => false,
                    _ => !self.backend.controls.noclip,
                };
                if wanted != self.backend.controls.noclip {
                    self.apply(NoClip)?;
                }
            }
            "speed" if arg(1) == Some("off") => {
                if self.backend.controls.speed_enabled {
                    self.apply(ToggleSpeed)?;
                }
            }
            "speed" => self.apply(Speed(number(arg(1), "a speed")?))?,
            "sun" if arg(1) == Some("off") => {
                if self.backend.controls.sun.is_some() {
                    self.apply(ToggleSun)?;
                }
            }
            "sun" => self.apply(Sun(number(arg(1), "an hour")?))?,
            "time" if arg(1) == Some("off") => self.apply(TimeOfDay(None))?,
            "time" => self.apply(TimeOfDay(Some(number(arg(1), "an hour")?)))?,
            "retime-node" => {
                self.apply(RetimeNode(node_index(arg(1))?, number(arg(2), "seconds")?))?
            }
            "value" => {
                let channel = channel(arg(2))?;
                let value = match arg(3) {
                    Some("none") => None,
                    word => {
                        let v = number(word, "a value")?;
                        Some(if channel == Channel::Fov {
                            v.to_radians()
                        } else {
                            v
                        })
                    }
                };
                self.apply(NodeValue(node_index(arg(1))?, channel, value))?;
            }
            "curve" => {
                let preset = match arg(3) {
                    Some("auto") => CurvePreset::Auto,
                    Some("linear") => CurvePreset::Linear,
                    Some("smooth") => CurvePreset::Smooth,
                    Some("ease-in") => CurvePreset::EaseIn,
                    Some("ease-out") => CurvePreset::EaseOut,
                    Some("hold") => CurvePreset::Hold,
                    _ => bail!("curve N CHANNEL auto|linear|smooth|ease-in|ease-out|hold"),
                };
                self.apply(NodePreset(node_index(arg(1))?, channel(arg(2))?, preset))?;
            }
            "clock" => {
                let (h, m) = arg(1)
                    .and_then(|t| t.split_once(':'))
                    .context("clock HH:MM")?;
                self.apply(Clock(h.parse()?, m.parse()?))?;
            }
            "fov" => self.apply(Fov(number(arg(1), "degrees")?))?,
            "move" => {
                let local = Vec3::new(
                    number(arg(1), "right")?,
                    number(arg(2), "up")?,
                    -number(arg(3), "forward")?,
                );
                self.nudge(|p| p.position += p.orientation * local)?;
            }
            "turn" => {
                let yaw = number(arg(1), "yaw degrees")?.to_radians();
                let pitch = number(arg(2).or(Some("0")), "pitch degrees")?.to_radians();
                self.nudge(|p| {
                    p.orientation = veyveytool_camera::look(p.orientation, -yaw, pitch);
                })?;
            }
            "new-path" => self.apply(Edit(Action::AddPath))?,
            "delete-path" => self.apply(Edit(Action::DeletePath))?,
            "select-path" => self.apply(SelectPath(words[1..].join(" ")))?,
            "node" => self.apply(Edit(Action::AddNode))?,
            "replace-node" => self.apply(Edit(Action::ReplaceNode))?,
            "delete-node" => self.apply(Edit(Action::DeleteNode))?,
            "select-node" => {
                let n: usize = arg(1).context("select-node N")?.parse()?;
                ensure!(n >= 1, "Nodes count from 1");
                self.apply(SelectNode(n - 1))?;
            }
            "play" => {
                if self.tool.playback.state != State::Playing {
                    self.apply(Edit(Action::PlayPause))?;
                }
            }
            "pause-path" => {
                if self.tool.playback.state == State::Playing {
                    self.apply(Edit(Action::PlayPause))?;
                }
            }
            "stop" => self.apply(Edit(Action::Stop))?,
            "seek" => self.apply(Seek(number(arg(1), "seconds")?))?,
            "duration" => self.apply(Duration(number(arg(1), "seconds")?))?,
            "loop" => self.apply(Loop)?,
            "mode" => self.apply(Mode(match arg(1) {
                Some("world") => veyveytool_camera::Mode::World,
                Some("player") => veyveytool_camera::Mode::PlayerRelative,
                _ => bail!("mode world|player"),
            }))?,
            "save" => self.apply(Save(words[1..].join(" ")))?,
            "recall" => self.apply(Recall(words[1..].join(" ")))?,
            "delete-spot" => self.apply(DeleteSpot(words[1..].join(" ")))?,
            "export" => {
                let file = rest.context("export PATH_FILE")?;
                let path = self.tool.active_path().context("Select a path")?.clone();
                let json = SharedPath::new(key(self.backend.game), path, None).to_json()?;
                if let Some(parent) = std::path::Path::new(file).parent()
                    && !parent.as_os_str().is_empty()
                {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(file, json)
                    .with_context(|| format!("Write camera path {file:?}"))?;
            }
            "import" => {
                let file = rest.context("import PATH_FILE")?;
                let contents = std::fs::read_to_string(file)
                    .with_context(|| format!("Read camera path {file:?}"))?;
                let shared = SharedPath::from_text(&contents, key(self.backend.game))?;
                self.apply(ImportPath(shared.path))?;
            }
            other => bail!(
                "camera {other}: use state, on, off, pause, step, hud, stealth, hide-model, speed, sun, \
                 time, clock, fov, retime-node, value, curve, move, turn, new-path, \
                 delete-path, select-path, node, replace-node, delete-node, select-node, play, pause-path, stop, seek, duration, loop, mode, \
                 save, recall, delete-spot, export or import"
            ),
        }
        Ok(self.state_json())
    }
}
