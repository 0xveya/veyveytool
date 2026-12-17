//! Portable workspace state, navigation, drafts and pane arrangements.
use crate::{
    catalog,
    domain::{Section, Tab},
    layout::{Layout, Saved},
    library::{self, Library},
    route::game_id,
};
use serde::{Deserialize, Serialize};
use veyveytool_games::{Command, Game};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Context {
    pub game: Game,
    pub section: Section,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Location {
    pub tab: Tab,
    pub context: Context,
}
impl Location {
    pub fn label(self) -> String {
        format!(
            "{} · {}",
            if self.tab == Tab::Practice {
                self.context.section.label()
            } else {
                self.tab.label()
            },
            self.context.game
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum TargetPanel {
    Overview,
    Poise,
    Activity,
    Resistances,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ControlPane {
    Empty,
    Modifiers,
    Actions,
    Stats,
    Tools,
    Target(TargetPanel),
    /// The player's active special effects.
    Effects,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum BrowserPane {
    Empty,
    List,
    Detail,
    /// Elden Ring loadouts (Items) or grace presets (Travel).
    Presets,
}
/// The two halves of the Map feature; both also work in custom workspaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum MapPane {
    Canvas,
    Detail,
}
/// Panes of the boss/enemy inspector.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum InspectorPane {
    Enemies,
    Ai,
    Animations,
    Notes,
    /// The enemy's model posed by the selected animation.
    Model,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CameraPane {
    Controls,
    Paths,
    Bindings,
    /// Transport, value tracks and the curve editor.
    Timeline,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum Pane {
    Camera(CameraPane),
    Control(ControlPane),
    Browser(BrowserPane),
    Map(MapPane),
    Inspector(InspectorPane),
}
impl Pane {
    pub fn label(self) -> &'static str {
        match self {
            Self::Control(ControlPane::Modifiers) => "Modifiers",
            Self::Control(ControlPane::Actions) => "Actions and values",
            Self::Control(ControlPane::Stats) => "Stats",
            Self::Control(ControlPane::Tools) => "Menus and shops",
            Self::Control(ControlPane::Effects) => "Active effects",
            Self::Control(ControlPane::Target(TargetPanel::Overview)) => "Target health",
            Self::Control(ControlPane::Target(TargetPanel::Poise)) => "Poise tracker",
            Self::Control(ControlPane::Target(TargetPanel::Activity)) => "Target activity",
            Self::Control(ControlPane::Target(TargetPanel::Resistances)) => "Resistances",
            Self::Browser(BrowserPane::List) => "List",
            Self::Browser(BrowserPane::Detail) => "Details",
            Self::Browser(BrowserPane::Presets) => "Presets",
            Self::Camera(CameraPane::Controls) => "Camera",
            Self::Camera(CameraPane::Paths) => "Keyframes",
            Self::Camera(CameraPane::Bindings) => "Bindings",
            Self::Camera(CameraPane::Timeline) => "Timeline",
            Self::Map(MapPane::Canvas) => "Map",
            Self::Map(MapPane::Detail) => "Location",
            Self::Inspector(InspectorPane::Enemies) => "Bosses and enemies",
            Self::Inspector(InspectorPane::Ai) => "Boss behavior",
            Self::Inspector(InspectorPane::Animations) => "Attack timeline",
            Self::Inspector(InspectorPane::Notes) => "Strategy notes",
            Self::Inspector(InspectorPane::Model) => "3D model",
            _ => "Detached",
        }
    }
}

pub struct Feature {
    pub context: Context,
    pub filter: String,
    pub library: Library,
    pub entries: Vec<library::Entry>,
    pub categories: Vec<String>,
    pub matched: Vec<usize>,
    pub selected: Option<usize>,
    pub category: Option<String>,
    pub inputs: Vec<String>,
    pub quantity: String,
    pub upgrade: String,
    pub modifier: Option<usize>,
    pub affinity: Option<usize>,
    pub show_event_log: bool,
    pub event_id: String,
    pub layout: Option<Layout<Pane>>,
    pub focused: Option<Pane>,
    pub focused_field: Option<usize>,
}
impl Feature {
    pub fn new(context: Context) -> Self {
        let library = if context.section == Section::Items {
            Library::Items
        } else {
            Library::Checkpoints
        };
        let entries = if matches!(context.section, Section::Travel | Section::Items) {
            library::entries(context.game, library)
        } else {
            Vec::new()
        };
        let mut state = Self {
            context,
            filter: String::new(),
            library,
            entries,
            categories: Vec::new(),
            matched: Vec::new(),
            selected: None,
            category: None,
            inputs: vec![String::new(); catalog::controls(context.game, context.section).len()],
            quantity: String::new(),
            upgrade: String::new(),
            modifier: None,
            affinity: None,
            show_event_log: false,
            event_id: String::new(),
            layout: None,
            focused: None,
            focused_field: None,
        };
        state.refresh_categories();
        state.refilter();
        state.layout = Some(state.default_layout());
        state
    }
    pub fn refilter(&mut self) {
        let query = self.filter.to_lowercase();
        self.matched = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                query
                    .split_whitespace()
                    .all(|word| entry.search.contains(word))
                    && self
                        .category
                        .as_ref()
                        .is_none_or(|category| entry.detail == *category)
            })
            .map(|(index, _)| index)
            .collect();
        if self
            .selected
            .is_some_and(|index| !self.matched.contains(&index))
        {
            self.selected = None;
        }
    }
    pub fn set_library(&mut self, library: Library) {
        self.library = library;
        self.entries = library::entries(self.context.game, library);
        self.filter.clear();
        self.category = None;
        self.selected = None;
        self.modifier = None;
        self.affinity = None;
        self.refresh_categories();
        self.refilter();
    }
    /// Reveal a palette result together with its matching list row.
    pub fn reveal(&mut self, library: Library, index: usize) {
        self.set_library(library);
        if let Some(entry) = self.entries.get(index) {
            self.filter = entry.name.clone();
            self.refilter();
            self.selected = Some(index);
        }
    }
    fn refresh_categories(&mut self) {
        self.categories = self
            .entries
            .iter()
            .map(|e| e.detail.clone())
            .filter(|s| !s.is_empty())
            .collect();
        self.categories.sort();
        self.categories.dedup();
    }
    pub fn default_layout(&self) -> Layout<Pane> {
        use ControlPane::*;
        let pane = |value| Layout::Pane { value };
        if self.context.section == Section::Camera {
            return Layout::Split {
                horizontal: true,
                ratio: 0.58,
                a: Box::new(Layout::Split {
                    horizontal: false,
                    ratio: 0.32,
                    a: Box::new(pane(Pane::Camera(CameraPane::Controls))),
                    b: Box::new(Layout::Split {
                        horizontal: false,
                        ratio: 0.58,
                        a: Box::new(pane(Pane::Camera(CameraPane::Paths))),
                        b: Box::new(pane(Pane::Camera(CameraPane::Bindings))),
                    }),
                }),
                b: Box::new(pane(Pane::Camera(CameraPane::Timeline))),
            };
        }
        if self.context.section == Section::Inspector {
            return Layout::Split {
                horizontal: false,
                ratio: 0.2,
                a: Box::new(pane(Pane::Inspector(InspectorPane::Enemies))),
                b: Box::new(Layout::Split {
                    horizontal: true,
                    ratio: 0.58,
                    a: Box::new(pane(Pane::Inspector(InspectorPane::Ai))),
                    b: Box::new(Layout::Split {
                        horizontal: false,
                        ratio: 0.34,
                        a: Box::new(pane(Pane::Inspector(InspectorPane::Model))),
                        b: Box::new(Layout::Split {
                            horizontal: false,
                            ratio: 0.62,
                            a: Box::new(pane(Pane::Inspector(InspectorPane::Animations))),
                            b: Box::new(pane(Pane::Inspector(InspectorPane::Notes))),
                        }),
                    }),
                }),
            };
        }
        if self.context.section == Section::Map {
            return Layout::Split {
                horizontal: false,
                ratio: 0.7,
                a: Box::new(pane(Pane::Map(MapPane::Canvas))),
                b: Box::new(pane(Pane::Map(MapPane::Detail))),
            };
        }
        if matches!(self.context.section, Section::Travel | Section::Items) {
            let detail = pane(Pane::Browser(BrowserPane::Detail));
            return Layout::Split {
                horizontal: false,
                ratio: 0.6,
                a: Box::new(pane(Pane::Browser(BrowserPane::List))),
                b: Box::new(if self.context.game == Game::EldenRing {
                    Layout::Split {
                        horizontal: true,
                        ratio: 0.55,
                        a: Box::new(detail),
                        b: Box::new(pane(Pane::Browser(BrowserPane::Presets))),
                    }
                } else {
                    detail
                }),
            };
        }
        let controls = catalog::controls(self.context.game, self.context.section);
        let mut panes = Vec::new();
        if controls.iter().any(|c| matches!(c, Command::Toggle(_))) {
            panes.push(Pane::Control(Modifiers));
        }
        if controls.iter().any(|c| matches!(c, Command::Stat(_))) {
            panes.push(Pane::Control(Stats));
        }
        if controls
            .iter()
            .any(|c| !matches!(c, Command::Toggle(_) | Command::Stat(_)))
        {
            panes.push(Pane::Control(Actions));
        }
        if self.context.section == Section::Utility && self.context.game != Game::Bloodborne {
            panes.push(Pane::Control(Tools));
        }
        if self.context.section == Section::Player && self.context.game == Game::EldenRing {
            panes.push(Pane::Control(Effects));
        }
        if panes.is_empty() {
            panes.push(Pane::Control(Actions));
        }
        fn arrange(panes: &[Pane], horizontal: bool) -> Layout<Pane> {
            if panes.len() == 1 {
                Layout::Pane { value: panes[0] }
            } else {
                Layout::Split {
                    horizontal,
                    ratio: 1.0 / panes.len() as f32,
                    a: Box::new(Layout::Pane { value: panes[0] }),
                    b: Box::new(arrange(&panes[1..], horizontal)),
                }
            }
        }
        let controls = arrange(&panes, false);
        if self.context.section == Section::Target {
            Layout::Split {
                horizontal: false,
                ratio: 0.34,
                a: Box::new(arrange(
                    &if matches!(self.context.game, Game::DarkSouls1 | Game::EldenRing) {
                        vec![
                            TargetPanel::Overview,
                            TargetPanel::Poise,
                            TargetPanel::Resistances,
                            TargetPanel::Activity,
                        ]
                    } else {
                        vec![
                            TargetPanel::Overview,
                            TargetPanel::Poise,
                            TargetPanel::Activity,
                        ]
                    }
                    .into_iter()
                    .map(|p| Pane::Control(Target(p)))
                    .collect::<Vec<_>>(),
                    true,
                )),
                b: Box::new(controls),
            }
        } else {
            controls
        }
    }
    /// Restore this feature's last layout from `saved`, else the default.
    pub fn load_layout(&mut self, saved: &SavedLayouts) {
        self.load_layout_with_detached(saved, &[]);
    }
    pub fn load_layout_with_detached(&mut self, saved: &SavedLayouts, detached: &[Pane]) {
        let mut default = Some(self.default_layout());
        for pane in detached {
            default = default.and_then(|layout| layout.without(*pane));
        }
        let Some(default) = default else {
            self.layout = None;
            return;
        };
        let expected = default.values();
        self.layout = if matches!(self.context.section, Section::Travel | Section::Items) {
            let expected: Vec<_> = expected
                .iter()
                .filter_map(|pane| match pane {
                    Pane::Browser(p) => Some(*p),
                    _ => None,
                })
                .collect();
            saved
                .browser
                .find(&self.layout_key(), &expected)
                .map(|l| map_layout(l, Pane::Browser))
        } else {
            let expected: Vec<_> = expected
                .into_iter()
                .filter_map(|p| match p {
                    Pane::Control(p) => Some(p),
                    _ => None,
                })
                .collect();
            saved
                .control
                .find(&self.layout_key(), &expected)
                .map(|l| map_layout(l, Pane::Control))
        }
        .or(Some(default));
    }
    /// The key of this feature's saved layout.
    fn layout_key(&self) -> String {
        let game = game_id(self.context.game);
        match self.context.section {
            Section::Items => format!("{game}-items"),
            Section::Travel => format!("{game}-travel"),
            section => format!("{game}-{}", section.label()),
        }
    }
    /// Record this feature's layout in `saved` (the caller stores it).
    pub fn save_layout(&self, saved: &mut SavedLayouts) {
        let Some(layout) = self.layout.clone() else {
            return;
        };
        if matches!(self.context.section, Section::Travel | Section::Items) {
            saved.browser.set(
                self.layout_key(),
                map_layout(layout, |p| match p {
                    Pane::Browser(p) => p,
                    _ => BrowserPane::Empty,
                }),
            );
        } else {
            saved.control.set(
                self.layout_key(),
                map_layout(layout, |p| match p {
                    Pane::Control(p) => p,
                    _ => ControlPane::Empty,
                }),
            );
        }
    }
    pub fn move_pane(
        &mut self,
        source: Pane,
        target: Pane,
        horizontal: bool,
        before: bool,
    ) -> bool {
        if source == target {
            return false;
        }
        let Some(layout) = self.layout.clone() else {
            return false;
        };
        if !layout.values().contains(&source) || !layout.values().contains(&target) {
            return false;
        }
        let Some(mut layout) = layout.without(source) else {
            return false;
        };
        if !layout.split(target, source, horizontal, before) {
            return false;
        }
        self.layout = Some(layout);
        true
    }
}
pub fn map_layout<A, B>(layout: Layout<A>, map: impl Fn(A) -> B + Copy) -> Layout<B> {
    match layout {
        Layout::Pane { value } => Layout::Pane { value: map(value) },
        Layout::Split {
            horizontal,
            ratio,
            a,
            b,
        } => Layout::Split {
            horizontal,
            ratio,
            a: Box::new(map_layout(*a, map)),
            b: Box::new(map_layout(*b, map)),
        },
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Stop {
    pub location: Location,
    pub focused_field: Option<usize>,
}
impl Stop {
    pub fn label(self) -> String {
        if self.location.tab == Tab::Practice
            && let Some(command) = self.focused_field.and_then(|index| {
                catalog::controls(self.location.context.game, self.location.context.section)
                    .get(index)
            })
        {
            return format!("{command} · {}", self.location.context.game);
        }
        self.location.label()
    }
}

pub struct Workspace {
    pub location: Location,
    pub features: Vec<Feature>,
    pub history: Vec<Stop>,
    pub cursor: usize,
    pub settings_return: Option<Location>,
}
impl Workspace {
    pub fn new(tab: Tab, game: Game, section: Section) -> Self {
        let context = Context { game, section };
        let location = Location { tab, context };
        Self {
            location,
            features: vec![Feature::new(context)],
            history: vec![Stop {
                location,
                focused_field: None,
            }],
            cursor: 0,
            settings_return: None,
        }
    }
    pub fn feature(&self) -> &Feature {
        self.features
            .iter()
            .find(|f| f.context == self.location.context)
            .expect("current feature exists")
    }
    pub fn feature_mut(&mut self) -> &mut Feature {
        self.features
            .iter_mut()
            .find(|f| f.context == self.location.context)
            .expect("current feature exists")
    }
    pub fn ensure(&mut self, context: Context) -> &mut Feature {
        if !self.features.iter().any(|f| f.context == context) {
            self.features.push(Feature::new(context));
        }
        self.features
            .iter_mut()
            .find(|f| f.context == context)
            .expect("feature inserted")
    }
    pub fn open(&mut self, location: Location) {
        if let Some(stop) = self.history.get_mut(self.cursor) {
            stop.focused_field = self
                .features
                .iter()
                .find(|f| f.context == self.location.context)
                .and_then(|f| f.focused_field);
        }
        if location.tab == Tab::Settings && self.location.tab != Tab::Settings {
            self.settings_return = Some(self.location);
        }
        self.ensure(location.context);
        self.location = location;
        if self.history.get(self.cursor).map(|stop| stop.location) != Some(location) {
            self.history.truncate(self.cursor + 1);
            self.history.push(Stop {
                location,
                focused_field: None,
            });
            if self.history.len() > 128 {
                self.history.remove(0);
            }
            self.cursor = self.history.len() - 1;
        }
    }
    pub fn step(&mut self, backwards: bool) -> bool {
        let next = if backwards {
            self.cursor.checked_sub(1)
        } else {
            self.cursor
                .checked_add(1)
                .filter(|i| *i < self.history.len())
        };
        if let Some(next) = next {
            self.cursor = next;
            self.location = self.history[next].location;
            self.feature_mut().focused_field = self.history[next].focused_field;
            true
        } else {
            false
        }
    }
}

/// Native-window placement without toolkit-specific window handles.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct WindowConfig {
    pub windows: Vec<WindowRecord>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct WindowRecord {
    pub game: String,
    pub section: Section,
    pub pane: Pane,
    pub width: f32,
    pub height: f32,
    pub position: Option<[f32; 2]>,
}
impl WindowRecord {
    pub fn context(&self) -> Option<Context> {
        let game = crate::game::GAMES
            .into_iter()
            .find(|game| game_id(*game) == self.game)?;
        self.section.available(game).then_some(Context {
            game,
            section: self.section,
        })
    }
    pub fn size(&self) -> [f32; 2] {
        [
            if self.width.is_finite() {
                self.width.clamp(280., 4096.)
            } else {
                480.
            },
            if self.height.is_finite() {
                self.height.clamp(220., 2160.)
            } else {
                420.
            },
        ]
    }
}
impl Feature {
    pub fn detach(&mut self, pane: Pane) -> bool {
        let Some(layout) = self.layout.take() else {
            return false;
        };
        let found = layout.values().contains(&pane);
        self.layout = if found {
            layout.without(pane)
        } else {
            Some(layout)
        };
        found
    }
    pub fn dock(&mut self, pane: Pane) {
        if let Some(layout) = &mut self.layout {
            let panes = layout.values();
            if !panes.contains(&pane) {
                layout.split(panes[0], pane, false, false);
            }
        } else {
            self.layout = Some(Layout::Pane { value: pane });
        }
    }
}

/// The last pane layout of every feature, in `data.sqlite` (earlier versions
/// wrote `browser-layouts.toml` and `pane-layouts.toml`). Loaded once at
/// startup; saves run in the background.
#[derive(Clone, Default, Serialize)]
pub struct SavedLayouts {
    browser: Saved<BrowserPane>,
    control: Saved<ControlPane>,
}

impl SavedLayouts {
    pub fn load() -> anyhow::Result<Self> {
        Self::load_from(veyveytool_storage::global()?)
    }

    pub fn load_from(storage: &veyveytool_storage::Storage) -> anyhow::Result<Self> {
        Ok(Self {
            browser: storage.load_list(&veyveytool_storage::BROWSER_LAYOUTS)?,
            control: storage.load_list(&veyveytool_storage::PANE_LAYOUTS)?,
        })
    }

    /// Blocks on the database; call it off the UI thread.
    pub fn save(&self) -> anyhow::Result<()> {
        self.save_to(veyveytool_storage::global()?)
    }

    pub fn save_to(&self, storage: &veyveytool_storage::Storage) -> anyhow::Result<()> {
        storage.save_list(&veyveytool_storage::BROWSER_LAYOUTS, &self.browser)?;
        storage.save_list(&veyveytool_storage::PANE_LAYOUTS, &self.control)
    }
}
