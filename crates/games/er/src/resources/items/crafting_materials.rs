use super::Item;

impl Item {
    const fn default_crafting_material() -> Self {
        Self {
            category: super::ItemCategory::CraftingMaterials,
            stack_size: 999,
            max_storage: 999,
            ..Item::default()
        }
    }
}

pub static CRAFTING_MATERIALS: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/crafting_materials.tsv",
    ..Item::default_crafting_material()
);
