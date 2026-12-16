//! Timeline editing, spline sampling and playback. All times are in seconds.
use super::*;
use anyhow::{Context, Result, ensure};
use std::sync::OnceLock;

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
            duration > 0. && seconds.is_finite() && seconds > 0.,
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
        const MAX_NODES: usize = 10_000;
        ensure!(
            self.nodes.len() <= MAX_NODES,
            "Camera path has too many keyframes (limit {MAX_NODES})"
        );
        let mut previous_time = 0.0_f32;
        for (i, node) in self.nodes.iter_mut().enumerate() {
            ensure!(
                node.time.is_finite() && node.time >= 0.0,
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
            if let Some(hours) = node.frame.time_of_day {
                ensure!(
                    hours.is_finite() && (0.0..=24.0).contains(&hours),
                    "Keyframe {} has an invalid time of day",
                    i + 1
                );
            }
            if let Some(speed) = node.frame.game_speed {
                ensure!(
                    speed.is_finite() && speed > 0.0,
                    "Keyframe {} has an invalid game speed",
                    i + 1
                );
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
    pub fn add(&mut self, frame: Frame) {
        self.insert(self.nodes.len(), frame)
    }
    pub fn insert_before(&mut self, frame: Frame) {
        self.insert(self.active.unwrap_or(0), frame)
    }
    pub fn insert_after(&mut self, frame: Frame) {
        self.insert(self.active.map_or(0, |i| i + 1), frame)
    }
    fn insert(&mut self, i: usize, frame: Frame) {
        let time = if i == 0 {
            for n in &mut self.nodes {
                n.time += 1.;
            }
            0.
        } else if i == self.nodes.len() {
            self.duration() + 1.
        } else {
            let prev = self.nodes[i - 1].time;
            let next = self.nodes[i].time;
            let middle = prev.midpoint(next);
            if middle <= prev || middle >= next {
                for n in &mut self.nodes[i..] {
                    n.time += 1.;
                }
                next
            } else {
                middle
            }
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
            for n in &mut self.nodes {
                n.time -= start;
            }
        }
        self.active = self.nodes.len().checked_sub(1).map(|last| last.min(i));
        self.arc_times.take();
        Some(old)
    }

    /// Reorder the keyframes while preserving the timeline's time slots.
    pub fn move_active(&mut self, to: usize) -> bool {
        let Some(from) = self.active else {
            return false;
        };
        if to >= self.nodes.len() {
            return false;
        }
        let range = from.min(to)..=from.max(to);
        let nodes = &mut self.nodes[range];
        let times: Vec<_> = nodes.iter().map(|n| n.time).collect();
        if from < to {
            nodes.rotate_left(1);
        } else {
            nodes.rotate_right(1);
        }
        for (node, time) in nodes.iter_mut().zip(times) {
            node.time = time;
        }
        self.active = Some(to);
        self.arc_times.take();
        true
    }
    pub fn retime(&mut self, time: f32) -> Result<()> {
        let i = self.active.context("No active node")?;
        ensure!(
            time.is_finite()
                && i > 0
                && time > self.nodes[i - 1].time
                && self.nodes.get(i + 1).is_none_or(|next| time < next.time),
            "The first node stays at zero and keyframe times must increase"
        );
        self.nodes[i].time = time;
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
        if self.constant_speed && !self.arc_times().is_empty() {
            return Some(self.arc_times()[i * STEPS]);
        }
        Some(node.time)
    }

    fn segment(&self, time: f32) -> (usize, f32) {
        let last = self.nodes.len() - 1;
        if time <= 0. {
            return (0, 0.);
        }
        if time >= self.duration() {
            return (last - 1, 1.);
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
            );
        }
        let i = self
            .nodes
            .partition_point(|n| n.time <= time)
            .clamp(1, last)
            - 1;
        let (a, b) = (self.nodes[i], self.nodes[i + 1]);
        let t = (time - a.time) / (b.time - a.time);
        (i, t + t * (1. - t) * (b.ease * t - a.ease * (1. - t)))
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
        let (i, t) = self.segment(time);
        let segment = self.neighbors(i);
        let [_, a, b, _] = segment;
        if t == 0. {
            return Some(a.frame);
        }
        if t == 1. {
            return Some(b.frame);
        }
        let s = t * t * (3. - 2. * t);
        let pose = Pose {
            position: position(segment, t),
            orientation: rotation(segment, t),
            fov: a.frame.pose.fov + (b.frame.pose.fov - a.frame.pose.fov) * s,
        };
        let time_of_day = match (a.frame.time_of_day, b.frame.time_of_day) {
            (Some(x), Some(y)) => {
                Some((x + ((y - x + 12.).rem_euclid(24.) - 12.) * s).rem_euclid(24.))
            }
            _ => None,
        };
        let game_speed = match (a.frame.game_speed, b.frame.game_speed) {
            (Some(x), Some(y)) => Some(x + (y - x) * s),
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
    pub fn scrub(&mut self, path: &CameraPath, delta: f32) {
        self.seek(path, self.time + delta);
        self.pause();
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
