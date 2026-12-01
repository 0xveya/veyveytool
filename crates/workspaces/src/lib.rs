//! Toolkit-independent building blocks for pane workspaces:
//!
//! - [`layout`]: a serializable split tree of panes with move/split helpers.
//! - [`share`]: compact `vey1:<kind>:<payload>` codes for pasting in chat.
//! - [`Workspaces`]: user-built workspaces over any pane type `S`, with a
//!   name, icon, notes, a game and run for grouping, and share codes.
//!
//! The crate knows nothing about games or rendering; an application supplies
//! its own slot type and decides where the data is stored.

pub mod layout;
pub mod scope;
pub mod share;

use anyhow::{Result, anyhow, ensure};
use layout::Layout;
pub use scope::Scope;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

const KIND: &str = "workspace";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(serialize = "S: Serialize", deserialize = "S: Deserialize<'de>"))]
pub struct CustomWorkspace<S> {
    pub id: u64,
    pub name: String,
    /// Built-in icon name, used when no image is set.
    #[serde(default)]
    pub glyph: Option<String>,
    /// Local image file used as the icon (not included in share codes).
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default = "none")]
    pub layout: Option<Layout<S>>,
    /// Game (or other top-level scope) the workspace belongs to; `None` = all.
    #[serde(default)]
    pub game: Option<String>,
    /// Run or category it is grouped under, e.g. "Any% Glitchless".
    #[serde(default)]
    pub run: String,
    /// Category within the run, e.g. "All Bosses".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Further games for multi-game runs, after `game`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub games: Vec<String>,
    /// Reserved for the future run/save subsystem (see [`Scope`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_id: Option<String>,
    /// How panes are arranged: tiled splits or a scrollable, zoomable canvas.
    #[serde(default, skip_serializing_if = "canvas_off")]
    pub canvas: Canvas<S>,
}

/// A niri-style strip of pane columns that scrolls sideways and zooms.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(serialize = "S: Serialize", deserialize = "S: Deserialize<'de>"))]
pub struct Canvas<S> {
    #[serde(default)]
    pub enabled: bool,
    /// Zoom factor; 1.0 shows panes at their natural size.
    #[serde(default = "one")]
    pub zoom: f32,
    /// Custom column widths in unzoomed pixels; other columns use the default.
    #[serde(default = "Vec::new")]
    pub widths: Vec<Column<S>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Column<S> {
    pub slot: S,
    pub width: f32,
}

fn canvas_off<S>(canvas: &Canvas<S>) -> bool {
    !canvas.enabled && canvas.widths.is_empty()
}

fn one() -> f32 {
    1.
}

impl<S> Default for Canvas<S> {
    fn default() -> Self {
        Self {
            enabled: false,
            zoom: 1.,
            widths: Vec::new(),
        }
    }
}

impl<S: PartialEq + Copy> Canvas<S> {
    pub const MIN_ZOOM: f32 = 0.25;
    pub const MAX_ZOOM: f32 = 2.;
    pub const DEFAULT_WIDTH: f32 = 520.;

    pub fn width(&self, slot: S) -> f32 {
        self.widths
            .iter()
            .find(|c| c.slot == slot)
            .map_or(Self::DEFAULT_WIDTH, |c| c.width)
    }

    pub fn set_width(&mut self, slot: S, width: f32) {
        let width = width.clamp(240., 2400.);
        match self.widths.iter_mut().find(|c| c.slot == slot) {
            Some(column) => column.width = width,
            None => self.widths.push(Column { slot, width }),
        }
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(Self::MIN_ZOOM, Self::MAX_ZOOM);
    }
}

impl<S: Clone> CustomWorkspace<S> {
    /// The run/category/tag scope, with `game` first for multi-game runs.
    pub fn scope(&self) -> Scope {
        Scope {
            games: self.game.iter().chain(&self.games).cloned().collect(),
            run: self.run.clone(),
            category: self.category.clone(),
            tags: self.tags.clone(),
            run_id: self.run_id.clone(),
            save_id: self.save_id.clone(),
        }
    }
}

fn none<T>() -> Option<T> {
    None
}

#[derive(Serialize, Deserialize)]
#[serde(bound(serialize = "S: Serialize", deserialize = "S: Deserialize<'de>"))]
struct Shared<S> {
    name: String,
    glyph: Option<String>,
    notes: String,
    #[serde(default = "none")]
    layout: Option<Layout<S>>,
    #[serde(default)]
    game: Option<String>,
    #[serde(default)]
    run: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    games: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(serialize = "S: Serialize", deserialize = "S: Deserialize<'de>"))]
pub struct Workspaces<S> {
    #[serde(default = "Vec::new")]
    pub entries: Vec<CustomWorkspace<S>>,
    #[serde(default)]
    next_id: u64,
}

impl<S> Default for Workspaces<S> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            next_id: 0,
        }
    }
}

impl<S: Copy + PartialEq + Serialize + DeserializeOwned> Workspaces<S> {
    pub fn get(&self, id: u64) -> Option<&CustomWorkspace<S>> {
        self.entries.iter().find(|w| w.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut CustomWorkspace<S>> {
        self.entries.iter_mut().find(|w| w.id == id)
    }

    fn next(&mut self) -> u64 {
        self.next_id = self
            .next_id
            .max(self.entries.iter().map(|w| w.id).max().unwrap_or(0))
            + 1;
        self.next_id
    }

    /// Create an empty workspace, optionally scoped to `game`; returns its id.
    pub fn create(&mut self, game: Option<String>) -> u64 {
        let id = self.next();
        self.entries.push(CustomWorkspace {
            id,
            name: format!("Workspace {}", self.entries.len() + 1),
            glyph: Some("dashboard".into()),
            image: None,
            notes: String::new(),
            layout: None,
            game,
            run: String::new(),
            category: String::new(),
            tags: Vec::new(),
            games: Vec::new(),
            run_id: None,
            save_id: None,
            canvas: Canvas::default(),
        });
        id
    }

    pub fn remove(&mut self, id: u64) {
        self.entries.retain(|w| w.id != id);
    }

    /// Add a slot beside the existing panes. Returns false if already present.
    pub fn add(&mut self, id: u64, slot: S) -> bool {
        let Some(workspace) = self.get_mut(id) else {
            return false;
        };
        match &mut workspace.layout {
            None => workspace.layout = Some(Layout::Pane { value: slot }),
            Some(layout) => {
                if layout.values().contains(&slot) {
                    return false;
                }
                let count = layout.values().len() as f32;
                let old = std::mem::replace(layout, Layout::Pane { value: slot });
                *layout = Layout::Split {
                    horizontal: false,
                    ratio: count / (count + 1.),
                    a: Box::new(old),
                    b: Box::new(Layout::Pane { value: slot }),
                };
            }
        }
        true
    }

    pub fn remove_slot(&mut self, id: u64, slot: S) {
        if let Some(workspace) = self.get_mut(id) {
            workspace.layout = workspace.layout.take().and_then(|l| l.without(slot));
        }
    }

    pub fn export(&self, id: u64) -> Result<String> {
        let workspace = self.get(id).ok_or_else(|| anyhow!("Workspace not found"))?;
        share::encode(
            KIND,
            &Shared {
                name: workspace.name.clone(),
                glyph: workspace.glyph.clone(),
                notes: workspace.notes.clone(),
                layout: workspace.layout.clone(),
                game: workspace.game.clone(),
                run: workspace.run.clone(),
                category: workspace.category.clone(),
                tags: workspace.tags.clone(),
                games: workspace.games.clone(),
            },
        )
    }

    /// Add a workspace from a share code; returns its id.
    pub fn import(&mut self, code: &str) -> Result<u64> {
        let shared: Shared<S> = share::decode(KIND, code)?;
        ensure!(
            shared.name.chars().count() <= 60,
            "Workspace name is too long"
        );
        let mut layout = shared.layout;
        if let Some(layout) = &mut layout {
            layout.normalize();
        }
        // Keep imported names distinct from existing workspaces.
        let mut name = shared.name.clone();
        let mut copy = 2;
        while self.entries.iter().any(|w| w.name == name) {
            name = format!("{} ({copy})", shared.name);
            copy += 1;
        }
        let id = self.next();
        self.entries.push(CustomWorkspace {
            id,
            name,
            glyph: shared.glyph,
            image: None,
            notes: shared.notes,
            layout,
            game: shared.game,
            run: shared.run.chars().take(60).collect(),
            category: shared.category.chars().take(60).collect(),
            tags: scope::parse_tags(&shared.tags.join(",")),
            games: shared.games.into_iter().take(8).collect(),
            run_id: None,
            save_id: None,
            canvas: Canvas::default(),
        });
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspaces_add_share_and_round_trip() {
        let mut all: Workspaces<u32> = Workspaces::default();
        let id = all.create(Some("elden-ring".into()));
        assert!(all.add(id, 1));
        assert!(!all.add(id, 1));
        assert!(all.add(id, 2));
        all.get_mut(id).unwrap().notes = "notes".into();
        let mut friend: Workspaces<u32> = Workspaces::default();
        let copy = friend.import(&all.export(id).unwrap()).unwrap();
        let again = friend.import(&all.export(id).unwrap()).unwrap();
        assert_eq!(
            friend.get(again).unwrap().name,
            format!("{} (2)", all.get(id).unwrap().name)
        );
        let shared = friend.get(copy).unwrap();
        assert_eq!(shared.layout.as_ref().unwrap().values(), vec![1, 2]);
        assert_eq!(shared.game.as_deref(), Some("elden-ring"));
        all.remove_slot(id, 1);
        assert_eq!(
            all.get(id).unwrap().layout.as_ref().unwrap().values(),
            vec![2]
        );
        let restored: Workspaces<u32> = toml::from_str(&toml::to_string(&all).unwrap()).unwrap();
        assert_eq!(restored.entries.len(), 1);
    }
}
