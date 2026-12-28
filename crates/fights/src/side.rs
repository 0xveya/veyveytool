//! From which side of a boss the player fights.
use std::f32::consts::FRAC_PI_4;

/// A quarter of the ground around a boss, by where it faces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    Front,
    Right,
    Behind,
    Left,
}

pub const SIDES: [Side; 4] = [Side::Front, Side::Right, Side::Behind, Side::Left];

impl Side {
    /// `angle` is in radians from where the boss faces, positive to its right.
    pub fn at(angle: f32) -> Self {
        match angle.abs() {
            angle if angle <= FRAC_PI_4 => Self::Front,
            angle if angle >= 3. * FRAC_PI_4 => Self::Behind,
            _ if angle > 0. => Self::Right,
            _ => Self::Left,
        }
    }
}
