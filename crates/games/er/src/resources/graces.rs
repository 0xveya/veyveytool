#[derive(Clone, Copy)]
pub struct Grace {
    pub main_area: &'static str,
    pub name: &'static str,
    pub grace_entity_id: i64,
    pub flag_id: u32,
    pub dlc: bool,
    /// The map tile it is in, and where in it (`BonfireWarpParam`).
    pub map: [u8; 4],
    pub coords: [f32; 3],
}

pub static GRACES: &[Grace] = &veyveytool_game_macros::table!(Grace, "src/resources/graces.tsv");
