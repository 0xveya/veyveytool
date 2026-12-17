use super::Item;

impl Item {
    const fn default_spirit_ash() -> Self {
        Self {
            category: super::ItemCategory::SpiritAshes,
            stack_size: 1,
            max_storage: 600,
            ..Item::default()
        }
    }
}

pub static SPIRIT_ASHES: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/spirit_ashes.tsv",
    ..Item::default_spirit_ash()
);
