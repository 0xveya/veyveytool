#![allow(clippy::approx_constant)]

#[derive(Clone, Copy)]
pub struct Boss {
    pub name: &'static str,
    pub main_area: &'static str,
    pub is_initialize_dead_set: bool,
    pub npc_param_ids: &'static [i32],
    pub block_id: i32,
    pub flags: &'static [(u32, bool)],
    pub fe_flags: &'static [(u32, bool)],
    pub coords: [f32; 3],
    pub angle: f32,
    pub is_night: bool,
    pub boss_block_ids: &'static [i32],
    pub dlc: bool,
}

pub static BOSSES: &[Boss] =
    &veyveytool_game_macros::table!(Boss, "src/resources/bosses.tsv");
