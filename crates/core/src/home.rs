//! Which screen Home is.
use crate::config;
use serde::{Deserialize, Serialize};

pub(crate) const FILE: &str = "home.toml";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Screen {
    /// A run to pick, with everything set up for it.
    #[default]
    Runs,
}

impl Screen {
    pub const ALL: [Self; 1] = [Self::Runs];

    pub fn label(self) -> &'static str {
        match self {
            Self::Runs => "Runs",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Home {
    pub screen: Screen,
    /// Setting up a run loads the save of its split.
    pub loads_save: bool,
}

impl Default for Home {
    fn default() -> Self {
        Self {
            screen: Screen::default(),
            loads_save: true,
        }
    }
}

impl Home {
    pub fn load() -> anyhow::Result<Self> {
        config::load(FILE)
    }

    pub fn save(&self) -> anyhow::Result<()> {
        config::save(FILE, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_file_keeps_the_defaults_for_the_rest() {
        let home: Home = toml::from_str("screen = \"runs\"").unwrap();
        assert_eq!(home.screen, Screen::Runs);
        assert!(home.loads_save);
        let again: Home = toml::from_str(&toml::to_string(&home).unwrap()).unwrap();
        assert_eq!(again, home);
    }
}
