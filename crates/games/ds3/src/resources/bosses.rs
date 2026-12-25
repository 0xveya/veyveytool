#![allow(clippy::approx_constant)]

#[derive(Clone, Copy)]
pub struct Boss {
    pub name: &'static str,
    pub bonfire_id: u32,
    pub coords: [f32; 3],
    pub angle: f32,
    pub dlc: u8,
    /// From AutoHitCounter's list of events.
    pub death_flag: u32,
}

pub const BOSSES: &[Boss] = &veyveytool_game_macros::table!(Boss, "src/resources/bosses.tsv");
