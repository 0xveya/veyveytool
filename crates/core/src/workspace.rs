//! Portable workspace state, navigation, drafts and pane arrangements.
use crate::{
    catalog, config,
    domain::{Section, Tab},
    layout::{Layout, Saved},
    library::{self, Library},
    route::game_id,
};
use gubtool_bindings::{Command, Game};
use serde::{Deserialize, Serialize};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum TargetPanel {
    Overview,
    Poise,
    Activity,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ControlPane {
    Empty,
    Modifiers,
    Actions,
    Stats,
    Tools,
    Target(TargetPanel),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum BrowserPane {
    Empty,
    List,
    Detail,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum Pane {
    Control(ControlPane),
    Browser(BrowserPane),
}
impl Pane {
    pub fn label(self) -> &'static str {
        match self {
            Self::Control(ControlPane::Modifiers) => "Modifiers",
            Self::Control(ControlPane::Actions) => "Actions and values",
            Self::Control(ControlPane::Stats) => "Stats",
            Self::Control(ControlPane::Tools) => "Menus and shops",
            Self::Control(ControlPane::Target(TargetPanel::Overview)) => "Target health",
            Self::Control(ControlPane::Target(TargetPanel::Poise)) => "Poise tracker",
            Self::Control(ControlPane::Target(TargetPanel::Activity)) => "Target activity",
            Self::Browser(BrowserPane::List) => "List",
            Self::Browser(BrowserPane::Detail) => "Details",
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
        if matches!(self.context.section, Section::Travel | Section::Items) {
            return Layout::Split {
                horizontal: false,
                ratio: 0.6,
                a: Box::new(pane(Pane::Browser(BrowserPane::List))),
                b: Box::new(pane(Pane::Browser(BrowserPane::Detail))),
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
                    &[
                        TargetPanel::Overview,
                        TargetPanel::Poise,
                        TargetPanel::Activity,
                    ]
                    .map(|p| Pane::Control(Target(p))),
                    true,
                )),
                b: Box::new(controls),
            }
        } else {
            controls
        }
    }
    pub fn load_layout(&mut self) -> anyhow::Result<()> {
        let expected = self.default_layout().values();
        self.layout = if matches!(self.context.section, Section::Travel | Section::Items) {
            let saved: Saved<BrowserPane> = config::load("browser-layouts.toml")?;
            saved
                .find(
                    &format!(
                        "{}-{}",
                        game_id(self.context.game),
                        if self.context.section == Section::Items {
                            "items"
                        } else {
                            "travel"
                        }
                    ),
                    &[BrowserPane::List, BrowserPane::Detail],
                )
                .map(|l| map_layout(l, Pane::Browser))
        } else {
            let saved: Saved<ControlPane> = config::load("pane-layouts.toml")?;
            let expected: Vec<_> = expected
                .into_iter()
                .filter_map(|p| {
                    if let Pane::Control(p) = p {
                        Some(p)
                    } else {
                        None
                    }
                })
                .collect();
            saved
                .find(
                    &format!(
                        "{}-{}",
                        game_id(self.context.game),
                        self.context.section.label()
                    ),
                    &expected,
                )
                .map(|l| map_layout(l, Pane::Control))
        }
        .or_else(|| Some(self.default_layout()));
        Ok(())
    }
    pub fn save_layout(&self) -> anyhow::Result<()> {
        let Some(layout) = self.layout.clone() else {
            return Ok(());
        };
        if matches!(self.context.section, Section::Travel | Section::Items) {
            let mut saved: Saved<BrowserPane> = config::load("browser-layouts.toml")?;
            saved.set(
                format!(
                    "{}-{}",
                    game_id(self.context.game),
                    if self.context.section == Section::Items {
                        "items"
                    } else {
                        "travel"
                    }
                ),
                map_layout(layout, |p| match p {
                    Pane::Browser(p) => p,
                    _ => BrowserPane::Empty,
                }),
            );
            config::save("browser-layouts.toml", &saved)
        } else {
            let mut saved: Saved<ControlPane> = config::load("pane-layouts.toml")?;
            saved.set(
                format!(
                    "{}-{}",
                    game_id(self.context.game),
                    self.context.section.label()
                ),
                map_layout(layout, |p| match p {
                    Pane::Control(p) => p,
                    _ => ControlPane::Empty,
                }),
            );
            config::save("pane-layouts.toml", &saved)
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
fn map_layout<A, B>(layout: Layout<A>, map: impl Fn(A) -> B + Copy) -> Layout<B> {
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

pub struct Workspace {
    pub location: Location,
    pub features: Vec<Feature>,
    pub history: Vec<Location>,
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
            history: vec![location],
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
        if location.tab == Tab::Settings && self.location.tab != Tab::Settings {
            self.settings_return = Some(self.location);
        }
        self.ensure(location.context);
        self.location = location;
        if self.history.get(self.cursor) != Some(&location) {
            self.history.truncate(self.cursor + 1);
            self.history.push(location);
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
            self.location = self.history[next];
            true
        } else {
            false
        }
    }
}
