use super::Item;

impl Item {
    const fn default_weapon() -> Self {
        Self {
            category: super::ItemCategory::Weapons,
            stack_size: 1,
            max_storage: 1,
            ..Item::default()
        }
    }
}

pub static WEAPONS: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/weapons.tsv",
    ..Item::default_weapon()
);
