//! How far apart two bodies are. Every hitbox and every part of a body is a capsule: all
//! that is closer to a line than some radius.
use glam::{Mat4, Vec3};

/// A sphere when both ends are the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Capsule {
    pub ends: [Vec3; 2],
    pub radius: f32,
}

impl Capsule {
    pub fn placed(self, place: &Mat4) -> Self {
        Self {
            ends: self.ends.map(|end| place.transform_point3(end)),
            ..self
        }
    }

    /// How much room there is between both, below 0 when they touch.
    pub fn gap(&self, other: &Self) -> f32 {
        between(self.ends, other.ends) - self.radius - other.radius
    }

    /// The least room there is between `other` and this capsule on its way `to` another
    /// place.
    ///
    /// The game moves a hitbox in straight parts, one for each 10° that it turns. In a part
    /// it doesn't turn, but points where it does at the end of it.
    pub fn gap_on_the_way(&self, to: &Self, other: &Self) -> f32 {
        const TURN: f32 = 10.;
        const MOST: f32 = 10.;
        let [before, after] = [self, to].map(|capsule| capsule.ends[1] - capsule.ends[0]);
        let turns = before.length_squared() > 1e-6 && after.length_squared() > 1e-6;
        let turned = if turns {
            before.angle_between(after).to_degrees()
        } else {
            0.
        };
        let parts = (turned / TURN).floor().clamp(1., MOST) as usize;
        let shares = (0..=parts).map(|part| part as f32 / parts as f32);
        let shares: Vec<f32> = shares.collect();
        let gaps = shares.windows(2).map(|part| {
            let along = before.lerp(after, part[1]).normalize_or_zero() * after.length();
            closest(part[0], part[1], |share| {
                let from = self.ends[0].lerp(to.ends[0], share);
                between([from, from + along], other.ends)
            })
        });
        gaps.fold(f32::INFINITY, f32::min) - to.radius - other.radius
    }
}

/// The least value of `distance` from one share of the way to another. The distance
/// between two bodies of which one moves straight on falls until they are closest and
/// rises afterwards, so the shorter of two of its values tells where not to look.
fn closest(from: f32, to: f32, distance: impl Fn(f32) -> f32) -> f32 {
    /// The golden ratio, with which each step needs only one more value.
    const RATIO: f32 = 0.618_034;
    /// Enough to find a place on 20 m to within a millimetre.
    const STEPS: usize = 21;
    let (mut low, mut high) = (from, to);
    let mut inner = [high - RATIO * (high - low), low + RATIO * (high - low)];
    let mut values = inner.map(&distance);
    for _ in 0..STEPS {
        if values[0] < values[1] {
            high = inner[1];
            inner = [high - RATIO * (high - low), inner[0]];
            values = [distance(inner[0]), values[0]];
        } else {
            low = inner[0];
            inner = [inner[1], low + RATIO * (high - low)];
            values = [values[1], distance(inner[1])];
        }
    }
    let ends = distance(from).min(distance(to));
    values[0].min(values[1]).min(ends)
}

/// The distance between two lines with these ends.
fn between(a: [Vec3; 2], b: [Vec3; 2]) -> f32 {
    let [on_a, on_b] = closest_shares(a, b);
    a[0].lerp(a[1], on_a).distance(b[0].lerp(b[1], on_b))
}

/// How far along each of two lines its closest point to the other one is, from 0 to 1. From Christer Ericson, Real-Time
/// Collision Detection, 5.1.9.
pub fn closest_shares(a: [Vec3; 2], b: [Vec3; 2]) -> [f32; 2] {
    /// Lines shorter than this, squared, are points.
    const POINT: f32 = 1e-9;
    let (along_a, along_b, apart) = (a[1] - a[0], b[1] - b[0], a[0] - b[0]);
    let (length_a, length_b) = (along_a.length_squared(), along_b.length_squared());
    let on_b = along_b.dot(apart);
    if length_a <= POINT && length_b <= POINT {
        [0., 0.]
    } else if length_a <= POINT {
        [0., (on_b / length_b).clamp(0., 1.)]
    } else {
        let start = along_a.dot(apart);
        if length_b <= POINT {
            [(-start / length_a).clamp(0., 1.), 0.]
        } else {
            let both = along_a.dot(along_b);
            let slant = length_a * length_b - both * both;
            // Any point does for lines that are parallel.
            let on_a = if slant > 1e-6 * length_a * length_b {
                ((both * on_b - start * length_b) / slant).clamp(0., 1.)
            } else {
                0.
            };
            // Past an end of the other line, the closest point of this one is another.
            let from_a = (both * on_a + on_b) / length_b;
            if from_a < 0. {
                [(-start / length_a).clamp(0., 1.), 0.]
            } else if from_a > 1. {
                [((both - start) / length_a).clamp(0., 1.), 1.]
            } else {
                [on_a, from_a]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_1_SQRT_2;

    fn line(from: [f32; 3], to: [f32; 3]) -> Capsule {
        Capsule {
            ends: [Vec3::from(from), Vec3::from(to)],
            radius: 0.,
        }
    }

    fn near(found: f32, expected: f32) {
        assert!((found - expected).abs() < 2e-3, "{found} isn't {expected}");
    }

    #[test]
    fn the_closest_points_can_be_anywhere_on_both_lines() {
        let one = line([0., 0., 0.], [4., 0., 0.]);
        let cases = [
            // They cross, one above the other.
            (line([2., 1., -1.], [2., 1., 1.]), 1.),
            // They are parallel, beside each other or one behind the other.
            (line([1., 0., 2.], [9., 0., 2.]), 2.),
            (line([7., 0., 4.], [9., 0., 4.]), 5.),
            // Between two ends, 3 m along and 4 m to the side.
            (line([7., 4., 0.], [9., 8., 0.]), 5.),
            // An end of the other one and the middle of this one, where the endless lines
            // would cross somewhere else.
            (line([3., 2., 0.], [9., 8., 0.]), 2.),
            // A point.
            (line([-3., 4., 0.], [-3., 4., 0.]), 5.),
        ];
        for (other, expected) in cases {
            near(one.gap(&other), expected);
            near(other.gap(&one), expected);
        }
        let point = line([1., 1., 1.], [1., 1., 1.]);
        near(point.gap(&line([1., 1., 4.], [1., 1., 4.])), 3.);
    }

    #[test]
    fn a_gap_is_between_the_surfaces() {
        let thick = |capsule: Capsule, radius| Capsule { radius, ..capsule };
        let one = thick(line([0., 0., 0.], [0., 2., 0.]), 0.3);
        let other = thick(line([1., 1., 0.], [2., 1., 0.]), 0.2);
        near(one.gap(&other), 0.5);
        near(one.gap(&thick(other, 0.9)), -0.2);
    }

    #[test]
    fn nothing_is_skipped_between_two_frames() {
        // A spear that flies 17 m in a frame goes through a thin leg on its way.
        let leg = line([6.123, 0., 0.], [6.123, 1., 0.]);
        let spear = line([0., 0.5, -1.], [0., 0.5, 1.]);
        let later = line([17., 0.5, -1.], [17., 0.5, 1.]);
        near(spear.gap_on_the_way(&later, &leg), 0.);
        assert!(spear.gap(&leg) > 6. && later.gap(&leg) > 10.);
    }

    #[test]
    fn a_turning_sword_is_tested_in_nine_directions() {
        // It is 2 m long and turns by 90° around its handle, in 9 parts. The two next to a
        // player at 45° point to 38.66° and 51.34°, which is 0.21 m beside them.
        let sword = line([0., 1., 0.], [2., 1., 0.]);
        let later = line([0., 1., 0.], [0., 1., 2.]);
        let away = 1.9 * FRAC_1_SQRT_2;
        let player = Capsule {
            radius: 0.1,
            ..line([away, 0., away], [away, 2., away])
        };
        near(sword.gap_on_the_way(&later, &player), 0.11);
        assert!(sword.gap(&player) > 1. && later.gap(&player) > 1.);
    }
}
