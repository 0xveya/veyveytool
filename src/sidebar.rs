use crate::{config, practice::Section};
use anyhow::Result;
use serde::{Deserialize, Serialize};

const FILE: &str = "sidebar.toml";

#[derive(Debug, Clone, Copy)]
pub enum Edit {
    Toggle(Section),
    Move(Section, isize),
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Sidebar {
    pins: Vec<Section>,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self {
            pins: [
                Section::Player,
                Section::Target,
                Section::Travel,
                Section::Items,
                Section::Events,
                Section::Utility,
            ]
            .into(),
        }
    }
}

impl Sidebar {
    pub fn load() -> Result<Self> {
        let mut sidebar: Self = config::load(FILE)?;
        let mut pins = Vec::new();
        for pin in sidebar.pins {
            if !pins.contains(&pin) {
                pins.push(pin);
            }
        }
        sidebar.pins = pins;
        Ok(sidebar)
    }

    pub fn pins(&self) -> &[Section] {
        &self.pins
    }

    pub fn contains(&self, section: Section) -> bool {
        self.pins.contains(&section)
    }

    pub fn edited(&self, edit: Edit) -> Result<Self> {
        let mut sidebar = self.clone();
        match edit {
            Edit::Toggle(section) => {
                if self.contains(section) {
                    sidebar.pins.retain(|item| *item != section);
                } else {
                    sidebar.pins.push(section);
                }
            }
            Edit::Move(section, by) => {
                if let Some(index) = sidebar.pins.iter().position(|item| *item == section)
                    && let Some(target) = index.checked_add_signed(by)
                    && target < sidebar.pins.len()
                {
                    sidebar.pins.swap(index, target);
                }
            }
        }
        config::save(FILE, &sidebar)?;
        Ok(sidebar)
    }
}
