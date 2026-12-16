//! Game menus and the merchant ranges exposed by SilkySouls.
use veyveytool_game::unit_command;

unit_command!(AttunementMenu { crate::script::talk(28, &[10000, 10099]) });
unit_command!(UpgradeWeaponMenu { crate::script::talk(24, &[0]) });
unit_command!(UpgradeArmorMenu { crate::script::talk(24, &[10]) });

#[derive(Debug, Clone, Copy)]
pub struct Shop {
    pub name: &'static str,
    pub start: i32,
    pub end: i32,
}

impl Shop {
    pub fn open(&self) -> anyhow::Result<()> {
        open_shop(self.start, self.end)
    }
}

pub fn open_shop(start: i32, end: i32) -> anyhow::Result<()> {
    anyhow::ensure!(start >= 0 && end >= start, "invalid shop range");
    crate::script::talk(22, &[start, end])
}

pub static SHOPS: &[Shop] = &[
    Shop {
        name: "Male Undead Merchant",
        start: 0x44c,
        end: 0x4af,
    },
    Shop {
        name: "Female Undead Merchant",
        start: 0x4b0,
        end: 0x513,
    },
    Shop {
        name: "Zena",
        start: 0x5dc,
        end: 0x63f,
    },
    Shop {
        name: "Patches",
        start: 0x640,
        end: 0x6a3,
    },
    Shop {
        name: "Shiva",
        start: 0x6a4,
        end: 0x707,
    },
    Shop {
        name: "Griggs",
        start: 0x7d0,
        end: 0x7e3,
    },
    Shop {
        name: "Dusk",
        start: 0x898,
        end: 0x8fb,
    },
    Shop {
        name: "Ingward",
        start: 0x960,
        end: 0x9c3,
    },
    Shop {
        name: "Laurentius",
        start: 0xbb8,
        end: 0xc1b,
    },
    Shop {
        name: "Eingyi",
        start: 0xc80,
        end: 0xc89,
    },
    Shop {
        name: "Quelana",
        start: 0xd48,
        end: 0xdab,
    },
    Shop {
        name: "Reah",
        start: 0x1068,
        end: 0x10cb,
    },
    Shop {
        name: "Petrus",
        start: 0xfa0,
        end: 0x1003,
    },
    Shop {
        name: "Oswald",
        start: 0x1130,
        end: 0x1193,
    },
    Shop {
        name: "Logan",
        start: 0x1388,
        end: 0x13eb,
    },
    Shop {
        name: "Crestfallen Merchant",
        start: 0x14b4,
        end: 0x15df,
    },
    Shop {
        name: "Chester",
        start: 0x1900,
        end: 0x1963,
    },
    Shop {
        name: "Elizabeth",
        start: 0x1964,
        end: 0x19c7,
    },
    Shop {
        name: "Gough",
        start: 0x19c8,
        end: 0x1a2b,
    },
];
