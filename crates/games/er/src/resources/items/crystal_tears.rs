use super::Item;

impl Item {
    const fn default_crystal_tear() -> Self {
        Self {
            category: super::ItemCategory::CrystalTears,
            ..Item::default()
        }
    }
}

pub static CRYSTAL_TEARS: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/crystal_tears.tsv",
    ..Item::default_crystal_tear()
);
