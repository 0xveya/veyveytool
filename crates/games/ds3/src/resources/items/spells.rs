use super::Item;

impl Item {
    const fn default_spell() -> Self {
        Self {
            category: super::ItemCategory::Spells,
            stack_size: 1,
            max_storage: 99,
            ..Item::default()
        }
    }
}

pub static SPELLS: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/spells.tsv",
    ..Item::default_spell()
);
