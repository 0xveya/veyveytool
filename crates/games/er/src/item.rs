use {
    crate::{
        event,
        mem::*,
        offsets::{
            code_cave::CaveAddr,
            module_offsets::{BasePointer, Function},
        },
        resources::{
            ASM,
            aow::{AFFINITIES, AOW, Affinity, Aow},
            items::{
                Item, ItemCategory, armor::ARMOR, arrows::ARROWS, ashes_of_war::ASHES_OF_WAR,
                bell_bearings::BELL_BEARINGS, consumables::CONSUMABLES, cookbooks::COOKBOOKS,
                crafting_materials::CRAFTING_MATERIALS, crystal_tears::CRYSTAL_TEARS,
                incantations::INCANTATIONS, key_items::KEY_ITEMS,
                pots_and_perfumes::POTS_AND_PERFUMES, prattling_pate::PRATTLING_PATE,
                sorceries::SORCERIES, spirit_ashes::SPIRIT_ASHES, talismans::TALISMANS,
                upgrade_materials::UPGRADE_MATERIALS, weapons::WEAPONS,
            },
        },
        utils::{
            DlcError, DlcVersionError, TarnishedPackError, dlc_check, dlc_version_check,
            player_loaded_check, tarnished_pack_version_check,
        },
    },
    veyveytool_memory::{address::POINTER, slice_ops::*, sys::write_args},
};

pub struct ItemSpawnRequest {
    pub item: Item,
    pub quantity: i64,
    pub upgrade: i64,
    pub aow: Aow,
    pub affinity: Affinity,
}

impl ItemSpawnRequest {
    pub fn new(item: Item) -> Self {
        Self {
            item,
            quantity: 1,
            upgrade: 0,
            aow: AOW[0],
            affinity: AFFINITIES[0],
        }
    }
    pub fn with_quantity(mut self, quantity: i64) -> Self {
        self.quantity = quantity;
        self
    }
    pub fn with_upgrade(mut self, upgrade: i64) -> Self {
        self.upgrade = upgrade;
        self
    }
    pub fn spawn(&mut self) -> anyhow::Result<()> {
        player_loaded_check()?;

        if self.item.dlc || self.aow.dlc {
            if !self.item.requires_activated_dlc() {
                dlc_version_check()?;
            } else {
                dlc_check()?;
            }
        }

        if self.item.tarnished_pack {
            tarnished_pack_version_check()?;
        }

        self.clamp_values();

        let id = (self.item.id as i64) + self.affinity.id_offset + self.upgrade;
        let max_quantity = self.item.max_storage + self.item.stack_size;
        let is_quantity_adjustable = self.item.stack_size > 1;

        if let Some(event) = self.item.event_id {
            event::set_event(event, true)?;
        }

        itemspawn(
            id,
            self.quantity,
            self.aow.id,
            is_quantity_adjustable,
            max_quantity as i64,
        )
    }
    pub fn clamp_values(&mut self) {
        self.quantity = self.quantity.clamp(1, self.item.stack_size as i64);

        self.upgrade = self.upgrade.clamp(0, self.item.max_upgrade());

        if !self.aow.supports_item(self.item) {
            self.aow = AOW[0];
        }
        if !self.supports_affinity(self.affinity) {
            self.affinity = AFFINITIES[0];
        }
    }

    /// Without an Ash of War the weapon keeps its own skill, with every
    /// affinity that some Ash of War could give it.
    pub fn supports_affinity(&self, affinity: Affinity) -> bool {
        if self.aow.id != AOW[0].id {
            return self.aow.supports_affinity(affinity);
        }
        let ashes = self.item.valid_aows();
        ashes.iter().any(|aow| aow.supports_affinity(affinity))
    }

    pub fn can_quantity(&self) -> bool {
        self.item.stack_size > 1
    }

    pub fn can_upgrade(&self) -> bool {
        self.item.max_upgrade() > 0
    }

    pub fn can_aow(&self) -> bool {
        self.item.weapon_type.is_some() && (self.item.gem_mount_type != Some(0))
    }
}

fn itemspawn(
    item_id: i64,
    quantity: i64,
    aow_id: i64,
    is_quantity_adjustable: bool,
    max_quantity: i64,
) -> anyhow::Result<()> {
    let mut item_struct: [u8; 96] = [0x0; 96];
    write_to_slice::<i32>(&mut item_struct, 0x40, 1)?;
    write_to_slice::<u32>(&mut item_struct, 0x44, item_id)?;
    write_to_slice::<i32>(&mut item_struct, 0x48, quantity)?;
    write_to_slice::<i32>(&mut item_struct, 0x4c, -1)?;
    write_to_slice::<i32>(&mut item_struct, 0x50, aow_id)?;

    let mut fun = ASM.get_function("item_spawn");

    fun.patch::<POINTER>("item_struct", CaveAddr::ItemSpawnStruct);
    fun.patch::<POINTER>("check_quantity_flag", CaveAddr::ShouldCheckQuantity);
    fun.patch::<POINTER>("fn_get_item_quantity", Function::GetPlayerItemQuantityById);
    fun.patch::<POINTER>("max_quantity", CaveAddr::MaxQuantity);
    fun.patch::<POINTER>("map_item_man_impl", BasePointer::MapItemManImpl);
    fun.patch::<POINTER>("output", CaveAddr::ItemSpawnOutput);
    fun.patch::<POINTER>("fn_item_spawn", Function::ItemSpawn);

    write_args(
        CaveAddr::ShouldCheckQuantity,
        &[is_quantity_adjustable as u8],
    )?;
    write_args(CaveAddr::MaxQuantity, &[max_quantity as i32])?;
    write_args(CaveAddr::ItemSpawnStruct, &item_struct)?;

    run_custom_function(fun)
}

pub fn mass_spawn(category: ItemCategory, quantity: i64, upgrade: i64) -> anyhow::Result<()> {
    let items: &'static [Item] = match category {
        ItemCategory::Armor => ARMOR,
        ItemCategory::Arrows => ARROWS,
        ItemCategory::AshesOfWar => ASHES_OF_WAR,
        ItemCategory::BellBearings => BELL_BEARINGS,
        ItemCategory::Consumables => CONSUMABLES,
        ItemCategory::Cookbooks => COOKBOOKS,
        ItemCategory::CraftingMaterials => CRAFTING_MATERIALS,
        ItemCategory::CrystalTears => CRYSTAL_TEARS,
        ItemCategory::Incantations => INCANTATIONS,
        ItemCategory::KeyItems => KEY_ITEMS,
        ItemCategory::PotsAndPerfumes => POTS_AND_PERFUMES,
        ItemCategory::PrattlingPate => PRATTLING_PATE,
        ItemCategory::Sorceries => SORCERIES,
        ItemCategory::SpiritAshes => SPIRIT_ASHES,
        ItemCategory::Talismans => TALISMANS,
        ItemCategory::UpgradeMaterials => UPGRADE_MATERIALS,
        ItemCategory::Weapons => WEAPONS,
    };
    for item in items {
        let mut request = ItemSpawnRequest::new(*item)
            .with_quantity(quantity)
            .with_upgrade(upgrade);

        if let Err(err) = request.spawn()
            && !(err.is::<DlcError>()
                || err.is::<DlcVersionError>()
                || err.is::<TarnishedPackError>())
        {
            return Err(err);
        }
    }
    Ok(())
}

impl Item {
    fn max_upgrade(&self) -> i64 {
        match (self.category, self.upgrade_type) {
            // Smithing Stones, then Somber ones.
            (ItemCategory::Weapons, Some(0)) => 25,
            (ItemCategory::Weapons, Some(1)) | (ItemCategory::SpiritAshes, _) => 10,
            _ => 0,
        }
    }
    pub fn valid_aows(&self) -> Vec<Aow> {
        AOW.iter()
            .copied()
            .filter(|aow| aow.supports_item(*self))
            .collect()
    }
    pub fn requires_activated_dlc(&self) -> bool {
        matches!(
            self.category,
            ItemCategory::BellBearings
                | ItemCategory::Consumables
                | ItemCategory::Cookbooks
                | ItemCategory::CraftingMaterials
                | ItemCategory::CrystalTears
                | ItemCategory::Incantations
                | ItemCategory::KeyItems
                | ItemCategory::PotsAndPerfumes
                | ItemCategory::PrattlingPate
                | ItemCategory::Sorceries
        )
    }
}

impl Aow {
    pub fn valid_affinities(&self) -> Vec<Affinity> {
        AFFINITIES
            .iter()
            .copied()
            .filter(|affinity| self.supports_affinity(*affinity))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weapon_stops_at_the_last_upgrade_it_has() {
        for (name, highest) in [
            ("Uchigatana", 25),
            ("Clawmark Seal", 25),
            ("Moonveil", 10),
            ("Meteorite Staff", 0),
        ] {
            let item = *WEAPONS.iter().find(|item| item.name == name).unwrap();
            let mut request = ItemSpawnRequest::new(item).with_upgrade(99);
            request.clamp_values();
            assert_eq!(request.upgrade, highest, "{name}");
            assert_eq!(request.can_upgrade(), highest > 0, "{name}");
            request.upgrade = -1;
            request.clamp_values();
            assert_eq!(request.upgrade, 0, "{name}");
        }
        let mut ashes = ItemSpawnRequest::new(SPIRIT_ASHES[0]).with_upgrade(99);
        ashes.clamp_values();
        assert_eq!(ashes.upgrade, 10);
    }
}
