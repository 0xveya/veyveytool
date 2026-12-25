#![allow(clippy::approx_constant)]

#[derive(Clone, Copy)]
pub struct Boss {
    pub name: &'static str,
    pub bonfire_id: u32,
    pub coords: [f32; 3],
    pub angle: f32,
    pub dlc: u8,
    /// Set once it is dead, as the game's own event scripts do.
    pub death_flag: u32,
    /// What else its death sets and its fight asks about.
    pub death_flags: &'static [u32],
    /// Set once you have met it.
    pub intro_flags: &'static [u32],
}

pub const BOSSES: &[Boss] = &veyveytool_game_macros::table!(Boss, "src/resources/bosses.tsv");
