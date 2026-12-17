use super::Item;

impl Item {
    const fn default_gesture() -> Self {
        Self {
            category: super::ItemCategory::Gestures,
            stack_size: 1,
            max_storage: 1,
            ..Item::default()
        }
    }
}

pub static GESTURES: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/gestures.tsv",
    ..Item::default_gesture()
);
