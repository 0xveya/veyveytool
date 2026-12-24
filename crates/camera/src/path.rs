//! Timeline editing, spline sampling and playback. All times are in seconds.
use super::*;
use anyhow::{Context, Result, ensure};
use std::sync::OnceLock;

/// The slowest and fastest a game runs for a shot.
pub const GAME_SPEED: [f32; 2] = [0.01, 5.];

/// The last moment a keyframe can be at: a day. Far beyond it, a float can't
/// tell one moment from the next.
pub const MAX_TIME: f32 = 24. * 60. * 60.;
const MAX_NODES: usize = 10_000;

pub fn clamp_game_speed(speed: f32) -> f32 {
    speed.clamp(GAME_SPEED[0], GAME_SPEED[1])
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    World,
    PlayerRelative,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub pose: Pose,
    #[serde(default)]
    pub time_of_day: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_speed: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub time: f32,
    pub frame: Frame,
    /// 0 for full Catmull-Rom tangents, 1 for stationary tangents.
    #[serde(default)]
    pub tension: f32,
    /// Blend linear time towards a smooth stop on both sides of this node.
    #[serde(default)]
    pub ease: f32,
    /// Per-value interpolation and handles; Auto keeps `ease` and smoothstep.
    #[serde(default, skip_serializing_if = "Curves::is_default")]
    pub curves: Curves,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CameraPath {
    pub name: String,
    #[serde(default)]
    mode: Mode,
    #[serde(default)]
    pub looping: bool,
    #[serde(default)]
    pub constant_speed: bool,
    #[serde(default)]
    nodes: Vec<Node>,
    #[serde(default)]
    active: Option<usize>,
    #[serde(skip)]
    arc_times: OnceLock<Vec<f32>>,
}

impl PartialEq for CameraPath {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.mode == other.mode
            && self.looping == other.looping
            && self.constant_speed == other.constant_speed
            && self.nodes == other.nodes
            && self.active == other.active
    }
}

/// Number of chords per segment in the cached distance lookup.
const STEPS: usize = 64;

/// Keyframe times moved together can round onto the same moment.
fn keep_apart(times: &mut [f32]) {
    for at in 1..times.len() {
        times[at] = times[at].max(times[at - 1].next_up());
    }
}

impl CameraPath {
    pub fn new(name: impl Into<String>, mode: Mode) -> Self {
        Self {
            name: name.into(),
            mode,
            ..Self::default()
        }
    }
    pub fn mode(&self) -> Mode {
        self.mode
    }
    /// Change the reference frame without moving any shot in the world.
    pub fn set_mode(&mut self, mode: Mode, player: Option<Transform>) -> Result<()> {
        if self.mode == mode {
            return Ok(());
        }
        if !self.nodes.is_empty() {
            let player = player.context("Player unavailable")?;
            for node in &mut self.nodes {
                let pose = node.frame.pose;
                node.frame.pose = match mode {
                    Mode::World => player.apply(pose),
                    Mode::PlayerRelative => player.relative(pose),
                };
            }
        }
        self.mode = mode;
        self.arc_times.take();
        Ok(())
    }

    pub fn set_duration(&mut self, seconds: f32) -> Result<()> {
        let duration = self.duration();
        ensure!(
            duration > 0. && seconds > 0. && seconds <= MAX_TIME,
            "Invalid duration"
        );
        let mut previous = 0.;
        let times = self
            .nodes
            .iter()
            .skip(1)
            .map(|n| n.time / duration * seconds)
            .collect::<Vec<_>>();
        for &t in &times {
            ensure!(t > previous, "Keyframe times must increase");
            previous = t;
        }
        for (node, t) in self.nodes.iter_mut().skip(1).zip(times) {
            node.time = t;
        }
        self.arc_times.take();
        Ok(())
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }
    pub fn active(&self) -> Option<usize> {
        self.active
    }
    pub fn duration(&self) -> f32 {
        self.nodes.last().map_or(0., |n| n.time)
    }

    /// Validate imported keyframe data and normalize orientations/selection.
    pub(crate) fn validate_and_normalize(&mut self) -> Result<()> {
        ensure!(
            self.nodes.len() <= MAX_NODES,
            "Camera path has too many keyframes (limit {MAX_NODES})"
        );
        let mut previous_time = 0.0_f32;
        for (i, node) in self.nodes.iter_mut().enumerate() {
            ensure!(
                (0.0..=MAX_TIME).contains(&node.time),
                "Keyframe {} has an invalid time",
                i + 1
            );
            if i == 0 {
                ensure!(node.time == 0.0, "First keyframe must start at 0 s");
            } else {
                ensure!(
                    node.time > previous_time,
                    "Keyframe {} time must be greater than the previous keyframe",
                    i + 1
                );
            }
            previous_time = node.time;

            let pose = &mut node.frame.pose;
            ensure!(
                pose.position.is_finite(),
                "Keyframe {} has a non-finite position",
                i + 1
            );
            ensure!(
                pose.orientation.is_finite() && pose.orientation.length_squared() > 1e-6,
                "Keyframe {} has an invalid orientation",
                i + 1
            );
            pose.orientation = pose.orientation.normalize();
            ensure!(
                pose.fov.is_finite() && pose.fov > 0.0 && pose.fov < std::f32::consts::PI,
                "Keyframe {} has an invalid field of view",
                i + 1
            );
            ensure!(
                (0.0..=1.0).contains(&node.tension) && (0.0..=1.0).contains(&node.ease),
                "Keyframe {} tension and easing must be in [0, 1]",
                i + 1
            );
            ensure!(
                node.curves.valid(),
                "Keyframe {} has invalid curve handles",
                i + 1
            );
            if let Some(hours) = node.frame.time_of_day {
                ensure!(
                    hours.is_finite() && (0.0..=24.0).contains(&hours),
                    "Keyframe {} has an invalid time of day",
                    i + 1
                );
            }
            if let Some(speed) = &mut node.frame.game_speed {
                ensure!(
                    speed.is_finite() && *speed > 0.0,
                    "Keyframe {} has an invalid game speed",
                    i + 1
                );
                *speed = clamp_game_speed(*speed);
            }
        }
        self.active = match self.active {
            Some(i) if i < self.nodes.len() => Some(i),
            _ => (!self.nodes.is_empty()).then_some(0),
        };
        self.arc_times.take();
        Ok(())
    }

    /// Convert a world-space frame at capture time. Never assume a missing player is at the origin.
    pub fn record(&self, mut frame: Frame, player: Option<Transform>) -> Result<Frame> {
        if self.mode == Mode::PlayerRelative {
            frame.pose = player.context("Player unavailable")?.relative(frame.pose);
        }
        Ok(frame)
    }
    pub fn basis(&self, player: Option<Transform>) -> Option<Transform> {
        match self.mode {
            Mode::World => Some(Transform::default()),
            Mode::PlayerRelative => player,
        }
    }

    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.nodes.len() {
            return false;
        }
        self.active = Some(index);
        true
    }
    pub fn first(&mut self) -> bool {
        self.select(0)
    }
    pub fn last(&mut self) -> bool {
        self.select(self.nodes.len().saturating_sub(1))
    }
    pub fn next_node(&mut self) -> bool {
        self.select(self.active.unwrap_or_default() + 1)
    }
    pub fn previous_node(&mut self) -> bool {
        self.active
            .and_then(|i| i.checked_sub(1))
            .is_some_and(|i| self.select(i))
    }

    /// Append in path space, one second after the last node.
    pub fn add(&mut self, frame: Frame) -> Result<()> {
        self.insert(self.nodes.len(), frame)
    }
    pub fn insert_before(&mut self, frame: Frame) -> Result<()> {
        self.insert(self.active.unwrap_or(0), frame)
    }
    pub fn insert_after(&mut self, frame: Frame) -> Result<()> {
        self.insert(self.active.map_or(0, |i| i + 1), frame)
    }
    fn insert(&mut self, i: usize, frame: Frame) -> Result<()> {
        // What the path would refuse to load again.
        ensure!(
            self.nodes.len() < MAX_NODES,
            "A path can't have more than {MAX_NODES} keyframes"
        );
        let previous = i.checked_sub(1).map(|i| self.nodes[i].time);
        let between = previous
            .zip(self.nodes.get(i))
            .map(|(previous, next)| [previous, previous.midpoint(next.time), next.time])
            .filter(|times| times.is_sorted_by(|a, b| a < b));
        let time = if let Some([_, middle, _]) = between {
            middle
        } else {
            // No room: what comes after makes a second of it.
            let mut later: Vec<f32> = self.nodes[i..].iter().map(|n| n.time + 1.).collect();
            keep_apart(&mut later);
            let time = match self.nodes.get(i) {
                _ if i == 0 => 0.,
                Some(next) => next.time,
                None => self.duration() + 1.,
            };
            ensure!(
                later.last().copied().unwrap_or(time) <= MAX_TIME,
                "A path can't be longer than a day"
            );
            for (node, time) in self.nodes[i..].iter_mut().zip(later) {
                node.time = time;
            }
            time
        };
        self.nodes.insert(
            i,
            Node {
                frame,
                time,
                ..Node::default()
            },
        );
        self.active = Some(i);
        self.arc_times.take();
        Ok(())
    }
    pub fn replace(&mut self, frame: Frame) -> Option<Frame> {
        self.arc_times.take();
        Some(std::mem::replace(
            &mut self.nodes[self.active?].frame,
            frame,
        ))
    }
    pub fn delete(&mut self) -> Option<Node> {
        let i = self.active?;
        let old = self.nodes.remove(i);
        if i == 0
            && let Some(first) = self.nodes.first()
        {
            let start = first.time;
            let mut times: Vec<f32> = self.nodes.iter().map(|n| n.time - start).collect();
            keep_apart(&mut times);
            for (node, time) in self.nodes.iter_mut().zip(times) {
                node.time = time;
            }
        }
        self.active = self.nodes.len().checked_sub(1).map(|last| last.min(i));
        self.arc_times.take();
        Some(old)
    }
    /// Make the active keyframe be reached at `time`.
    pub fn retime(&mut self, time: f32) -> Result<()> {
        let i = self.active.context("No active node")?;
        let (after, before) = self.time_range(i).context(
            "The first key stays at zero, and at constant speed the distance decides about this one",
        )?;
        ensure!(
            time > after && time < before,
            "Keyframe times must increase"
        );
        let times = self.retimed(i, time);
        ensure!(
            times.last().is_some_and(|&end| end <= MAX_TIME),
            "A path can't be longer than a day"
        );
        // A small step can get lost between two long times.
        ensure!(
            times.is_sorted_by(|a, b| a < b),
            "Keyframe times must increase"
        );
        for (node, time) in self.nodes.iter_mut().zip(times) {
            node.time = time;
        }
        self.arc_times.take();
        Ok(())
    }
    pub fn shape(&mut self, tension: f32, ease: f32) -> Result<()> {
        ensure!(
            (0.0..=1.).contains(&tension) && (0.0..=1.).contains(&ease),
            "Tension and easing must be in [0,1]"
        );
        let node = &mut self.nodes[self.active.context("No active node")?];
        node.tension = tension;
        node.ease = ease;
        self.arc_times.take();
        Ok(())
    }

    /// Every keyframe's own time once keyframe `i` is reached at `time`.
    fn retimed(&self, i: usize, time: f32) -> Vec<f32> {
        let mut times: Vec<f32> = self.nodes.iter().map(|node| node.time).collect();
        if !self.by_distance() {
            times[i] = time;
        } else if self.holds(i) {
            // The end of a hold takes what comes after it along, so only the
            // hold gets longer or shorter.
            let shift = time - self.arc_times()[i * STEPS];
            for later in &mut times[i..] {
                *later += shift;
            }
        } else {
            // The end of the last move: the moves share the new time, the
            // holds between them stay as they are.
            let held = self.held();
            let scale = (time - held) / (self.duration() - held);
            for j in 1..times.len() {
                let length = self.nodes[j].time - self.nodes[j - 1].time;
                times[j] = times[j - 1]
                    + if self.holds(j) {
                        length
                    } else {
                        length * scale
                    };
            }
            times[i] = time;
        }
        times
    }

    /// Retime keyframe `i` without changing the selection.
    pub fn retime_at(&mut self, i: usize, time: f32) -> Result<()> {
        ensure!(i < self.nodes.len(), "No such keyframe");
        let active = self.active;
        self.active = Some(i);
        let result = self.retime(time);
        self.active = active;
        result
    }

    /// Move keyframe `i` to a new path-space pose (e.g. dragged on a map).
    pub fn set_pose(&mut self, i: usize, pose: Pose) -> Result<()> {
        ensure!(
            pose.position.is_finite()
                && pose.orientation.is_finite()
                && pose.orientation.length_squared() > 1e-6
                && pose.fov.is_finite()
                && pose.fov > 0.
                && pose.fov < std::f32::consts::PI,
            "Invalid camera pose"
        );
        let node = self.nodes.get_mut(i).context("No such keyframe")?;
        node.frame.pose = Pose {
            orientation: pose.orientation.normalize(),
            ..pose
        };
        self.arc_times.take();
        Ok(())
    }

    /// A keyframe's value for a channel: radians for FoV, hours, a speed
    /// multiplier, or the key's index for motion.
    pub fn key_value(&self, i: usize, channel: Channel) -> Option<f32> {
        let frame = self.nodes.get(i)?.frame;
        match channel {
            Channel::Motion => Some(i as f32),
            Channel::Fov => Some(frame.pose.fov),
            Channel::TimeOfDay => frame.time_of_day,
            Channel::GameSpeed => frame.game_speed,
        }
    }

    /// Set (or with `None`, clear) a keyframe's value. Motion and FoV
    /// always have a value.
    pub fn set_value(&mut self, i: usize, channel: Channel, value: Option<f32>) -> Result<()> {
        let node = self.nodes.get_mut(i).context("No such keyframe")?;
        match (channel, value) {
            (Channel::Motion, _) => anyhow::bail!("Move the keyframe to change its motion"),
            (Channel::Fov, Some(v)) => {
                ensure!(
                    v.is_finite() && v > 0. && v < std::f32::consts::PI,
                    "Invalid field of view"
                );
                node.frame.pose.fov = v;
            }
            (Channel::Fov, None) => anyhow::bail!("Field of view is always keyed"),
            (Channel::TimeOfDay, v) => {
                if let Some(v) = v {
                    ensure!(v.is_finite(), "Invalid time of day");
                }
                node.frame.time_of_day = v.map(|h| h.rem_euclid(24.));
            }
            (Channel::GameSpeed, v) => {
                if let Some(v) = v {
                    ensure!(v.is_finite() && v > 0., "Invalid game speed");
                }
                node.frame.game_speed = v.map(clamp_game_speed);
            }
        }
        Ok(())
    }

    /// The animated value at a time, in the units of [`Self::key_value`].
    /// Motion is the fractional keyframe index the camera has reached.
    pub fn value_at(&self, time: f32, channel: Channel) -> Option<f32> {
        if channel != Channel::Motion {
            let frame = self.frame(time)?;
            return match channel {
                Channel::Fov => Some(frame.pose.fov),
                Channel::TimeOfDay => frame.time_of_day,
                Channel::GameSpeed => frame.game_speed,
                Channel::Motion => unreachable!(),
            };
        }
        if self.nodes.len() < 2 {
            return (!self.nodes.is_empty()).then_some(0.);
        }
        if !time.is_finite() {
            return None;
        }
        let (i, u, arc) = self.segment(time);
        let (a, b) = (self.nodes[i], self.nodes[i + 1]);
        let t = if arc || u <= 0. || u >= 1. {
            u
        } else {
            curve::shape(&a, &b, Channel::Motion, u, curve::ease(&a, &b, u))
        };
        Some(i as f32 + t)
    }

    pub fn curve(&self, i: usize, channel: Channel) -> Option<Curve> {
        Some(self.nodes.get(i)?.curves.get(channel))
    }

    pub fn set_curve(&mut self, i: usize, channel: Channel, curve: Curve) -> Result<()> {
        ensure!(curve.valid(), "Handles must stay inside their segment");
        *self
            .nodes
            .get_mut(i)
            .context("No such keyframe")?
            .curves
            .get_mut(channel) = curve;
        self.arc_times.take();
        Ok(())
    }

    /// The outgoing handle that reproduces a key's current shape when its
    /// segment is switched to Bézier.
    fn bezier_out(&self, i: usize, channel: Channel) -> Handle {
        let node = self.nodes[i];
        let curve = node.curves.get(channel);
        match curve.interpolation {
            Interpolation::Bezier => curve.outgoing,
            Interpolation::Linear | Interpolation::Hold => Handle::LINEAR,
            Interpolation::Auto if channel == Channel::Motion && node.ease == 0. => Handle::LINEAR,
            Interpolation::Auto => Handle::EASE,
        }
    }

    /// Make the segment ending at key `i` honour key `i`'s incoming handle.
    fn bezier_into(&mut self, i: usize, channel: Channel) {
        let Some(prev) = i.checked_sub(1) else {
            return;
        };
        let interpolation = self.nodes[prev].curves.get(channel).interpolation;
        if matches!(interpolation, Interpolation::Auto | Interpolation::Linear) {
            let outgoing = self.bezier_out(prev, channel);
            let curve = self.nodes[prev].curves.get_mut(channel);
            curve.interpolation = Interpolation::Bezier;
            curve.outgoing = outgoing;
        }
    }

    pub fn apply_preset(&mut self, i: usize, channel: Channel, preset: CurvePreset) -> Result<()> {
        ensure!(i < self.nodes.len(), "No such keyframe");
        match preset {
            CurvePreset::Auto => *self.nodes[i].curves.get_mut(channel) = Curve::default(),
            CurvePreset::Linear => {
                *self.nodes[i].curves.get_mut(channel) = Curve {
                    interpolation: Interpolation::Linear,
                    ..Curve::default()
                };
            }
            CurvePreset::Hold => {
                self.nodes[i].curves.get_mut(channel).interpolation = Interpolation::Hold;
            }
            CurvePreset::Smooth | CurvePreset::EaseIn | CurvePreset::EaseOut => {
                let ease_in = preset != CurvePreset::EaseOut;
                let ease_out = preset != CurvePreset::EaseIn;
                if ease_in {
                    self.bezier_into(i, channel);
                }
                let curve = self.nodes[i].curves.get_mut(channel);
                if ease_in {
                    curve.incoming = Handle::EASE;
                }
                if ease_out {
                    curve.interpolation = Interpolation::Bezier;
                    curve.outgoing = Handle::EASE;
                }
            }
        }
        self.arc_times.take();
        Ok(())
    }

    fn neighbors(&self, i: usize) -> [Node; 4] {
        let last = self.nodes.len() - 1;
        [
            self.nodes[i.saturating_sub(1)],
            self.nodes[i],
            self.nodes[i + 1],
            self.nodes[(i + 2).min(last)],
        ]
    }

    // Allocate moving time by arc length. A stationary shot (e.g. a pan or
    // zoom) keeps its authored duration even when surrounded by moving shots.
    fn arc_times(&self) -> &[f32] {
        self.arc_times.get_or_init(|| {
            let mut times = vec![0.];
            let mut distance = 0.;
            let mut moving = 0.;
            for (i, pair) in self.nodes.windows(2).enumerate() {
                let segment = self.neighbors(i);
                let mut prev = pair[0].frame.pose.position;
                if prev != pair[1].frame.pose.position {
                    moving += pair[1].time - pair[0].time;
                }
                for j in 1..=STEPS {
                    let p = position(segment, j as f32 / STEPS as f32);
                    distance += p.distance(prev);
                    times.push(distance);
                    prev = p;
                }
            }
            if distance == 0. {
                return Vec::new();
            }
            let mut stationary = 0.;
            for (i, pair) in self.nodes.windows(2).enumerate() {
                let hold = if pair[0].frame.pose.position == pair[1].frame.pose.position {
                    pair[1].time - pair[0].time
                } else {
                    0.
                };
                for j in 1..=STEPS {
                    let t = &mut times[i * STEPS + j];
                    *t = stationary + moving * (*t / distance) + hold * (j as f32 / STEPS as f32);
                }
                stationary += hold;
            }
            times
        })
    }

    /// Effective time for a node, accounting for distance-based playback.
    pub fn node_time(&self, i: usize) -> Option<f32> {
        let node = self.nodes.get(i)?;
        if self.by_distance() {
            return Some(self.arc_times()[i * STEPS]);
        }
        Some(node.time)
    }

    /// Whether the distance decides when a keyframe is reached.
    fn by_distance(&self) -> bool {
        self.constant_speed && !self.arc_times().is_empty()
    }

    /// Whether the camera stays in one place on its way to keyframe `i`.
    fn holds(&self, i: usize) -> bool {
        self.nodes[i - 1].frame.pose.position == self.nodes[i].frame.pose.position
    }

    /// How long the camera stays in one place in all.
    fn held(&self) -> f32 {
        (1..self.nodes.len())
            .filter(|&i| self.holds(i))
            .map(|i| self.nodes[i].time - self.nodes[i - 1].time)
            .sum()
    }

    /// The times keyframe `i` can be moved between; `None` if it has none of
    /// its own. At constant speed only the last one does, and the end of a
    /// hold, where the camera stays in one place.
    pub fn time_range(&self, i: usize) -> Option<(f32, f32)> {
        if i == 0 || i >= self.nodes.len() {
            return None;
        }
        let next = self.nodes.get(i + 1);
        if !self.by_distance() {
            let before = next.map_or(f32::INFINITY, |next| next.time);
            return Some((self.nodes[i - 1].time, before));
        }
        let after = if self.holds(i) {
            self.arc_times()[(i - 1) * STEPS]
        } else if next.is_none() {
            self.held()
        } else {
            return None;
        };
        Some((after, f32::INFINITY))
    }

    /// Segment index, raw fraction within it, and whether distance-based
    /// timing produced it (curves then don't reshape motion).
    fn segment(&self, time: f32) -> (usize, f32, bool) {
        let last = self.nodes.len() - 1;
        if time <= 0. {
            return (0, 0., false);
        }
        if time >= self.duration() {
            return (last - 1, 1., false);
        }
        if self.constant_speed && !self.arc_times().is_empty() {
            let times = self.arc_times();
            let j = times
                .partition_point(|&v| v < time)
                .clamp(1, times.len() - 1);
            let fraction = (time - times[j - 1]) / (times[j] - times[j - 1]).max(f32::MIN_POSITIVE);
            let step = j - 1;
            return (
                step / STEPS,
                ((step % STEPS) as f32 + fraction.clamp(0., 1.)) / STEPS as f32,
                true,
            );
        }
        let i = self
            .nodes
            .partition_point(|n| n.time <= time)
            .clamp(1, last)
            - 1;
        let (a, b) = (self.nodes[i], self.nodes[i + 1]);
        (i, (time - a.time) / (b.time - a.time), false)
    }

    /// Sample in path space. Use sample_world for a live player-relative path.
    pub fn sample(&self, time: f32) -> Option<Pose> {
        Some(self.frame(time)?.pose)
    }
    pub fn frame(&self, time: f32) -> Option<Frame> {
        if !time.is_finite() {
            return None;
        }
        if self.nodes.len() < 2 {
            return self.nodes.first().map(|n| n.frame);
        }
        let (i, u, arc) = self.segment(time);
        let segment = self.neighbors(i);
        let [_, a, b, _] = segment;
        if u == 0. {
            return Some(a.frame);
        }
        if u == 1. {
            return Some(b.frame);
        }
        let t = if arc {
            u
        } else {
            curve::shape(&a, &b, Channel::Motion, u, curve::ease(&a, &b, u))
        };
        let legacy = curve::legacy_scalar(t);
        let s = |channel| curve::shape(&a, &b, channel, u, legacy);
        let pose = Pose {
            position: position(segment, t),
            orientation: rotation(segment, t),
            fov: (a.frame.pose.fov + (b.frame.pose.fov - a.frame.pose.fov) * s(Channel::Fov))
                .clamp(0.001, std::f32::consts::PI - 0.001),
        };
        let time_of_day = match (a.frame.time_of_day, b.frame.time_of_day) {
            (Some(x), Some(y)) => Some(
                (x + ((y - x + 12.).rem_euclid(24.) - 12.) * s(Channel::TimeOfDay)).rem_euclid(24.),
            ),
            _ => None,
        };
        let game_speed = match (a.frame.game_speed, b.frame.game_speed) {
            (Some(x), Some(y)) => Some((x + (y - x) * s(Channel::GameSpeed)).max(0.01)),
            _ => None,
        };
        Some(Frame {
            pose,
            time_of_day,
            game_speed,
        })
    }
    pub fn sample_world(&self, time: f32, player: Option<Transform>) -> Option<Frame> {
        let mut frame = self.frame(time)?;
        frame.pose = self.basis(player)?.apply(frame.pose);
        Some(frame)
    }
    /// Uniform subdivisions of each geometric segment, including every knot exactly.
    pub fn polyline(&self, samples: usize) -> Vec<Vec3> {
        let mut points = Vec::new();
        let count = samples.max(1);
        for i in 0..self.nodes.len().saturating_sub(1) {
            let segment = self.neighbors(i);
            points.extend((0..count).map(|j| position(segment, j as f32 / count as f32)));
        }
        if let Some(last) = self.nodes.last() {
            points.push(last.frame.pose.position);
        }
        points
    }
}

// Centripetal Catmull-Rom in Hermite form. Coincident knots have zero tangent.
fn position(nodes: [Node; 4], t: f32) -> Vec3 {
    let [a, b, c, d] = nodes.map(|n| n.frame.pose.position);
    if b == c {
        return b;
    }
    let tangent = |a: Vec3, b: Vec3, c: Vec3| {
        let l = a.distance(b).sqrt();
        let r = b.distance(c).sqrt();
        if l == 0. || r == 0. {
            return Vec3::ZERO;
        }
        ((b - a) * (r / l) + (c - b) * (l / r)) / (l + r)
    };
    let span = b.distance(c).sqrt();
    let m = tangent(a, b, c) * span * (1. - nodes[1].tension);
    let n = tangent(b, c, d) * span * (1. - nodes[2].tension);
    b.lerp(c, t * t * (3. - 2. * t)) + t * (1. - t) * ((1. - t) * m - t * n)
}

// Normalized quaternion Hermite spline. Project tangents onto the unit sphere
// and align adjacent signs before differencing, including across +/-180 degrees.
fn rotation(nodes: [Node; 4], t: f32) -> Quat {
    let [a, b, c, d] = nodes.map(|n| n.frame.pose.orientation);
    let align = |q: Quat, r: Quat| if q.dot(r) < 0. { -r } else { r };
    let c = align(b, c);
    let tangent = |q: Quat, v: Quat| (v - q * q.dot(v)) * 0.5;
    let m = tangent(b, c - align(b, a)) * (1. - nodes[1].tension);
    let n = tangent(c, align(c, d) - b) * (1. - nodes[2].tension);
    let s = t * t * (3. - 2. * t);
    (b * (1. - s) + c * s + (m * (1. - t) - n * t) * (t * (1. - t))).normalize()
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum State {
    #[default]
    Stopped,
    Playing,
    Paused,
}

#[derive(Clone, Debug)]
pub struct Playback {
    pub state: State,
    pub speed: f32,
    time: f32,
}
impl Default for Playback {
    fn default() -> Self {
        Self {
            state: State::Stopped,
            speed: 1.,
            time: 0.,
        }
    }
}
impl Playback {
    pub fn time(&self) -> f32 {
        self.time
    }
    pub fn play(&mut self, path: &CameraPath) {
        if path.duration() <= 0. {
            return;
        }
        if self.time >= path.duration() {
            self.time = 0.;
        }
        self.state = State::Playing;
    }
    pub fn pause(&mut self) {
        if self.state == State::Playing {
            self.state = State::Paused;
        }
    }
    pub fn stop(&mut self) {
        self.state = State::Stopped;
        self.time = 0.;
    }
    pub fn seek(&mut self, path: &CameraPath, time: f32) {
        if !time.is_finite() || path.nodes.is_empty() {
            return;
        }
        self.time = time.clamp(0., path.duration());
        if self.state == State::Stopped {
            self.state = State::Paused;
        }
    }
    pub fn advance(&mut self, path: &CameraPath, dt: f32) {
        if self.state != State::Playing {
            return;
        }
        let end = path.duration();
        self.time += dt.max(0.) * self.speed.max(0.);
        if self.time >= end {
            if path.looping && end > 0. {
                self.time = self.time.rem_euclid(end);
            } else {
                self.state = State::Paused;
                self.time = end;
            }
        }
    }
}
