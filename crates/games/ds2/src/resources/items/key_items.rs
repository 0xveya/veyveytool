use super::Item;

impl Item {
    const fn default_key_item() -> Self {
        Self {
            category: super::ItemCategory::KeyItems,
            ..Item::default()
        }
    }
}

pub static KEY_ITEMS: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/key_items.tsv",
    ..Item::default_key_item()
);
