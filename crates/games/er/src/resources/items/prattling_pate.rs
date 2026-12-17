use super::Item;

impl Item {
    const fn default_prattling_pate() -> Self {
        Self {
            category: super::ItemCategory::PrattlingPate,
            max_storage: 600,
            ..Item::default()
        }
    }
}

pub static PRATTLING_PATE: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/prattling_pate.tsv",
    ..Item::default_prattling_pate()
);
