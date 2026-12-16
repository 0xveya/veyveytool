pub struct Boss {
    pub name: &'static str,
    pub coords: [f32; 3],
    pub angle: f32,
    pub bonfire_id: u32,
    pub death_flag: u32,
}

pub const BOSSES: &[Boss] =
    &veyveytool_game_macros::table!(Boss, "src/resources/bosses.tsv");
