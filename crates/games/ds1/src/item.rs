use {
    crate::{mem, offsets::Offset, player},
    veyveytool_memory::sys::{self, call::Arg},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum ItemCategory {
    Weapon = 0,
    Armor = 0x1000_0000,
    Ring = 0x2000_0000,
    Goods = 0x4000_0000,
}

#[derive(Debug, Clone, Copy)]
pub struct ItemSpawnRequest {
    pub category: ItemCategory,
    pub id: u32,
    pub quantity: u32,
}

/// Spawns an item through the game's inventory routine and displays its acquisition dialog.
pub fn item_spawn(request: ItemSpawnRequest) -> anyhow::Result<()> {
    mem::ensure_game()?;
    player::pointer()?;
    anyhow::ensure!(
        (1..=999).contains(&request.quantity),
        "item quantity must be between 1 and 999"
    );
    let game_data = mem::non_null(sys::read_pointer(Offset::GameDataMan.get()?))?;
    let dialog = mem::non_null(sys::read_pointer(Offset::ItemDialogManager.get()?))?;
    mem::with_cave(|cave| {
        // Eight arguments need a Win64 thunk with
        // four stack arguments, shadow space, and 16-byte stack alignment.
        let mut code = vec![0x48, 0x83, 0xec, 0x48, 0x48, 0xb9];
        code.extend_from_slice(&(game_data.address + 0xf90).to_le_bytes());
        code.push(0xba);
        code.extend_from_slice(&(request.category as u32).to_le_bytes());
        code.extend_from_slice(&[0x41, 0xb8]);
        code.extend_from_slice(&request.id.to_le_bytes());
        code.extend_from_slice(&[0x41, 0xb9]);
        code.extend_from_slice(&request.quantity.to_le_bytes());
        for (offset, value) in [(0x20, 1), (0x28, 1), (0x30, 0), (0x38, 1)] {
            code.extend_from_slice(&[0x48, 0xc7, 0x44, 0x24, offset, value, 0, 0, 0]);
        }
        code.extend_from_slice(&[0x48, 0xb8]);
        code.extend_from_slice(&Offset::ItemGet.get()?.address.to_le_bytes());
        code.extend_from_slice(&[0xff, 0xd0, 0x48, 0x83, 0xc4, 0x48, 0xc3]);
        mem::run_code(cave, &code)
    })?;
    mem::call(
        Offset::ItemDialog.get()?,
        &[
            Arg::Ptr(dialog),
            Arg::U32(request.category as u32),
            Arg::U32(request.id),
            Arg::U32(request.quantity),
        ],
    )
}

impl ItemSpawnRequest {
    pub fn spawn(self) -> anyhow::Result<()> {
        item_spawn(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Infusion {
    Normal = 0,
    Crystal = 100,
    Lightning = 200,
    Raw = 300,
    Magic = 400,
    Enchanted = 500,
    Divine = 600,
    Occult = 700,
    Fire = 800,
    Chaos = 900,
}

impl Infusion {
    const ALL: [Self; 10] = [
        Self::Normal,
        Self::Crystal,
        Self::Lightning,
        Self::Raw,
        Self::Magic,
        Self::Enchanted,
        Self::Divine,
        Self::Occult,
        Self::Fire,
        Self::Chaos,
    ];
}

/// The name of an equipped weapon with its infusion and upgrade, like
/// `Chaos Uchigatana +5`. `None` for bare hands and ids that aren't weapons.
pub fn weapon_name(id: u32) -> Option<String> {
    use crate::resources::{ITEMS, ItemGroup, UpgradeType};
    // Every upgrade of a Pyromancy Flame takes 100, so it goes on past 1000.
    const PYROMANCY_FLAME: std::ops::Range<u32> = 1_330_000..1_332_000;
    let base = if PYROMANCY_FLAME.contains(&id) {
        PYROMANCY_FLAME.start
    } else {
        id - id % 1000
    };
    let item = (ITEMS.iter()).find(|item| item.id == base && item.group == ItemGroup::Weapons)?;
    let (infusion, upgrade) = match item.upgrade_type {
        UpgradeType::PyromancyFlame | UpgradeType::PyromancyAscended => {
            (Infusion::Normal, (id - base) / 100)
        }
        _ => (Infusion::ALL[(id % 1000 / 100) as usize], id % 100),
    };
    let mut name = item.name.to_owned();
    if infusion != Infusion::Normal {
        name = format!("{infusion:?} {name}");
    }
    if upgrade > 0 {
        name += &format!(" +{upgrade}");
    }
    Some(name)
}

impl crate::resources::Item {
    /// Builds a validated request using the catalog's stack and upgrade limits.
    pub fn spawn_request(
        &self,
        quantity: u32,
        upgrade: u32,
        infusion: Infusion,
    ) -> anyhow::Result<ItemSpawnRequest> {
        use crate::resources::UpgradeType;
        anyhow::ensure!(
            (1..=self.stack_size).contains(&quantity),
            "quantity exceeds the item's stack size"
        );
        let max_upgrade = match self.upgrade_type {
            UpgradeType::None => 0,
            UpgradeType::Special => 5,
            UpgradeType::Armor => 10,
            UpgradeType::PyromancyFlame => 15,
            UpgradeType::PyromancyAscended => 5,
            UpgradeType::Infusable | UpgradeType::InfusableLimited => {
                anyhow::ensure!(
                    !(self.upgrade_type == UpgradeType::InfusableLimited
                        && matches!(
                            infusion,
                            Infusion::Raw
                                | Infusion::Enchanted
                                | Infusion::Occult
                                | Infusion::Chaos
                        )),
                    "this item does not support the selected infusion"
                );
                match infusion {
                    Infusion::Normal => 15,
                    Infusion::Magic | Infusion::Divine | Infusion::Fire => 10,
                    _ => 5,
                }
            }
        };
        if !matches!(
            self.upgrade_type,
            UpgradeType::Infusable | UpgradeType::InfusableLimited
        ) {
            anyhow::ensure!(infusion == Infusion::Normal, "this item cannot be infused");
        }
        anyhow::ensure!(
            upgrade <= max_upgrade,
            "upgrade exceeds the item's limit of {max_upgrade}"
        );
        let upgrade_id = match self.upgrade_type {
            UpgradeType::PyromancyFlame | UpgradeType::PyromancyAscended => upgrade * 100,
            _ => upgrade,
        };
        Ok(ItemSpawnRequest {
            category: self.category,
            id: self.id + upgrade_id + infusion as u32,
            quantity,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::weapon_name;
    use crate::resources::{ITEMS, ItemGroup};

    #[test]
    fn equipped_weapons_have_their_infusion_and_upgrade() {
        let id = |name: &str| {
            let item = ITEMS.iter().find(|item| item.name == name).unwrap();
            assert_eq!(item.group, ItemGroup::Weapons);
            item.id
        };
        for (id, name) in [
            (id("Uchigatana"), "Uchigatana"),
            (id("Uchigatana") + 15, "Uchigatana +15"),
            (id("Uchigatana") + 905, "Chaos Uchigatana +5"),
            (id("Pyromancy Flame") + 900, "Pyromancy Flame +9"),
            (id("Pyromancy Flame") + 1000, "Pyromancy Flame +10"),
            (id("Pyromancy Flame") + 1500, "Pyromancy Flame +15"),
            (
                id("Pyromancy Flame (Ascended)") + 500,
                "Pyromancy Flame (Ascended) +5",
            ),
        ] {
            assert_eq!(weapon_name(id).as_deref(), Some(name));
        }
        // Bare hands, an empty slot, and an item that isn't a weapon.
        for id in [900_000, u32::MAX, 0] {
            assert_eq!(weapon_name(id), None);
        }
    }

    #[test]
    fn every_weapon_is_found_by_its_id() {
        for item in ITEMS.iter().filter(|item| item.group == ItemGroup::Weapons) {
            assert_eq!(weapon_name(item.id).as_deref(), Some(item.name));
        }
    }
}
