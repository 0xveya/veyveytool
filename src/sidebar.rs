use crate::{app::Tab, config};
use anyhow::Result;
use clap::ValueEnum;
use serde::{Deserialize, Serialize};

const FILE: &str = "sidebar.toml";

#[derive(Debug, Clone, Copy)]
pub enum Edit {
    Move(Tab, isize),
    Toggle(Tab),
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Sidebar {
    order: Vec<Tab>,
    hidden: Vec<Tab>,
}

impl Sidebar {
    pub fn load() -> Result<Self> {
        let mut sidebar: Self = config::load(FILE)?;
        let mut tabs = Vec::new();
        for &tab in sidebar.order.iter().chain(Tab::value_variants()) {
            if !tabs.contains(&tab) {
                tabs.push(tab);
            }
        }
        sidebar.order = tabs;
        Ok(sidebar)
    }

    pub fn tabs(&self) -> &[Tab] {
        if self.order.is_empty() {
            Tab::value_variants()
        } else {
            &self.order
        }
    }

    pub fn visible(&self, tab: Tab) -> bool {
        tab == Tab::Home || !self.hidden.contains(&tab)
    }

    pub fn edit(&self, edit: Edit) -> Result<Self> {
        let mut sidebar = self.clone();
        sidebar.order = self.tabs().to_vec();
        match edit {
            Edit::Move(tab, direction) => {
                if let Some(index) = sidebar.order.iter().position(|item| *item == tab)
                    && let Some(target) = index.checked_add_signed(direction)
                    && target < sidebar.order.len()
                {
                    sidebar.order.swap(index, target);
                }
            }
            Edit::Toggle(tab) if tab != Tab::Home => {
                if self.visible(tab) {
                    sidebar.hidden.push(tab);
                } else {
                    sidebar.hidden.retain(|item| *item != tab);
                }
            }
            Edit::Toggle(_) => {}
        }
        config::save(FILE, &sidebar)?;
        Ok(sidebar)
    }
}
