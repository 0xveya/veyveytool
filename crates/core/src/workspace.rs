//! Portable workspace state, navigation, drafts and pane arrangements.
use crate::{
    catalog,
    domain::{Section, Tab},
    layout::{Layout, Saved},
    library::{self, Library},
    route::game_id,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use veyveytool_games::{Command, Game};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema)]
pub enum TargetPanel {
    Overview,
    Poise,
    Activity,
    Resistances,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema)]
pub enum ControlPane {
    Empty,
    Modifiers,
    Actions,
    Stats,
    Tools,
    Target(TargetPanel),
    /// The player's active special effects.
    Effects,
    /// What is typed in: health, souls, speed...
    Values,
    /// The event log.
    Log,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema)]
pub enum BrowserPane {
    Empty,
    List,
    Detail,
    /// Elden Ring loadouts (Items) or grace presets (Travel).
    Presets,
    /// Positions with a name (Travel).
    Positions,
}
/// The two halves of the Map feature; both also work in custom workspaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema)]
pub enum MapPane {
    Canvas,
    Detail,
}
/// Panes of the boss/enemy inspector.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema)]
pub enum InspectorPane {
    Enemies,
    Ai,
    Animations,
    Notes,
    /// The enemy's model posed by the selected animation.
    Model,
}
/// Panes of the recorded boss fights.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema)]
pub enum FightsPane {
    /// Every fight against the boss.
    Attempts,
    /// What the boss can do, or one fight from start to end.
    Attacks,
    /// One of the attacks.
    Details,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema)]
pub enum CameraPane {
    Controls,
    Paths,
    Bindings,
    /// Transport, value tracks and the curve editor.
    Timeline,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema)]
pub enum Pane {
    Camera(CameraPane),
    Control(ControlPane),
    Browser(BrowserPane),
    Map(MapPane),
    Inspector(InspectorPane),
    Fights(FightsPane),
}
impl Pane {
    pub fn label(self) -> &'static str {
        match self {
            Self::Control(ControlPane::Modifiers) => "Modifiers",
            Self::Control(ControlPane::Actions) => "Actions",
            Self::Control(ControlPane::Values) => "Values",
            Self::Control(ControlPane::Log) => "Event log",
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
            Self::Browser(BrowserPane::Positions) => "Positions",
            Self::Camera(CameraPane::Controls) => "Camera",
            Self::Camera(CameraPane::Paths) => "Keyframes",
            Self::Camera(CameraPane::Bindings) => "Bindings",
            Self::Camera(CameraPane::Timeline) => "Timeline",
            Self::Map(MapPane::Canvas) => "Map",
            Self::Map(MapPane::Detail) => "Location",
            Self::Inspector(InspectorPane::Enemies) => "Bosses and enemies",
            Self::Inspector(InspectorPane::Ai) => "Fight",
            Self::Inspector(InspectorPane::Animations) => "Attack",
            Self::Inspector(InspectorPane::Notes) => "Notes",
            Self::Inspector(InspectorPane::Model) => "3D model",
            Self::Fights(FightsPane::Attempts) => "Attempts",
            Self::Fights(FightsPane::Attacks) => "Attacks",
            Self::Fights(FightsPane::Details) => "Details",
            _ => "Detached",
        }
    }
}

/// One line of a feature's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListRow {
    /// The heading of a category, with how many entries are in it.
    Category {
        name: String,
        count: usize,
        is_folded: bool,
    },
    Entry(usize),
}

pub struct Feature {
    pub context: Context,
    pub filter: String,
    pub library: Library,
    pub entries: Vec<library::Entry>,
    pub categories: Vec<String>,
    /// The entries in sight, in the order they are listed.
    pub matched: Vec<usize>,
    /// How many match, also in folded categories.
    pub found: usize,
    /// The list as it's shown.
    pub rows: Vec<ListRow>,
    /// Categories with only their heading. A search looks into them.
    folded: BTreeSet<String>,
    pub selected: Option<usize>,
    pub category: Option<String>,
    pub inputs: Vec<String>,
    pub quantity: String,
    pub upgrade: String,
    pub modifier: Option<usize>,
    pub affinity: Option<usize>,
    pub event_id: String,
    pub layout: Option<Layout<Pane>>,
    /// The layout each pane was taken from, to put it back like that.
    taken: Vec<(Pane, Layout<Pane>)>,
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
            found: 0,
            rows: Vec::new(),
            folded: BTreeSet::new(),
            selected: None,
            category: None,
            inputs: vec![String::new(); catalog::controls(context.game, context.section).len()],
            quantity: String::new(),
            upgrade: String::new(),
            modifier: None,
            affinity: None,
            event_id: String::new(),
            layout: None,
            taken: Vec::new(),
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
        let found: Vec<usize> = self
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
        // There's always one to act on, as long as something matches.
        if (self.selected).is_none_or(|index| !found.contains(&index)) {
            self.select(found.first().copied());
        }
        self.found = found.len();
        self.list(&found);
    }

    /// Whether the list has headings: only if several entries share one.
    pub fn is_grouped(&self) -> bool {
        let count = self.categories.len();
        self.category.is_none() && count > 1 && count * 2 <= self.entries.len()
    }

    /// Whether headings can be folded now.
    pub fn can_fold(&self) -> bool {
        self.is_grouped() && self.filter.trim().is_empty()
    }

    pub fn is_all_folded(&self) -> bool {
        let is_open =
            |row: &ListRow| matches!(row, ListRow::Category { is_folded, .. } if !is_folded);
        !self.rows.iter().any(is_open)
    }

    /// Folds this category or shows what's in it again.
    pub fn fold(&mut self, name: &str) {
        if !self.folded.remove(name) {
            self.folded.insert(name.to_owned());
        }
        self.refilter();
    }

    pub fn fold_all(&mut self, is_folded: bool) {
        self.folded.clear();
        if is_folded {
            let names = self.entries.iter().map(|entry| entry.detail.clone());
            self.folded.extend(names);
        }
        self.refilter();
    }

    fn list(&mut self, found: &[usize]) {
        self.rows.clear();
        if !self.is_grouped() {
            self.matched = found.to_vec();
            self.rows.extend(found.iter().copied().map(ListRow::Entry));
            return;
        }
        // In the order their first entries come in.
        let mut groups: Vec<(&str, Vec<usize>)> = Vec::new();
        for index in found {
            let name = self.entries[*index].detail.as_str();
            match groups.iter_mut().find(|(known, _)| *known == name) {
                Some((_, all)) => all.push(*index),
                None => groups.push((name, vec![*index])),
            }
        }
        let can_fold = self.can_fold();
        self.matched.clear();
        for (name, all) in groups {
            let is_folded = can_fold && self.folded.contains(name);
            self.rows.push(ListRow::Category {
                name: name.to_owned(),
                count: all.len(),
                is_folded,
            });
            if !is_folded {
                self.rows.extend(all.iter().copied().map(ListRow::Entry));
                self.matched.extend(all);
            }
        }
    }
    /// Selects an entry, with none of what was chosen for another.
    pub fn select(&mut self, index: Option<usize>) {
        if self.selected != index {
            self.modifier = None;
            self.affinity = None;
        }
        self.selected = index;
    }
    pub fn set_library(&mut self, library: Library) {
        self.library = library;
        self.entries = library::entries(self.context.game, library);
        self.filter.clear();
        self.category = None;
        self.folded.clear();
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
            self.select(Some(index));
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
            // The controls have the most in them, so they are full height.
            return Layout::Split {
                horizontal: false,
                ratio: 0.32,
                a: Box::new(pane(Pane::Camera(CameraPane::Controls))),
                b: Box::new(Layout::Split {
                    horizontal: true,
                    ratio: 0.58,
                    a: Box::new(Layout::Split {
                        horizontal: false,
                        ratio: 0.58,
                        a: Box::new(pane(Pane::Camera(CameraPane::Paths))),
                        b: Box::new(pane(Pane::Camera(CameraPane::Bindings))),
                    }),
                    b: Box::new(pane(Pane::Camera(CameraPane::Timeline))),
                }),
            };
        }
        if self.context.section == Section::Inspector {
            return Layout::Split {
                horizontal: false,
                ratio: 0.72,
                a: Box::new(pane(Pane::Inspector(InspectorPane::Ai))),
                b: Box::new(Layout::Split {
                    horizontal: true,
                    ratio: 0.34,
                    a: Box::new(pane(Pane::Inspector(InspectorPane::Model))),
                    b: Box::new(Layout::Split {
                        horizontal: true,
                        ratio: 0.78,
                        a: Box::new(pane(Pane::Inspector(InspectorPane::Animations))),
                        b: Box::new(pane(Pane::Inspector(InspectorPane::Notes))),
                    }),
                }),
            };
        }
        if self.context.section == Section::Fights {
            return Layout::Split {
                horizontal: true,
                ratio: 0.27,
                a: Box::new(pane(Pane::Fights(FightsPane::Attempts))),
                b: Box::new(Layout::Split {
                    horizontal: false,
                    ratio: 0.415,
                    a: Box::new(pane(Pane::Fights(FightsPane::Attacks))),
                    b: Box::new(pane(Pane::Fights(FightsPane::Details))),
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
            use crate::library::presets::{Kind, Shelf};
            let positions = Shelf {
                game: self.context.game,
                kind: Kind::Positions,
            };
            let has_positions = self.context.section == Section::Travel && positions.exists();
            let below = [
                Some(BrowserPane::Detail),
                Shelf::of(self.context).map(|_| BrowserPane::Presets),
                has_positions.then_some(BrowserPane::Positions),
            ];
            // Side by side, all as wide but the details.
            let below = below.into_iter().flatten().map(Pane::Browser).rev();
            let below = below.map(pane).reduce(|beside, one| Layout::Split {
                horizontal: true,
                ratio: if matches!(beside, Layout::Split { .. }) {
                    0.3
                } else {
                    0.55
                },
                a: Box::new(one),
                b: Box::new(beside),
            });
            let list = pane(Pane::Browser(BrowserPane::List));
            return match below {
                Some(below) => Layout::Split {
                    horizontal: false,
                    ratio: 0.6,
                    a: Box::new(list),
                    b: Box::new(below),
                },
                None => list,
            };
        }
        self.control_layout()
            .unwrap_or(pane(Pane::Control(Actions)))
    }

    /// Buttons above switches, with what has a value beside them. The target's
    /// own panes come before all of them.
    fn control_layout(&self) -> Option<Layout<Pane>> {
        use ControlPane::*;
        let Context { game, section } = self.context;
        let controls = catalog::controls(game, section);
        let has = |kind: fn(&Command) -> bool| controls.iter().any(kind);
        let has_values =
            has(|c| !matches!(c, Command::Toggle(_) | Command::Stat(_) | Command::Unit(_)));
        let events = section == Section::Events;
        // The switches and buttons of one boss stay together.
        let main = stack([
            (!events && has(|c| matches!(c, Command::Unit(_)))).then_some((Actions, 1.)),
            (has(|c| matches!(c, Command::Toggle(_)))
                || events && has(|c| matches!(c, Command::Unit(_))))
            .then_some((Modifiers, 6.)),
        ]);
        let beside = stack([
            has(|c| matches!(c, Command::Stat(_))).then_some((Stats, 3.)),
            (has_values || events && game == Game::DarkSouls1).then_some((Values, 2.)),
            (section == Section::Utility && game != Game::Bloodborne).then_some((Tools, 2.)),
            has(|c| c.key() == Some("remove-effect")).then_some((Effects, 1.)),
            events.then_some((Log, 3.)),
            (section == Section::Target).then_some((Target(TargetPanel::Activity), 2.)),
        ]);
        let share = if section == Section::Target {
            0.62
        } else {
            0.7
        };
        let controls = beside_each_other(main, beside, share);
        if section != Section::Target {
            return controls;
        }
        let resistances = game != Game::Bloodborne;
        let target = stack([
            Some((Target(TargetPanel::Overview), 1.)),
            Some((Target(TargetPanel::Poise), 1.)),
            resistances.then_some((Target(TargetPanel::Resistances), 1.)),
        ]);
        beside_each_other(target, controls, 0.3)
    }

    /// The default layout without some of its panes, if any are left.
    pub fn default_without(&self, panes: &[Pane]) -> Option<Layout<Pane>> {
        (panes.iter()).try_fold(self.default_layout(), |layout, pane| layout.without(*pane))
    }

    /// Restore this feature's last layout from `saved`, else the default,
    /// `without` the panes that are hidden or in windows of their own.
    pub fn load_layout(&mut self, saved: &SavedLayouts, without: &[Pane]) {
        let Some(default) = self.default_without(without) else {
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
        } else if self.has_own_panes() {
            saved.feature.find(&self.layout_key(), &expected)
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
    /// Whether the page is made of panes of its own instead of the controls or
    /// a list with details.
    fn has_own_panes(&self) -> bool {
        matches!(
            self.context.section,
            Section::Map | Section::Camera | Section::Inspector | Section::Fights
        )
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
        } else if self.has_own_panes() {
            saved.feature.set(self.layout_key(), layout);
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
/// Panes below each other, with heights in proportion to the numbers.
fn stack<const N: usize>(panes: [Option<(ControlPane, f32)>; N]) -> Option<Layout<Pane>> {
    let mut stacked: Option<(Layout<Pane>, f32)> = None;
    for (pane, height) in panes.into_iter().rev().flatten() {
        let value = Layout::Pane {
            value: Pane::Control(pane),
        };
        stacked = Some(match stacked {
            None => (value, height),
            Some((below, rest)) => (
                Layout::Split {
                    horizontal: true,
                    ratio: height / (height + rest),
                    a: Box::new(value),
                    b: Box::new(below),
                },
                height + rest,
            ),
        });
    }
    stacked.map(|(layout, _)| layout)
}

fn beside_each_other(
    left: Option<Layout<Pane>>,
    right: Option<Layout<Pane>>,
    ratio: f32,
) -> Option<Layout<Pane>> {
    match (left, right) {
        (Some(a), Some(b)) => Some(Layout::Split {
            horizontal: false,
            ratio,
            a: Box::new(a),
            b: Box::new(b),
        }),
        (left, right) => left.or(right),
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
    /// A pane's window may be as small as a header and one line.
    pub const LEAST: [f32; 2] = [160., 64.];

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
                self.width.clamp(Self::LEAST[0], 4096.)
            } else {
                480.
            },
            if self.height.is_finite() {
                self.height.clamp(Self::LEAST[1], 2160.)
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
            self.taken.retain(|(taken, _)| *taken != pane);
            self.taken.push((pane, layout.clone()));
            layout.without(pane)
        } else {
            Some(layout)
        };
        found
    }
    /// Puts a pane back to where it was, or to its usual place.
    pub fn dock(&mut self, pane: Pane) {
        let taken = (self.taken.iter().position(|(taken, _)| *taken == pane))
            .map(|index| self.taken.remove(index).1);
        let usual = self.default_layout();
        if let Some(layout) = &mut self.layout {
            let panes = layout.values();
            let back = taken.is_some_and(|taken| layout.put_back(pane, &taken))
                || layout.put_back(pane, &usual);
            if !back && !panes.contains(&pane) {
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
    /// Pages with panes of their own.
    feature: Saved<Pane>,
}

impl SavedLayouts {
    pub fn load() -> anyhow::Result<Self> {
        Self::load_from(veyveytool_storage::global()?)
    }

    pub fn load_from(storage: &veyveytool_storage::Storage) -> anyhow::Result<Self> {
        Ok(Self {
            browser: storage.load_list(&veyveytool_storage::BROWSER_LAYOUTS)?,
            control: storage.load_list(&veyveytool_storage::PANE_LAYOUTS)?,
            feature: storage.load_list(&veyveytool_storage::FEATURE_LAYOUTS)?,
        })
    }

    /// Blocks on the database; call it off the UI thread.
    pub fn save(&self) -> anyhow::Result<()> {
        self.save_to(veyveytool_storage::global()?)
    }

    pub fn save_to(&self, storage: &veyveytool_storage::Storage) -> anyhow::Result<()> {
        storage.save_list(&veyveytool_storage::BROWSER_LAYOUTS, &self.browser)?;
        storage.save_list(&veyveytool_storage::PANE_LAYOUTS, &self.control)?;
        storage.save_list(&veyveytool_storage::FEATURE_LAYOUTS, &self.feature)
    }
}
