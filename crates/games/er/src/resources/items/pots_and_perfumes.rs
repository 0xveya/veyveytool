use super::Item;

impl Item {
    const fn default_pots_and_perfumes() -> Self {
        Self {
            category: super::ItemCategory::PotsAndPerfumes,
            stack_size: 10,
            max_storage: 600,
            ..Item::default()
        }
    }
}

pub static POTS_AND_PERFUMES: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/pots_and_perfumes.tsv",
    ..Item::default_pots_and_perfumes()
);
