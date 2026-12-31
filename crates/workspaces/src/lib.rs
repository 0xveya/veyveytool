//! Toolkit-independent building blocks for pane workspaces:
//!
//! - [`layout`]: a serializable split tree of panes with move/split helpers.
//! - [`share`]: compact `vey1-<kind>-<payload>` codes for pasting in chat.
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

/// Ids from here on are given by the application, for workspaces it has from
/// elsewhere.
pub const GIVEN: u64 = 1 << 48;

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

/// A free-form canvas of panes (Excalidraw-style): every pane has a position
/// and size in canvas units; the view pans and zooms over it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(serialize = "S: Serialize", deserialize = "S: Deserialize<'de>"))]
pub struct Canvas<S> {
    #[serde(default)]
    pub enabled: bool,
    /// Zoom factor; 1.0 shows panes at their natural size.
    #[serde(default = "one")]
    pub zoom: f32,
    /// Column widths of the earlier column-strip canvas; used to place panes
    /// that have no frame yet, so old canvases keep their arrangement.
    #[serde(default = "Vec::new")]
    pub widths: Vec<Column<S>>,
    /// Where each pane sits, in unzoomed canvas units.
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    pub frames: Vec<Frame<S>>,
}

/// A pane's rectangle on the canvas, in unzoomed units.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame<S> {
    pub slot: S,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl<S> Frame<S> {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2., self.y + self.h / 2.)
    }
    /// Overlaps the rectangle from `(x0, y0)` to `(x1, y1)` (any corner order).
    pub fn intersects(&self, (x0, y0): (f32, f32), (x1, y1): (f32, f32)) -> bool {
        let (left, right) = (x0.min(x1), x0.max(x1));
        let (top, bottom) = (y0.min(y1), y0.max(y1));
        self.x < right && self.right() > left && self.y < bottom && self.bottom() > top
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }
    /// How far `other` is in direction `(dx, dy)`, for finding the nearest one,
    /// or nothing if it isn't that way. Frames that lie past this one's edge
    /// come before those that only reach further, and frames straight ahead
    /// before closer ones off to the side.
    pub fn towards<T>(&self, other: &Frame<T>, (dx, dy): (f32, f32)) -> Option<(bool, f32)> {
        let (from, to) = (self.center(), other.center());
        let (vx, vy) = (to.0 - from.0, to.1 - from.1);
        let along = vx * dx + vy * dy;
        if along <= 1. {
            return None;
        }
        let apart = ((self.w + other.w) * dx.abs() + (self.h + other.h) * dy.abs()) / 2.;
        let across = (vx * dy - vy * dx).abs();
        Some((along < apart, along + across * 2.))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Column<S> {
    pub slot: S,
    pub width: f32,
}

fn canvas_off<S>(canvas: &Canvas<S>) -> bool {
    !canvas.enabled && canvas.widths.is_empty() && canvas.frames.is_empty()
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
            frames: Vec::new(),
        }
    }
}

impl<S: PartialEq + Copy> Canvas<S> {
    pub const MIN_ZOOM: f32 = 0.1;
    pub const MAX_ZOOM: f32 = 2.;
    pub const DEFAULT_WIDTH: f32 = 520.;
    pub const DEFAULT_HEIGHT: f32 = 760.;
    pub const MIN_WIDTH: f32 = 160.;
    pub const MIN_HEIGHT: f32 = 72.;
    /// Space between panes placed automatically.
    pub const GAP: f32 = 24.;

    /// The frame of every slot in `slots`, in order. Stored frames are kept;
    /// slots without one are placed in a row to the right of everything else
    /// (with the earlier strip's column widths), so a canvas from the column
    /// strip keeps its order.
    pub fn frames_for(&self, slots: &[S]) -> Vec<Frame<S>> {
        let mut right = self
            .frames
            .iter()
            .filter(|f| slots.contains(&f.slot))
            .map(|f| f.right() + Self::GAP)
            .fold(0f32, f32::max);
        slots
            .iter()
            .map(|slot| match self.frames.iter().find(|f| f.slot == *slot) {
                Some(frame) => *frame,
                None => {
                    let frame = Frame {
                        slot: *slot,
                        x: right,
                        y: 0.,
                        w: self.width(*slot),
                        h: Self::DEFAULT_HEIGHT,
                    };
                    right = frame.right() + Self::GAP;
                    frame
                }
            })
            .collect()
    }

    /// Store `frame` (size clamped), replacing the slot's earlier one.
    pub fn set_frame(&mut self, mut frame: Frame<S>) {
        frame.w = frame.w.clamp(Self::MIN_WIDTH, 4000.);
        frame.h = frame.h.clamp(Self::MIN_HEIGHT, 4000.);
        if !(frame.x.is_finite() && frame.y.is_finite()) {
            return;
        }
        match self.frames.iter_mut().find(|f| f.slot == frame.slot) {
            Some(stored) => *stored = frame,
            None => self.frames.push(frame),
        }
    }

    /// A canvas somebody else made, with every number in its range.
    fn checked(self, slots: &[S]) -> Self {
        let mut canvas = Self {
            enabled: self.enabled,
            ..Self::default()
        };
        canvas.set_zoom(self.zoom);
        for frame in self.frames {
            if slots.contains(&frame.slot) {
                canvas.set_frame(frame);
            }
        }
        canvas
    }

    /// Forget frames of slots no longer in `slots`.
    pub fn retain(&mut self, slots: &[S]) {
        self.frames.retain(|f| slots.contains(&f.slot));
    }

    pub fn width(&self, slot: S) -> f32 {
        self.widths
            .iter()
            .find(|c| c.slot == slot)
            .map_or(Self::DEFAULT_WIDTH, |c| c.width)
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(Self::MIN_ZOOM, Self::MAX_ZOOM);
    }
}

impl<S> CustomWorkspace<S> {
    /// Whether it's from elsewhere and called like `own`, for the same game.
    fn stands_in_for(&self, own: &Self) -> bool {
        self.id >= GIVEN && own.id < GIVEN && self.name == own.name && self.game == own.game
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
    /// Left out by versions that only shared tiles.
    #[serde(default, skip_serializing_if = "canvas_off")]
    canvas: Canvas<S>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(serialize = "S: Serialize", deserialize = "S: Deserialize<'de>"))]
pub struct Workspaces<S> {
    #[serde(default = "Vec::new")]
    pub entries: Vec<CustomWorkspace<S>>,
    #[serde(default)]
    next_id: u64,
    /// Those that one from elsewhere stands in for, with the place they had.
    #[serde(skip, default = "Vec::new")]
    covered: Vec<(usize, CustomWorkspace<S>)>,
}

impl<S> Default for Workspaces<S> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            next_id: 0,
            covered: Vec::new(),
        }
    }
}

impl<S: Copy + PartialEq + Serialize + DeserializeOwned> Workspaces<S> {
    /// A workspace, or the one that stands in for it.
    pub fn get(&self, id: u64) -> Option<&CustomWorkspace<S>> {
        let id = self.shown(id);
        self.entries.iter().find(|w| w.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut CustomWorkspace<S>> {
        let id = self.shown(id);
        self.entries.iter_mut().find(|w| w.id == id)
    }

    fn shown(&self, id: u64) -> u64 {
        let mut covered = self.covered.iter();
        let covered = covered.find(|(_, covered)| covered.id == id);
        let instead = covered.and_then(|(_, covered)| {
            let mut entries = self.entries.iter();
            entries.find(|entry| entry.stands_in_for(covered))
        });
        instead.map_or(id, |entry| entry.id)
    }

    /// Puts those aside that have the name and the game of one from elsewhere,
    /// which `take` lets have something of them.
    pub fn cover(&mut self, take: impl Fn(&mut CustomWorkspace<S>, &CustomWorkspace<S>)) {
        self.uncover(|_, _| {});
        let (given, own): (Vec<_>, Vec<_>) =
            (std::mem::take(&mut self.entries).into_iter().enumerate())
                .partition(|(_, entry)| entry.id >= GIVEN);
        let (covered, own): (Vec<_>, Vec<_>) = own
            .into_iter()
            .partition(|(_, own)| given.iter().any(|(_, entry)| entry.stands_in_for(own)));
        let mut entries: Vec<_> = own.into_iter().chain(given).collect();
        entries.sort_by_key(|(at, _)| *at);
        self.entries = entries.into_iter().map(|(_, entry)| entry).collect();
        for (_, covered) in &covered {
            if let Some(entry) = self.get_mut_for(covered) {
                take(entry, covered);
            }
        }
        self.covered = covered;
    }

    /// Puts them back, after `give` could change them to what became of the one
    /// that stood in. That one stays.
    pub fn uncover(&mut self, mut give: impl FnMut(&CustomWorkspace<S>, &mut CustomWorkspace<S>)) {
        for (at, mut covered) in std::mem::take(&mut self.covered) {
            if let Some(entry) = self.get_mut_for(&covered) {
                give(entry, &mut covered);
            }
            self.entries.insert(at.min(self.entries.len()), covered);
        }
    }

    fn get_mut_for(&mut self, covered: &CustomWorkspace<S>) -> Option<&mut CustomWorkspace<S>> {
        let mut entries = self.entries.iter_mut();
        entries.find(|entry| entry.stands_in_for(covered))
    }

    fn next(&mut self) -> u64 {
        let covered = self.covered.iter().map(|(_, w)| w);
        let ids = self.entries.iter().chain(covered).map(|w| w.id);
        let highest = ids.filter(|id| *id < GIVEN).max().unwrap_or(0);
        self.next_id = self.next_id.max(highest) + 1;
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
                canvas: workspace.canvas.clone(),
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
        ensure!(
            shared.notes.chars().count() <= 100_000,
            "Workspace notes are too long"
        );
        ensure!(
            shared.tags.len() <= 64 && shared.games.len() <= 16,
            "The workspace has too many tags or games"
        );
        let mut layout = shared.layout;
        if let Some(layout) = &mut layout {
            layout.validate()?;
            layout.normalize();
        }
        let slots = layout.as_ref().map(Layout::values).unwrap_or_default();
        let canvas = shared.canvas.checked(&slots);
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
            canvas,
        });
        Ok(id)
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn up_goes_to_the_pane_above_and_not_to_one_beside() {
        let frame = |slot, x, y, w, h| Frame { slot, x, y, w, h };
        let saves = frame("saves", 1800., 820., 520., 560.);
        let others = [
            frame("map", 1800., 60., 1080., 720.),
            frame("player", 2360., 820., 520., 360.),
            frame("notes", 1100., 760., 620., 560.),
        ];
        let nearest = |way| {
            others
                .iter()
                .filter_map(|other| Some((saves.towards(other, way)?, other.slot)))
                .min_by(|a, b| a.0.partial_cmp(&b.0).expect("finite"))
                .map(|(_, slot)| slot)
        };
        assert_eq!(nearest((0., -1.)), Some("map"));
        assert_eq!(nearest((1., 0.)), Some("player"));
        assert_eq!(nearest((-1., 0.)), Some("notes"));
        assert_eq!(nearest((0., 1.)), None);
    }

    #[test]
    fn a_shared_canvas_keeps_its_arrangement() {
        let mut mine = Workspaces::<u8>::default();
        let id = mine.create(None);
        mine.add(id, 1);
        mine.add(id, 2);
        let frame = |slot, x| Frame {
            slot,
            x,
            y: 40.,
            w: 600.,
            h: 500.,
        };
        let canvas = &mut mine.get_mut(id).unwrap().canvas;
        canvas.enabled = true;
        canvas.zoom = 90.;
        canvas.frames = vec![frame(1, 0.), frame(2, 900.), frame(7, 0.)];
        let mut friend = Workspaces::default();
        let copy = friend.import(&mine.export(id).unwrap()).unwrap();
        let canvas = &friend.get(copy).unwrap().canvas;
        assert!(canvas.enabled);
        assert_eq!(canvas.zoom, Canvas::<u8>::MAX_ZOOM);
        // The third belongs to no pane.
        assert_eq!(canvas.frames, [frame(1, 0.), frame(2, 900.)]);
    }

    #[test]
    fn one_from_elsewhere_stands_in_for_one_of_its_name() {
        let mut all = Workspaces::<u8>::default();
        let ids = ["Main", "Other", "Main"].map(|name| {
            let id = all.create(None);
            all.get_mut(id).unwrap().name = name.into();
            id
        });
        all.get_mut(ids[2]).unwrap().game = Some("another".into());
        let mut given = all.get(ids[0]).unwrap().clone();
        given.id = GIVEN + 1;
        all.get_mut(ids[0]).unwrap().notes = "Mine".into();
        all.entries.push(given);
        let shown = |all: &Workspaces<u8>| all.entries.iter().map(|w| w.id).collect::<Vec<_>>();
        for _ in 0..2 {
            all.cover(|entry, covered| entry.notes.clone_from(&covered.notes));
            assert_eq!(shown(&all), [ids[1], ids[2], GIVEN + 1]);
        }
        let main = all.get_mut(ids[0]).unwrap();
        assert_eq!((main.id, main.notes.as_str()), (GIVEN + 1, "Mine"));
        main.notes = "New".into();
        assert!(all.create(None) > ids[2]);
        all.uncover(|entry, covered| covered.notes.clone_from(&entry.notes));
        assert_eq!(shown(&all)[..3], ids);
        assert_eq!(all.get(ids[0]).unwrap().notes, "New");
    }

    #[test]
    fn strip_canvas_becomes_frames_in_order() {
        let mut canvas = Canvas::<u8> {
            enabled: true,
            ..Canvas::default()
        };
        canvas.widths.push(Column {
            slot: 2,
            width: 300.,
        });
        let frames = canvas.frames_for(&[1, 2, 3]);
        let xs: Vec<f32> = frames.iter().map(|f| f.x).collect();
        assert_eq!(xs, [0., 544., 868.]);
        assert_eq!(frames[1].w, 300.);
        // A moved pane keeps its frame; new panes go to the right of all.
        canvas.set_frame(Frame {
            slot: 3,
            x: -500.,
            y: 900.,
            w: 100.,
            h: 100.,
        });
        let frames = canvas.frames_for(&[1, 2, 3, 4]);
        assert_eq!((frames[2].x, frames[2].w, frames[2].h), (-500., 160., 100.));
        assert_eq!(frames[3].x, 868.);
        canvas.set_frame(frames[0]);
        let frames = canvas.frames_for(&[1, 4]);
        assert_eq!(frames[1].x, 544.);
        assert!(frames[0].intersects((10., 10.), (-5., -5.)));
        assert!(!frames[0].intersects((600., 0.), (700., 10.)));
        canvas.retain(&[1]);
        assert_eq!(canvas.frames.len(), 1);
    }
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
