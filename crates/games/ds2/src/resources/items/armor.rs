use super::Item;

impl Item {
    const fn default_armor() -> Self {
        Self {
            category: super::ItemCategory::Armor,
            stack_size: 1,
            ..Item::default()
        }
    }
}

pub static ARMOR: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/armor.tsv",
    ..Item::default_armor()
);
