use crate::{config, domain::Section};
use anyhow::Result;
use serde::{Deserialize, Serialize};

const FILE: &str = "sidebar.toml";

#[derive(Debug, Clone, Copy)]
pub enum Edit {
    Toggle(Section),
    Move(Section, isize),
    /// Collapse or expand a sidebar group.
    Collapse(Group),
    /// Move a sidebar group up or down.
    MoveGroup(Group, isize),
    /// Collapse the whole sidebar to an icon rail, or expand it again.
    ToggleRail,
}

/// Reorderable, collapsible groups in the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Group {
    Pinned,
    Workspaces,
}
impl Group {
    pub const ALL: [Self; 2] = [Self::Pinned, Self::Workspaces];
    pub fn label(self) -> &'static str {
        match self {
            Self::Pinned => "Pinned",
            Self::Workspaces => "Workspaces",
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Sidebar {
    pins: Vec<Section>,
    groups: Vec<Group>,
    collapsed: Vec<Group>,
    /// The sidebar is collapsed to icons only.
    rail: bool,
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
            groups: Group::ALL.into(),
            collapsed: Vec::new(),
            rail: false,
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
        let mut groups = Vec::new();
        for group in sidebar.groups.iter().chain(Group::ALL.iter()) {
            if !groups.contains(group) {
                groups.push(*group);
            }
        }
        sidebar.groups = groups;
        Ok(sidebar)
    }

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub fn is_collapsed(&self, group: Group) -> bool {
        self.collapsed.contains(&group)
    }

    /// Whether the sidebar is collapsed to an icon rail.
    pub fn is_rail(&self) -> bool {
        self.rail
    }

    pub fn pins(&self) -> &[Section] {
        &self.pins
    }

    pub fn contains(&self, section: Section) -> bool {
        self.pins.contains(&section)
    }

    pub fn edit(&mut self, edit: Edit) {
        let sidebar = self;
        match edit {
            Edit::Toggle(section) => {
                if sidebar.contains(section) {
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
                    let item = sidebar.pins.remove(index);
                    sidebar.pins.insert(target, item);
                }
            }
            Edit::Collapse(group) => {
                if sidebar.collapsed.contains(&group) {
                    sidebar.collapsed.retain(|g| *g != group);
                } else {
                    sidebar.collapsed.push(group);
                }
            }
            Edit::ToggleRail => sidebar.rail = !sidebar.rail,
            Edit::MoveGroup(group, by) => {
                if let Some(index) = sidebar.groups.iter().position(|g| *g == group)
                    && let Some(target) = index.checked_add_signed(by)
                    && target < sidebar.groups.len()
                {
                    let item = sidebar.groups.remove(index);
                    sidebar.groups.insert(target, item);
                }
            }
        }
    }

    pub fn save(&self) -> Result<()> {
        config::save(FILE, self)
    }
}
