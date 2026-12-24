//! Movement that never jerks: springs that follow a target, keeping their
//! speed when it changes, and a curve for what fades.

/// Springs are worked out in steps this long, so they move the same at any
/// frame rate.
const STEP: f32 = 1. / 480.;
/// After a pause, like a window that was covered, they don't catch up.
const LONGEST: f32 = 0.1;

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub at: f32,
    speed: f32,
    /// How fast it follows, about 1 / the seconds it lags behind.
    pull: f32,
    /// 1 comes to rest without swinging past; less swings.
    damping: f32,
}

impl Spring {
    pub const fn new(at: f32, pull: f32, damping: f32) -> Self {
        Self {
            at,
            speed: 0.,
            pull,
            damping,
        }
    }

    pub fn follow(&mut self, target: f32, elapsed: f32) {
        let mut left = elapsed.min(LONGEST);
        while left > 0. {
            let step = left.min(STEP);
            let force = (target - self.at) * self.pull - 2. * self.damping * self.speed;
            self.speed += force * self.pull * step;
            self.at += self.speed * step;
            left -= step;
        }
    }

    /// Starts from here at this speed, per second.
    pub fn launch(&mut self, at: f32, speed: f32) {
        (self.at, self.speed) = (at, speed);
    }

    /// Goes there at once.
    pub fn rest(&mut self, at: f32) {
        (self.at, self.speed) = (at, 0.);
    }
}

/// From 0 to 1 while `since` passes `delay` and then `time` seconds, fast at
/// first and slow at the end.
pub fn ease(since: f32, delay: f32, time: f32) -> f32 {
    let left = 1. - ((since - delay) / time).clamp(0., 1.);
    1. - left * left * left * left
}

#[cfg(test)]
mod tests {
    use super::{Spring, ease};

    #[test]
    fn a_spring_arrives_the_same_at_any_frame_rate() {
        let after = |frames: u32, damping: f32| {
            let mut spring = Spring::new(0., 18., damping);
            for _ in 0..frames {
                spring.follow(1., 0.2 / frames as f32);
            }
            spring.at
        };
        for damping in [0.5, 1.] {
            assert!((after(6, damping) - after(48, damping)).abs() < 0.02);
        }
        let mut spring = Spring::new(0., 18., 0.5);
        for _ in 0..240 {
            spring.follow(1., 1. / 60.);
        }
        assert!((spring.at - 1.).abs() < 0.001);
    }

    #[test]
    fn only_a_loose_spring_swings_past() {
        let highest = |damping: f32| {
            let mut spring = Spring::new(0., 18., damping);
            (0..120).fold(0f32, |highest, _| {
                spring.follow(1., 1. / 60.);
                highest.max(spring.at)
            })
        };
        assert!(highest(0.5) > 1.05);
        assert!(highest(1.) <= 1.0001);
    }

    #[test]
    fn a_long_pause_is_no_leap() {
        let mut spring = Spring::new(0., 18., 0.5);
        spring.follow(1., 60.);
        assert!(spring.at.is_finite() && spring.at < 1.2, "{spring:?}");
    }

    #[test]
    fn easing_starts_after_the_delay_and_ends_in_time() {
        assert_eq!(ease(0.1, 0.1, 0.3), 0.);
        assert!(ease(0.2, 0.1, 0.3) > 0.5);
        assert_eq!(ease(0.5, 0.1, 0.3), 1.);
    }
}
