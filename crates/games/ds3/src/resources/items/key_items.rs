use super::Item;

impl Item {
    const fn default_key_item() -> Self {
        Self {
            category: super::ItemCategory::KeyItems,
            stack_size: 1,
            max_storage: 1,
            ..Item::default()
        }
    }
}

pub static KEY_ITEMS: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/key_items.tsv",
    ..Item::default_key_item()
);
