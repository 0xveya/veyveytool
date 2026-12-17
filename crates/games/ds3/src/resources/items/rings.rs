use super::Item;

impl Item {
    const fn default_ring() -> Self {
        Self {
            category: super::ItemCategory::Rings,
            stack_size: 1,
            max_storage: 1,
            ..Item::default()
        }
    }
}

pub static RINGS: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/rings.tsv",
    ..Item::default_ring()
);
