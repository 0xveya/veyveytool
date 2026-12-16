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

pub const BONFIRES: &[Bonfire] =
    &veyveytool_game_macros::table!(Bonfire, "src/resources/bonfires.tsv");
