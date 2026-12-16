#[derive(Clone, Copy)]
pub struct Grace {
    pub main_area: &'static str,
    pub name: &'static str,
    pub grace_entity_id: i64,
    pub flag_id: u32,
    pub dlc: bool,
}

pub static GRACES: &[Grace] =
    &veyveytool_game_macros::table!(Grace, "src/resources/graces.tsv");
