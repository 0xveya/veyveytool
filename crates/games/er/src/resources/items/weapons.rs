use super::Item;

impl Item {
    const fn default_weapon() -> Self {
        Self {
            category: super::ItemCategory::Weapons,
            ..Item::default()
        }
    }
}

pub static WEAPONS: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/weapons.tsv",
    ..Item::default_weapon()
);
