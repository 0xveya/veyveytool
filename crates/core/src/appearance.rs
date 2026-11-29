use crate::config;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Appearance {
    #[default]
    Rose,
    Amber,
    Ice,
}

#[derive(Default, Deserialize, Serialize)]
struct Settings {
    appearance: Appearance,
}

impl Appearance {
    pub const ALL: [Self; 3] = [Self::Rose, Self::Amber, Self::Ice];

    pub fn label(self) -> &'static str {
        match self {
            Self::Rose => "Rose",
            Self::Amber => "Amber",
            Self::Ice => "Ice",
        }
    }

    pub fn load() -> anyhow::Result<Self> {
        Ok(config::load::<Settings>("appearance.toml")?.appearance)
    }

    pub fn save(self) -> anyhow::Result<()> {
        config::save("appearance.toml", &Settings { appearance: self })
    }

    pub fn accent(self) -> u32 {
        match self {
            Self::Rose => 0xf69ac0,
            Self::Amber => 0xf6c785,
            Self::Ice => 0x9ccef8,
        }
    }
}
