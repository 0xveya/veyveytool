use super::Item;

impl Item {
    const fn default_consumable() -> Self {
        Self {
            category: super::ItemCategory::Consumables,
            ..Item::default()
        }
    }
}

pub static CONSUMABLES: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/consumables.tsv",
    ..Item::default_consumable()
);
