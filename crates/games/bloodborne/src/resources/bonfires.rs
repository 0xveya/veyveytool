use std::fmt::Display;

pub enum Headstone {
    Yharnam,
    Frontier,
    Unseen,
    Nightmare,
    HuntersNightmare,
}

impl Display for Headstone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::Yharnam => "Yharnam Headstone",
            Self::Frontier => "Frontier Headstone",
            Self::Unseen => "Unseen Headstone",
            Self::Nightmare => "Nightmare Headstone",
            Self::HuntersNightmare => "Hunter's Nightmare Headstone",
        };
        write!(f, "{s}")
    }
}

pub struct Bonfire {
    pub name: &'static str,
    pub id: u32,
    pub headstone: Option<Headstone>,
}

impl Bonfire {
    pub fn display_headstone(&self) -> String {
        self.headstone
            .as_ref()
            .map(|h| h.to_string())
            .unwrap_or_default()
    }
}

pub const BONFIRES: [Bonfire; 44] = [
    Bonfire {
        name: "Hunter's Dream",
        id: 0x2016a6,
        headstone: None,
    },
    Bonfire {
        name: "1st Floor Sickroom",
        id: 0x24d196,
        headstone: Some(Headstone::Yharnam),
    },
    Bonfire {
        name: "Central Yharnam",
        id: 0x24d197,
        headstone: Some(Headstone::Yharnam),
    },
    Bonfire {
        name: "Great Bridge",
        id: 0x24d198,
        headstone: Some(Headstone::Yharnam),
    },
    Bonfire {
        name: "Tomb of Oedon",
        id: 0x24d199,
        headstone: Some(Headstone::Yharnam),
    },
    Bonfire {
        name: "Cathedral Ward",
        id: 0x24aa86,
        headstone: Some(Headstone::Yharnam),
    },
    Bonfire {
        name: "Grand Cathedral",
        id: 0x24aa87,
        headstone: Some(Headstone::Yharnam),
    },
    Bonfire {
        name: "Upper Cathedral Ward",
        id: 0x24f8a6,
        headstone: Some(Headstone::Yharnam),
    },
    Bonfire {
        name: "Lumenflower Gardens",
        id: 0x24f8a8,
        headstone: Some(Headstone::Yharnam),
    },
    Bonfire {
        name: "Altar of Despair",
        id: 0x24f8a7,
        headstone: Some(Headstone::Yharnam),
    },
    Bonfire {
        name: "Old Yharnam",
        id: 0x2323e6,
        headstone: Some(Headstone::Yharnam),
    },
    Bonfire {
        name: "Church of the Good Chalice",
        id: 0x2323e7,
        headstone: Some(Headstone::Yharnam),
    },
    Bonfire {
        name: "Graveyard of the Darkbeast",
        id: 0x2323e8,
        headstone: Some(Headstone::Yharnam),
    },
    Bonfire {
        name: "Hemwick Charnel Lane",
        id: 0x219d46,
        headstone: Some(Headstone::Frontier),
    },
    Bonfire {
        name: "Witch's Abode",
        id: 0x219d47,
        headstone: Some(Headstone::Frontier),
    },
    Bonfire {
        name: "Forbidden Woods",
        id: 0x293e66,
        headstone: Some(Headstone::Frontier),
    },
    Bonfire {
        name: "Forbidden Grave",
        id: 0x293e67,
        headstone: Some(Headstone::Frontier),
    },
    Bonfire {
        name: "Byrgenwerth",
        id: 0x30df86,
        headstone: Some(Headstone::Frontier),
    },
    Bonfire {
        name: "Moonside Lake",
        id: 0x30df88,
        headstone: Some(Headstone::Frontier),
    },
    Bonfire {
        name: "Yahar'gul, Unseen Village",
        id: 0x2ac506,
        headstone: Some(Headstone::Unseen),
    },
    Bonfire {
        name: "Yahar'gul Chapel",
        id: 0x2ac509,
        headstone: Some(Headstone::Unseen),
    },
    Bonfire {
        name: "Advent Plaza",
        id: 0x2ac507,
        headstone: Some(Headstone::Unseen),
    },
    Bonfire {
        name: "Hypogean Gaol",
        id: 0x2ac508,
        headstone: Some(Headstone::Unseen),
    },
    Bonfire {
        name: "Forsaken Cainhurst Castle",
        id: 0x263126,
        headstone: Some(Headstone::Unseen),
    },
    Bonfire {
        name: "Logarius' Seat",
        id: 0x263128,
        headstone: Some(Headstone::Unseen),
    },
    Bonfire {
        name: "Vileblood Queen's Chamber",
        id: 0x263127,
        headstone: Some(Headstone::Unseen),
    },
    Bonfire {
        name: "Lecture Building",
        id: 0x30df87,
        headstone: Some(Headstone::Nightmare),
    },
    Bonfire {
        name: "Lecture Building 2nd Floor",
        id: 0x30df89,
        headstone: Some(Headstone::Nightmare),
    },
    Bonfire {
        name: "Nightmare Frontier",
        id: 0x326626,
        headstone: Some(Headstone::Nightmare),
    },
    Bonfire {
        name: "Amygdala's Chamber",
        id: 0x326627,
        headstone: Some(Headstone::Nightmare),
    },
    Bonfire {
        name: "Nightmare of Mensis",
        id: 0x27b7c6,
        headstone: Some(Headstone::Nightmare),
    },
    Bonfire {
        name: "Mergo's Loft: Base",
        id: 0x27b7c9,
        headstone: Some(Headstone::Nightmare),
    },
    Bonfire {
        name: "Mergo's Loft: Middle",
        id: 0x27b7c8,
        headstone: Some(Headstone::Nightmare),
    },
    Bonfire {
        name: "Wet Nurse's Lunarium",
        id: 0x27b7c7,
        headstone: Some(Headstone::Nightmare),
    },
    Bonfire {
        name: "Hunter's Nightmare",
        id: 0x33ecc6,
        headstone: Some(Headstone::HuntersNightmare),
    },
    Bonfire {
        name: "Nightmare Church",
        id: 0x33ecc7,
        headstone: Some(Headstone::HuntersNightmare),
    },
    Bonfire {
        name: "Underground Corpse Pile",
        id: 0x33ecc8,
        headstone: Some(Headstone::HuntersNightmare),
    },
    Bonfire {
        name: "Nightmare Grand Cathedral",
        id: 0x33ecc9,
        headstone: Some(Headstone::HuntersNightmare),
    },
    Bonfire {
        name: "Research Hall",
        id: 0x357366,
        headstone: Some(Headstone::HuntersNightmare),
    },
    Bonfire {
        name: "Lumenwood Garden",
        id: 0x357367,
        headstone: Some(Headstone::HuntersNightmare),
    },
    Bonfire {
        name: "Astral Clocktower",
        id: 0x357368,
        headstone: Some(Headstone::HuntersNightmare),
    },
    Bonfire {
        name: "Fishing Hamlet",
        id: 0x36fa06,
        headstone: Some(Headstone::HuntersNightmare),
    },
    Bonfire {
        name: "Lighthouse Hut",
        id: 0x36fa07,
        headstone: Some(Headstone::HuntersNightmare),
    },
    Bonfire {
        name: "Coast",
        id: 0x36fa08,
        headstone: Some(Headstone::HuntersNightmare),
    },
];
