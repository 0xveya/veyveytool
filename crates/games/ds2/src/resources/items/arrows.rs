use super::Item;

impl Item {
    const fn default_arrow() -> Self {
        Self {
            category: super::ItemCategory::Arrows,
            stack_size: 999,
            ..Item::default()
        }
    }
}

pub static ARROWS: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/arrows.tsv",
    ..Item::default_arrow()
);
