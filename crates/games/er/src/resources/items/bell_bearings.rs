use super::Item;

impl Item {
    const fn default_bell_bearing() -> Self {
        Self {
            category: super::ItemCategory::BellBearings,
            ..Item::default()
        }
    }
}

pub static BELL_BEARINGS: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/bell_bearings.tsv",
    ..Item::default_bell_bearing()
);
