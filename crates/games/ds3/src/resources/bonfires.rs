pub struct Bonfire {
    pub name: &'static str,
    pub bonfire_id: u32,
    pub main_area: &'static str,
    pub dlc: u8,
    /// Set once it is lit (`BonfireWarpParam` in the game's files).
    pub flag: Option<u32>,
}

pub const BONFIRES: &[Bonfire] =
    &veyveytool_game_macros::table!(Bonfire, "src/resources/bonfires.tsv");
