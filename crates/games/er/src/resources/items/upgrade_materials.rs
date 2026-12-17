use super::Item;

impl Item {
    const fn default_upgrade_material() -> Self {
        Self {
            category: super::ItemCategory::UpgradeMaterials,
            stack_size: 999,
            max_storage: 999,
            ..Item::default()
        }
    }
}

pub static UPGRADE_MATERIALS: &[Item] = &veyveytool_game_macros::table!(
    Item,
    "src/resources/items/upgrade_materials.tsv",
    ..Item::default_upgrade_material()
);
