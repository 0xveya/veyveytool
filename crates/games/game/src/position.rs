//! A position in a game that can be kept: where it is and how to face there.
use anyhow::{Result, ensure};

/// A map block, the point in it as the game warps there, and the angle to face
/// in radians.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Position {
    pub block: u32,
    pub at: [f32; 3],
    pub angle: f32,
}

impl Position {
    /// It may come from a file, or from a game that has no player yet.
    pub fn check(self) -> Result<Self> {
        let is_there = self.at.iter().chain([&self.angle]).all(|v| v.is_finite());
        ensure!(
            is_there && !matches!(self.block, 0 | u32::MAX),
            "Position unavailable"
        );
        Ok(self)
    }
}
