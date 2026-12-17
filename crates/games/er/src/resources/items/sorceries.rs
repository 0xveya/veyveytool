use super::Item;

impl Item {
    const fn default_sorcery() -> Self {
        Self {
            category: super::ItemCategory::Sorceries,
            max_storage: 600,
            ..Item::default()
        }
    }
}

pub static SORCERIES: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/sorceries.tsv",
    ..Item::default_sorcery()
);
