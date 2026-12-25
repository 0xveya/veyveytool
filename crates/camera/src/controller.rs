//! Free camera integration. Speed settings are per nominal 60 Hz frame.
use super::*;
use std::f32::consts::{PI, TAU};

#[derive(Debug)]
pub struct Controller {
    pub locked: bool,
    pose: Pose,
    reset_fov: f32,
    velocity: Vec3,
    angular: Vec3,
    zoom: f32,
    /// What is left of a quarter tilt or of tilting back upright.
    roll: f32,
    /// Movement too small for the position to take in yet: far from the origin
    /// a slow step is less than a coordinate can tell apart.
    rest: Vec3,
    elapsed: f64,
}

/// Bring `value` closer to `target` and return the way covered meanwhile: an
/// exact first-order low-pass filter over a constant input interval, the same
/// at every frame rate. After `glide` seconds, 63% of the way is done.
fn integrate<T>(value: &mut T, target: T, glide: f32, frames: f32) -> T
where
    T: Copy + std::ops::Sub<Output = T> + std::ops::Mul<f32, Output = T> + std::ops::AddAssign,
{
    if frames <= 0. {
        return target * 0.;
    }
    let glide = glide * 60.;
    if glide.is_nan() || glide <= 0.001 {
        *value = target;
        return target * frames;
    }
    let delta = (target - *value) * -(-frames / glide).exp_m1();
    *value += delta;
    target * frames - delta * glide
}

/// How close to straight up or down the camera may look. Past the pole
/// yaw would turn the picture upside down and the controls would invert.
const POLE: f32 = 0.9998;

/// How far the camera is tilted to its left.
fn tilt(orientation: Quat) -> f32 {
    orientation.to_euler(glam::EulerRot::YXZ).2
}

/// Turn `orientation` left by `yaw` and up by `pitch`, as seen on screen, so
/// left stays left while the camera is tilted. The tilt itself doesn't change,
/// and the camera stops short of the poles so it never flips over.
pub fn look(orientation: Quat, yaw: f32, pitch: f32) -> Quat {
    if yaw == 0. && pitch == 0. {
        return orientation;
    }
    let tilt = tilt(orientation);
    let (sin, cos) = tilt.sin_cos();
    let (yaw, pitch) = (yaw * cos + pitch * sin, pitch * cos - yaw * sin);
    let upright = orientation * Quat::from_rotation_z(-tilt);
    let mut q = (Quat::from_rotation_y(yaw) * upright).normalize();
    let height = |q: Quat| (q * Vec3::NEG_Z).y.abs();
    // Small steps so a fast flick can't jump across the pole.
    let steps = (pitch.abs() / 0.01).ceil().clamp(1., 10_000.);
    let step = Quat::from_rotation_x(pitch / steps);
    for _ in 0..steps as u32 {
        let next = (q * step).normalize();
        if height(next) > POLE.max(height(q)) {
            break;
        }
        q = next;
    }
    (q * Quat::from_rotation_z(tilt)).normalize()
}

/// Turning slows down as the lens zooms in, so the picture moves at the
/// same speed on screen whatever the field of view.
fn zoom_scale(fov: f32, reference: f32) -> f32 {
    let half = |f: f32| (f.clamp(0.001, PI - 0.001) / 2.).tan();
    (half(fov) / half(reference)).clamp(0.02, 2.)
}

/// Smoothing decays exponentially and never reaches zero by itself; stop
/// the residue so a released stick leaves the camera completely still. A slow
/// start is just as small, but on its way to a `target`.
fn settle(v: &mut Vec3, target: Vec3) {
    if target == Vec3::ZERO && v.length_squared() < 1e-12 {
        *v = Vec3::ZERO;
    }
}

impl Default for Controller {
    fn default() -> Self {
        Self::new(Pose::default())
    }
}

impl Controller {
    pub fn new(pose: Pose) -> Self {
        Self {
            pose,
            reset_fov: pose.fov,
            locked: false,
            velocity: Vec3::ZERO,
            angular: Vec3::ZERO,
            zoom: 0.,
            roll: 0.,
            rest: Vec3::ZERO,
            elapsed: 0.,
        }
    }
    /// The unshaken pose, suitable for recording.
    pub fn pose(&self) -> Pose {
        self.pose
    }
    pub fn set_pose(&mut self, pose: Pose) {
        self.pose = pose;
        self.velocity = Vec3::ZERO;
        self.angular = Vec3::ZERO;
        self.zoom = 0.;
        self.roll = 0.;
        self.rest = Vec3::ZERO;
    }

    /// Seconds in which a quarter tilt or a reset gets most of the way.
    const ROLL_GLIDE: f32 = 0.08;

    /// The part of the pending tilt due in `dt` seconds.
    fn roll(&mut self, dt: f32) -> f32 {
        let part = self.roll * -(-dt.max(0.) / Self::ROLL_GLIDE).exp_m1();
        self.roll -= part;
        // Arrive exactly upright, not almost.
        if self.roll.abs() < 0.002 {
            return part + std::mem::take(&mut self.roll);
        }
        part
    }

    pub fn update(&mut self, input: &Input, actions: &Actions, s: &Settings, dt: f32) -> Pose {
        use Action::*;
        let down = |a| actions.contains(&a);
        let axis = |a, b| i32::from(down(a)) as f32 - i32::from(down(b)) as f32;
        if down(ToggleLock) {
            self.locked = !self.locked;
            self.set_pose(self.pose);
        }
        let frames = dt.max(0.) * 60.;
        if !self.locked && frames > 0. {
            let keyboard = s.device != Device::Gamepad;
            let slow = (keyboard && input.modifiers.ctrl) || down(Slower);
            let fast = (keyboard && input.modifiers.alt) || down(Faster);
            let speed = if slow {
                s.slow_multiplier
            } else if fast {
                s.fast_multiplier
            } else {
                1.
            };
            let mut movement = Vec3::new(
                axis(MoveRight, MoveLeft),
                axis(MoveUp, MoveDown),
                axis(MoveBackward, MoveForward),
            );
            let mut turn = Vec3::new(
                axis(TurnUp, TurnDown),
                axis(TurnLeft, TurnRight),
                axis(TiltLeft, TiltRight),
            );
            if keyboard {
                turn += Vec3::new(-input.mouse_delta.y, -input.mouse_delta.x, 0.)
                    * s.mouse_sensitivity
                    / frames;
            }
            if s.device != Device::KeyboardMouse && !down(MovePlayer) {
                let pad = &input.gamepad;
                let stick = stick_deadzone(pad.sticks[s.move_stick as usize], s.stick_deadzone);
                let trigger =
                    |a: Axis| trigger_deadzone(pad.triggers[a as usize], s.trigger_deadzone);
                let up = trigger(s.up_trigger) - trigger(s.down_trigger);
                movement += Vec3::new(stick.x, up, -stick.y);
                let look = stick_deadzone(pad.sticks[s.look_stick as usize], s.stick_deadzone);
                turn += Vec3::new(look.y, -look.x, 0.);
            }
            // Two keys at once don't fly faster than one.
            let flat = Vec2::new(movement.x, movement.z).clamp_length_max(1.);
            movement = Vec3::new(flat.x, movement.y * s.up_multiplier, flat.y);
            if turn.z != 0. {
                self.roll = 0.;
            }
            if s.invert_y {
                turn.x *= -1.;
            }
            let velocity = movement * speed * s.movement_speed;
            let movement = integrate(&mut self.velocity, velocity, s.movement_glide, frames);
            let angular = turn
                * s.rotation_speed
                * zoom_scale(self.pose.fov, self.reset_fov)
                * if slow { speed } else { 1. };
            let rotation = integrate(&mut self.angular, angular, s.rotation_glide, frames);
            settle(&mut self.velocity, velocity);
            settle(&mut self.angular, angular);
            let q = self.pose.orientation;
            let step = q * Vec3::new(movement.x, 0., movement.z) + Vec3::Y * movement.y + self.rest;
            let position = self.pose.position + step;
            self.rest = step - (position - self.pose.position);
            self.pose.position = position;
            self.pose.orientation =
                (look(q, rotation.y, rotation.x) * Quat::from_rotation_z(rotation.z)).normalize();
            let zoom = axis(IncreaseFov, DecreaseFov);
            self.pose.fov = (self.pose.fov
                + integrate(&mut self.zoom, zoom * s.zoom_speed, s.zoom_glide, frames))
            .clamp(0.001, PI - 0.001);
        }
        if down(ResetFov) {
            self.pose.fov = self.reset_fov;
            self.zoom = 0.;
        }
        let quarter_turns = axis(QuarterRollLeft, QuarterRollRight);
        if !self.locked && quarter_turns != 0. {
            self.roll += quarter_turns * std::f32::consts::FRAC_PI_2;
            self.angular.z = 0.;
        }
        if down(ResetTilt) {
            self.roll = -tilt(self.pose.orientation);
            self.angular.z = 0.;
        }
        let roll = self.roll(dt);
        if roll != 0. {
            self.pose.orientation =
                (self.pose.orientation * Quat::from_rotation_z(roll)).normalize();
        }
        self.output(s, dt)
    }

    /// Apply shake only to the output, including during path playback.
    pub fn output(&mut self, s: &Settings, dt: f32) -> Pose {
        self.elapsed += dt.max(0.) as f64;
        let wave = |hz: f32| {
            let p = self.elapsed * hz as f64 * TAU as f64;
            Vec3::new(
                p.sin() as f32,
                (p * 0.73).sin() as f32,
                (p * 1.27).sin() as f32,
            )
        };
        let mut pose = self.pose;
        if s.shake_movement_strength != 0. {
            pose.position += wave(s.shake_frequency_movement) * s.shake_movement_strength;
        }
        if s.shake_rotation_strength != 0. {
            pose.orientation *= Quat::from_scaled_axis(
                wave(s.shake_frequency_rotation) * s.shake_rotation_strength,
            );
        }
        pose
    }
}
