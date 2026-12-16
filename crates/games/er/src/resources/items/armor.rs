use super::Item;

pub static ARMOR: &[Item] =
    &veyveytool_game_macros::table!(Item, "src/resources/items/armor.tsv", ..Item::default());
