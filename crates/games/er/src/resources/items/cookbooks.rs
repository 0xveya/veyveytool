use super::Item;

impl Item {
    const fn default_cookbook() -> Self {
        Self {
            category: super::ItemCategory::Cookbooks,
            ..Item::default()
        }
    }
}

pub static COOKBOOKS: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/cookbooks.tsv",
    ..Item::default_cookbook()
);
