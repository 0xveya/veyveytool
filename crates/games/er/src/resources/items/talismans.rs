use super::Item;

impl Item {
    const fn default_talisman() -> Self {
        Self {
            category: super::ItemCategory::Talismans,
            ..Item::default()
        }
    }
}

pub static TALISMANS: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/talismans.tsv",
    ..Item::default_talisman()
);
