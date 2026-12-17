use super::Item;

impl Item {
    const fn default_incantation() -> Self {
        Self {
            category: super::ItemCategory::Incantations,
            max_storage: 600,
            ..Item::default()
        }
    }
}

pub static INCANTATIONS: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/incantations.tsv",
    ..Item::default_incantation()
);
