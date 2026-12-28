//! Which screen Home is.
use crate::config;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(crate) const FILE: &str = "home.toml";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Screen {
    /// A run to pick, with everything set up for it.
    #[default]
    Runs,
    /// A workspace.
    Workspace,
}

impl Screen {
    pub const ALL: [Self; 2] = [Self::Runs, Self::Workspace];

    pub fn label(self) -> &'static str {
        match self {
            Self::Runs => "Runs",
            Self::Workspace => "Workspace",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Home {
    pub screen: Screen,
    /// Setting up a run loads the save of its split.
    pub loads_save: bool,
    /// The workspaces that are Home, by the id of the game.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workspaces: BTreeMap<String, u64>,
}

impl Default for Home {
    fn default() -> Self {
        Self {
            screen: Screen::default(),
            loads_save: true,
            workspaces: BTreeMap::new(),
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
        let mut home: Home = toml::from_str("screen = \"workspace\"").unwrap();
        assert_eq!(home.screen, Screen::Workspace);
        assert!(home.loads_save);
        home.workspaces.insert("er".into(), 3);
        let again: Home = toml::from_str(&toml::to_string(&home).unwrap()).unwrap();
        assert_eq!(again, home);
    }
}
