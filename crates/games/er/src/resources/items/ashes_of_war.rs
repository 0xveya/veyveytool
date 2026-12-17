use super::Item;

impl Item {
    const fn default_aow() -> Self {
        Self {
            category: super::ItemCategory::AshesOfWar,
            max_storage: 0,
            ..Item::default()
        }
    }
}

pub static ASHES_OF_WAR: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/ashes_of_war.tsv",
    ..Item::default_aow()
);
