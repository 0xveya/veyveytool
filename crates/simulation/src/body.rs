//! What of the player can be hit.
use crate::capsule::Capsule;
use glam::{Mat4, Vec3};

/// A part of the player's body.
pub struct Part {
    /// The name of the bone that carries it.
    pub bone: &'static str,
    /// In the space of that bone.
    ends: [[f32; 3]; 2],
    radius: f32,
    /// Whether nothing touches it in a jump.
    pub is_low: bool,
}

const fn low(bone: &'static str, from: [f32; 3], to: [f32; 3], radius: f32) -> Part {
    Part {
        bone,
        ends: [from, to],
        radius,
        is_low: true,
    }
}

const fn high(bone: &'static str, from: [f32; 3], to: [f32; 3], radius: f32) -> Part {
    Part {
        is_low: false,
        ..low(bone, from, to, radius)
    }
}

/// The capsules of `c0000.HKX` in `/chr/c0000.chrbnd.dcx`. They are the same with any armour.
#[rustfmt::skip]
pub const PARTS: [Part; 18] = [
    low("Pelvis", [0.002, 0.064, 0.001], [0.002, -0.063, 0.001], 0.117),
    low("L_Thigh", [-0.018, 0.006, 0.], [0.409, 0.006, 0.], 0.077),
    low("R_Thigh", [-0.018, -0.007, 0.], [0.409, -0.007, 0.], 0.077),
    low("Spine", [0.054, -0.087, -0.004], [0.054, 0.087, -0.004], 0.085),
    low("L_Calf", [-0.027, 0.007, -0.007], [0.417, 0.007, -0.007], 0.078),
    low("R_Calf", [-0.027, -0.007, -0.007], [0.417, -0.007, -0.007], 0.079),
    low("Spine1", [0.094, -0.072, -0.004], [0.094, 0.072, -0.004], 0.09),
    low("L_Foot", [0.084, 0., 0.181], [0.045, 0., -0.003], 0.068),
    low("R_Foot", [0.042, 0., -0.003], [0.081, 0., 0.181], 0.068),
    high("Spine2", [0.122, -0.06, -0.004], [0.122, 0.06, -0.004], 0.101),
    high("Neck", [0.032, 0., 0.003], [0.066, 0., 0.003], 0.047),
    high("Head", [0.055, 0., 0.012], [0.092, 0., 0.012], 0.088),
    high("L_UpperArm", [-0.008, 0., 0.006], [0.236, 0., 0.006], 0.067),
    high("R_UpperArm", [-0.009, 0., 0.006], [0.236, 0., 0.006], 0.067),
    high("L_Forearm", [-0.001, -0.002, 0.], [0.214, -0.002, 0.], 0.065),
    high("R_Forearm", [-0.001, 0.002, 0.], [0.215, 0.002, 0.], 0.064),
    high("L_Hand", [0.035, -0.002, 0.003], [0.087, -0.002, 0.003], 0.046),
    high("R_Hand", [0.037, 0., 0.], [0.09, 0., 0.], 0.045),
];

/// The player's body where these matrices put its bones, in the order of [`PARTS`].
pub fn placed(bones: &[Mat4; PARTS.len()]) -> [Capsule; PARTS.len()] {
    std::array::from_fn(|place| {
        let Part { ends, radius, .. } = PARTS[place];
        let ends = ends.map(Vec3::from);
        Capsule { ends, radius }.placed(&bones[place])
    })
}

/// What keeps the player from being hit in a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Protection(pub u32);

impl Protection {
    /// From everything, such as while a critical hit is dealt.
    const INVINCIBLE: u32 = 1;
    /// By a roll or something like it, which some attacks ignore.
    const DODGING: u32 = 1 << 1 | 1 << 5;
    /// In the air.
    const JUMPING: u32 = 1 << 4;

    /// Whether an attack goes through the whole body. `ignores_dodges` and `spares_jumps`
    /// are about the attack.
    pub fn is_whole(self, ignores_dodges: bool, spares_jumps: bool) -> bool {
        let has = |flags: u32| self.0 & flags != 0;
        let dodges = has(Self::DODGING) || spares_jumps && has(Self::JUMPING);
        has(Self::INVINCIBLE) || dodges && !ignores_dodges
    }

    /// Whether an attack goes through the parts that [are low](Part::is_low).
    pub fn is_low(self) -> bool {
        self.0 & Self::JUMPING != 0
    }
}
