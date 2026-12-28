//! Where a character stands, and bringing the player back there.
use {
    crate::{
        chr_ctrl::{ChrCtrl, ResolvedChrPtr},
        offsets::chr_ctrl::{self as chr, position_ctrl_offsets},
        player::player,
        travel, utility,
    },
    anyhow::{Result, ensure},
    veyveytool_game::position::Position,
    veyveytool_memory::sys::{read, write},
};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    map: u32,
    at: [f32; 4],
    forward: [f32; 4],
    /// The same for a warp.
    warp_to: [f32; 4],
    turned: [f32; 4],
}

impl Place {
    pub fn of(character: &mut ChrCtrl) -> Result<Self> {
        let base = character.base;
        let place = Self {
            map: utility::get_area_id()?,
            at: read(base + chr::COORDS)?,
            forward: read(base + chr::FORWARD)?,
            warp_to: read(base + chr::WARP_COORDS)?,
            turned: quaternion(read(base + chr::ROTATION)?),
        };
        ensure!(
            (place.at.iter().chain(&place.warp_to)).all(|v| v.is_finite()),
            "Position unavailable"
        );
        Ok(place)
    }

    /// The same as a position to keep. Characters stand upright, so the way
    /// they face is all of their turn.
    pub fn position(&self) -> Position {
        let [x, y, z, _] = self.warp_to;
        let [_, turned, _, w] = self.turned;
        Position {
            block: self.map,
            at: [x, y, z],
            angle: 2. * turned.atan2(w),
        }
    }

    /// Where a kept position is, seen from here.
    pub fn of_position(&self, to: Position) -> Self {
        let [x, y, z] = to.at;
        let (sin, cos) = (to.angle / 2.).sin_cos();
        let warp_to = [x, y, z, 1.];
        // Both are the same directions, only from another origin.
        let at = [0, 1, 2].map(|axis| self.at[axis] + warp_to[axis] - self.warp_to[axis]);
        Self {
            map: to.block,
            at: [at[0], at[1], at[2], self.at[3]],
            forward: [to.angle.sin(), 0., to.angle.cos(), 0.],
            warp_to,
            turned: [0., sin, 0., cos],
        }
    }

    /// Bring the player there, with a warp when it's another area.
    pub fn go(&self) -> Result<()> {
        if self.map != utility::get_area_id()? {
            return travel::warp_to(self.map, self.warp_to, self.turned);
        }
        let position = player()?.get_ptr(ResolvedChrPtr::Position)?;
        write(position + position_ctrl_offsets::POSITION, self.at)?;
        write(position + position_ctrl_offsets::FORWARD, self.forward)?;
        let flags = position + position_ctrl_offsets::FLAGS;
        Ok(write::<u8>(flags, read::<u8>(flags)? | 0b11)?)
    }
}

/// A turn as `x, y, z, w` from the three rows of a rotation.
fn quaternion([m0, m1, m2]: [[f32; 4]; 3]) -> [f32; 4] {
    let trace = m0[0] + m1[1] + m2[2];
    if trace > 0. {
        let s = (trace + 1.).sqrt() * 2.;
        [
            (m1[2] - m2[1]) / s,
            (m2[0] - m0[2]) / s,
            (m0[1] - m1[0]) / s,
            0.25 * s,
        ]
    } else if m0[0] > m1[1] && m0[0] > m2[2] {
        let s = (1. + m0[0] - m1[1] - m2[2]).sqrt() * 2.;
        [
            0.25 * s,
            (m0[1] + m1[0]) / s,
            (m0[2] + m2[0]) / s,
            (m1[2] - m2[1]) / s,
        ]
    } else if m1[1] > m2[2] {
        let s = (1. + m1[1] - m0[0] - m2[2]).sqrt() * 2.;
        [
            (m0[1] + m1[0]) / s,
            0.25 * s,
            (m1[2] + m2[1]) / s,
            (m2[0] - m0[2]) / s,
        ]
    } else {
        let s = (1. + m2[2] - m0[0] - m1[1]).sqrt() * 2.;
        [
            (m0[2] + m2[0]) / s,
            (m1[2] + m2[1]) / s,
            0.25 * s,
            (m0[1] - m1[0]) / s,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::quaternion;

    /// The rows of a turn around the y axis.
    fn around_y(angle: f32) -> [[f32; 4]; 3] {
        let (sin, cos) = angle.sin_cos();
        [[cos, 0., -sin, 0.], [0., 1., 0., 0.], [sin, 0., cos, 0.]]
    }

    #[test]
    fn a_turn_is_half_its_angle_in_a_quaternion() {
        for degrees in [0f32, 30., 90., 150., 179., -45., -170.] {
            let angle = degrees.to_radians();
            let [x, y, z, w] = quaternion(around_y(angle));
            let (sin, cos) = (angle / 2.).sin_cos();
            // The same turn has two quaternions.
            let sign = if y * sin < 0. { -1. } else { 1. };
            for (got, want) in [(x, 0.), (y, sin), (z, 0.), (w, cos)] {
                assert!((got * sign - want).abs() < 1e-3, "{degrees}: {got} {want}");
            }
        }
    }
}
