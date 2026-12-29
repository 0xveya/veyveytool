//! From where a boss picks what it does.
use veyveytool_fights::side::Side;

/// Where a ring around the boss ends and the next one begins, in metres.
pub const RINGS: [f32; 2] = [3., 6.];

/// Where the player was when a boss picked an act.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub side: Side,
    /// Counts the [`RINGS`] that end closer to the boss.
    pub ring: usize,
}

impl Spot {
    /// `distance` in metres, `angle` in radians from where the boss faces, positive
    /// to its right.
    pub fn new(distance: f32, angle: f32) -> Self {
        Self {
            side: Side::at(angle),
            ring: RINGS.iter().filter(|ring| distance > **ring).count(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn the_ground_is_told_apart_by_where_the_boss_faces() {
        let spot = |distance, angle| {
            let spot = Spot::new(distance, angle);
            (spot.side, spot.ring)
        };
        assert_eq!(spot(1., 0.2), (Side::Front, 0));
        assert_eq!(spot(4., PI / 2.), (Side::Right, 1));
        assert_eq!(spot(7., -PI / 2.), (Side::Left, 2));
        // Straight behind is as far to the left as to the right.
        assert_eq!(spot(1., 3.), (Side::Behind, 0));
        assert_eq!(spot(1., -3.), (Side::Behind, 0));
    }
}
