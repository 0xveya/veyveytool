use crate::esd::TalkCommand;

pub const MENUS: &[TalkCommand] =
    &veyveytool_game_macros::table!(TalkCommand, "src/resources/menus.tsv");

pub const SHOPS: &[TalkCommand] =
    &veyveytool_game_macros::table!(TalkCommand, "src/resources/shops.tsv");
