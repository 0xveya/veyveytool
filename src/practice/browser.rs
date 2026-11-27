mod items;
mod travel;

use super::Section;
use crate::app::{control_button, list_button};
use gubtool_bindings::Game;
use iced::{
    Color, Element, Fill, Task,
    widget::{
        Space, button, column, combo_box, container, pane_grid, pick_list, row, scrollable, text,
        text_input,
    },
};

const ROW_HEIGHT: f32 = 44.0;
pub const SEARCH: &str = "practice-browser-search";
pub const LIST: &str = "practice-browser-list";
const DETAIL: &str = "practice-browser-detail";
const LIST_SCOPE: &str = "practice-browser-list-pane";
const DETAIL_SCOPE: &str = "practice-browser-detail-pane";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Library {
    #[default]
    Checkpoints,
    Bosses,
    Items,
    Categories,
}

#[derive(Clone, Copy, Debug)]
pub enum Operation {
    Warp,
    Revive,
    FirstEncounter,
    Unlock,
    UnlockAll,
    Rest,
    Spawn,
}

#[derive(Clone, Debug)]
pub enum Message {
    Library(Library),
    CycleLibrary,
    ResetLayout,
    Search(String),
    Select(usize),
    Scrolled(scrollable::Viewport),
    Category(String),
    Quantity(String),
    Upgrade(String),
    Modifier(Choice),
    Affinity(Choice),
    Resize(pane_grid::ResizeEvent),
    Drag(pane_grid::DragEvent),
    ClickPane(pane_grid::Pane),
    PopOut(Pane),
    Run(Operation),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    index: usize,
    label: String,
}

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.label.fmt(f)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Resource {
    library: Library,
    index: usize,
}

impl Resource {
    pub fn section(self) -> Section {
        match self.library {
            Library::Checkpoints | Library::Bosses => Section::Travel,
            Library::Items | Library::Categories => Section::Items,
        }
    }
}

pub fn resources(game: Game) -> Vec<(Resource, String, String, &'static str)> {
    [Library::Checkpoints, Library::Bosses, Library::Items]
        .into_iter()
        .flat_map(|library| {
            let (entries, group) = match library {
                Library::Checkpoints => (
                    travel::entries(game, library),
                    travel::checkpoint_label(game),
                ),
                Library::Bosses => (travel::entries(game, library), "Boss"),
                Library::Items => (items::entries(game, library), "Item"),
                Library::Categories => unreachable!(),
            };
            entries.into_iter().enumerate().map(move |(index, entry)| {
                (Resource { library, index }, entry.name, entry.detail, group)
            })
        })
        .collect()
}

impl Choice {
    fn list(labels: impl IntoIterator<Item = String>) -> Vec<Self> {
        labels
            .into_iter()
            .enumerate()
            .map(|(index, label)| Self { index, label })
            .collect()
    }
}

pub struct Action {
    game: Game,
    library: Library,
    index: usize,
    operation: Operation,
    quantity: String,
    upgrade: String,
    modifier: Option<usize>,
    affinity: Option<usize>,
}

pub async fn execute(action: Action) -> anyhow::Result<()> {
    match action.library {
        Library::Checkpoints | Library::Bosses => travel::execute(&action).await,
        Library::Items | Library::Categories => items::execute(&action),
    }
}

struct Entry {
    name: String,
    detail: String,
    search: String,
}

impl Entry {
    fn new(name: impl Into<String>, detail: impl Into<String>) -> Self {
        let name = name.into();
        let detail = detail.into();
        let search = format!("{name} {detail}").to_lowercase();
        Self {
            name,
            detail,
            search,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Pane {
    Empty,
    List,
    Detail,
}

pub struct Browser {
    drag_epoch: u64,
    dragging: Option<pane_grid::Pane>,
    saved: super::layout::Saved<Pane>,
    library: Library,
    entries: Vec<Entry>,
    query: String,
    offset: f32,
    viewport_height: f32,
    matched: Vec<usize>,
    categories: combo_box::State<String>,
    category: Option<String>,
    selected: Option<usize>,
    quantity: String,
    upgrade: String,
    modifier: Option<Choice>,
    affinity: Option<Choice>,
    panes: pane_grid::State<Pane>,
    focused: Pane,
}

fn default_panes() -> pane_grid::State<Pane> {
    pane_grid::State::with_configuration(pane_grid::Configuration::Split {
        axis: pane_grid::Axis::Vertical,
        ratio: 0.60,
        a: Box::new(pane_grid::Configuration::Pane(Pane::List)),
        b: Box::new(pane_grid::Configuration::Pane(Pane::Detail)),
    })
}

impl Default for Browser {
    fn default() -> Self {
        Self {
            drag_epoch: 0,
            dragging: None,
            saved: super::layout::Saved::default(),
            library: Library::default(),
            entries: Vec::new(),
            query: String::new(),
            offset: 0.0,
            viewport_height: 900.0,
            matched: Vec::new(),
            categories: combo_box::State::new(Vec::new()),
            category: None,
            selected: None,
            quantity: String::new(),
            upgrade: String::new(),
            modifier: None,
            affinity: None,
            panes: default_panes(),
            focused: Pane::List,
        }
    }
}

impl Browser {
    pub fn restore_detached_layout(&mut self, game: Game, detached: &[Pane]) {
        let mut expected: Vec<_> = [Pane::List, Pane::Detail]
            .into_iter()
            .filter(|pane| !detached.contains(pane))
            .collect();
        if expected.is_empty() {
            expected.push(Pane::Empty);
        }
        if let Some(layout) = self
            .saved
            .find(&Self::layout_key(game, self.library), &expected)
        {
            self.panes = pane_grid::State::with_configuration(layout.configuration());
        }
    }

    pub fn pane_at(&self, id: pane_grid::Pane) -> Option<Pane> {
        self.panes.get(id).copied()
    }

    pub fn pane_view(&self, pane: Pane, game: Game, ready: bool) -> Element<'_, Message> {
        match pane {
            Pane::List => self.list("Search"),
            Pane::Detail => container(self.detail(game, ready))
                .id(DETAIL_SCOPE)
                .height(Fill)
                .into(),
            Pane::Empty => text("Pane opened in a separate window.").into(),
        }
    }

    pub fn detach(&mut self, pane: Pane) {
        let id = self
            .panes
            .iter()
            .find(|(_, value)| **value == pane)
            .map(|(id, _)| *id);
        if let Some(id) = id
            && self.panes.close(id).is_none()
        {
            *self.panes.get_mut(id).expect("remaining browser pane") = Pane::Empty;
        }
        self.dragging = None;
        self.drag_epoch += 1;
    }

    pub fn dock(&mut self, pane: Pane) {
        if self.panes.iter().any(|(_, value)| *value == pane) {
            return;
        }
        let empty = self
            .panes
            .iter()
            .find(|(_, value)| **value == Pane::Empty)
            .map(|(id, _)| *id);
        if let Some(id) = empty {
            *self.panes.get_mut(id).expect("empty browser pane") = pane;
        } else {
            let anchor = *self.panes.iter().next().expect("browser has a pane").0;
            self.panes.split(pane_grid::Axis::Vertical, anchor, pane);
        }
        self.drag_epoch += 1;
    }

    pub fn cancel_drag(&mut self) -> bool {
        let canceled = self.dragging.is_some();
        if canceled {
            self.dragging = None;
            self.drag_epoch += 1;
        }
        canceled
    }

    pub fn load_layouts(&mut self) -> anyhow::Result<()> {
        self.saved = crate::config::load("browser-layouts.toml")?;
        Ok(())
    }

    fn layout_key(game: Game, library: Library) -> String {
        format!(
            "{}-{}",
            crate::route::game_id(game),
            if matches!(library, Library::Items | Library::Categories) {
                "items"
            } else {
                "travel"
            }
        )
    }

    pub fn save_layout(&mut self, game: Game) -> anyhow::Result<()> {
        let mut saved: super::layout::Saved<Pane> = crate::config::load("browser-layouts.toml")?;
        saved.set(Self::layout_key(game, self.library), &self.panes);
        crate::config::save("browser-layouts.toml", &saved)?;
        self.saved = saved;
        Ok(())
    }

    pub fn focus_list(&mut self) {
        self.focused = Pane::List;
    }

    pub fn cycle_pane<M: Send + 'static>(&mut self) -> Task<M> {
        let other = match self.focused {
            Pane::List => Pane::Detail,
            Pane::Detail | Pane::Empty => Pane::List,
        };
        if self.panes.iter().any(|(_, pane)| *pane == other) {
            self.focused = other;
        }
        match self.focused {
            Pane::List => super::workspace::focus_first(LIST_SCOPE),
            Pane::Detail => super::workspace::focus_first(DETAIL_SCOPE),
            Pane::Empty => Task::none(),
        }
    }

    pub fn scroll_detail<M: 'static>(&self, distance: f32) -> Task<M> {
        if matches!(self.focused, Pane::Detail) {
            iced::widget::operation::scroll_by(
                DETAIL,
                scrollable::AbsoluteOffset {
                    x: 0.0,
                    y: distance,
                },
            )
        } else {
            Task::none()
        }
    }

    pub fn open(&mut self, game: Game, section: Section) {
        match section {
            Section::Travel => self.load(game, Library::Checkpoints),
            Section::Items => self.load(game, Library::Items),
            _ => return,
        }
        if let Some(layout) = self.saved.find(
            &Self::layout_key(game, self.library),
            &[Pane::List, Pane::Detail],
        ) {
            self.panes = pane_grid::State::with_configuration(layout.configuration());
        }
    }

    pub fn reveal(&mut self, game: Game, resource: Resource) {
        if self.library != resource.library {
            self.load(game, resource.library);
        }
        if let Some(entry) = self.entries.get(resource.index) {
            self.category = None;
            self.query.clone_from(&entry.name);
            self.offset = 0.0;
            self.selected = Some(resource.index);
            self.modifier = None;
            self.affinity = None;
            self.filter();
        }
    }

    fn load(&mut self, game: Game, library: Library) {
        self.library = library;
        self.entries = match library {
            Library::Checkpoints | Library::Bosses => travel::entries(game, library),
            Library::Items | Library::Categories => items::entries(game, library),
        };
        self.query.clear();
        self.category = None;
        let mut categories: Vec<_> = self
            .entries
            .iter()
            .map(|entry| entry.detail.clone())
            .filter(|detail| !detail.is_empty())
            .collect();
        categories.sort();
        categories.dedup();
        categories.insert(0, "All categories".into());
        self.categories = combo_box::State::new(categories);
        self.filter();
        self.offset = 0.0;
        self.selected = None;
        self.focus_list();
        self.modifier = None;
        self.affinity = None;
    }

    fn filter(&mut self) {
        let query = self.query.trim().to_lowercase();
        self.matched = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                self.category
                    .as_ref()
                    .is_none_or(|category| &entry.detail == category)
                    && query
                        .split_whitespace()
                        .all(|term| entry.search.contains(term))
            })
            .map(|(index, _)| index)
            .collect();
        self.offset = 0.0;
        if self
            .selected
            .is_some_and(|selected| !self.matched.contains(&selected))
        {
            self.selected = None;
        }
    }

    pub fn update(&mut self, game: Game, message: Message) -> Option<Action> {
        match message {
            Message::PopOut(_) => {}
            Message::ResetLayout => {
                self.panes = default_panes();
                self.dragging = None;
                self.drag_epoch += 1;
                self.focused = Pane::List;
            }
            Message::Library(library) if library != self.library => self.load(game, library),
            Message::Library(_) => {}
            Message::CycleLibrary => {
                let next = match self.library {
                    Library::Checkpoints => Library::Bosses,
                    Library::Bosses => Library::Checkpoints,
                    Library::Items => Library::Categories,
                    Library::Categories => Library::Items,
                };
                self.load(game, next);
            }
            Message::Search(query) => {
                self.query = query;
                self.filter();
            }
            Message::Select(index) if Some(index) != self.selected => {
                self.selected = self.entries.get(index).map(|_| index);
                self.modifier = None;
                self.affinity = None;
            }
            Message::Select(_) => {}
            Message::Scrolled(viewport) => {
                self.offset = viewport.absolute_offset().y;
                self.viewport_height = viewport.bounds().height;
            }
            Message::Category(category) => {
                self.category = (category != "All categories").then_some(category);
                self.filter();
            }
            Message::Quantity(quantity) => self.quantity = quantity,
            Message::Upgrade(upgrade) => self.upgrade = upgrade,
            Message::Modifier(modifier) => {
                self.modifier = Some(modifier);
                self.affinity = None;
            }
            Message::Affinity(affinity) => self.affinity = Some(affinity),
            Message::Drag(pane_grid::DragEvent::Dropped { pane, target }) => {
                self.dragging = None;
                self.panes.drop(pane, target)
            }
            Message::Drag(pane_grid::DragEvent::Picked { pane }) => self.dragging = Some(pane),
            Message::Drag(pane_grid::DragEvent::Canceled { .. }) => self.dragging = None,
            Message::Resize(event) => self.panes.resize(event.split, event.ratio.clamp(0.3, 0.7)),
            Message::ClickPane(pane) => {
                if let Some(&pane) = self.panes.get(pane) {
                    self.focused = pane;
                }
            }
            Message::Run(operation) => {
                return Some(Action {
                    game,
                    library: self.library,
                    index: self.selected?,
                    operation,
                    quantity: self.quantity.clone(),
                    upgrade: self.upgrade.clone(),
                    modifier: self.modifier.as_ref().map(|choice| choice.index),
                    affinity: self.affinity.as_ref().map(|choice| choice.index),
                });
            }
        }
        None
    }

    pub fn view(&self, game: Game, ready: bool, show_shortcuts: bool) -> Element<'_, Message> {
        let (libraries, label) = match self.library {
            Library::Checkpoints | Library::Bosses => (
                [Library::Checkpoints, Library::Bosses],
                "Search destinations",
            ),
            Library::Items | Library::Categories => (
                [Library::Items, Library::Categories],
                "Search items and categories",
            ),
        };
        let navigation = super::tab_strip::view(
            libraries.map(|library| {
                let label = match library {
                    Library::Bosses => "Bosses",
                    Library::Checkpoints => travel::checkpoint_label(game),
                    Library::Items => "Catalog",
                    Library::Categories => "Mass spawn",
                };
                (label, self.library == library, Message::Library(library))
            }),
            show_shortcuts,
        );
        let panes = pane_grid::PaneGrid::new(&self.panes, |id, pane, _| {
            let body: Element<'_, Message> = match pane {
                Pane::List => container(self.list(label))
                    .id(LIST_SCOPE)
                    .padding(iced::Padding {
                        top: 4.0,
                        right: 16.0,
                        bottom: 16.0,
                        left: 16.0,
                    })
                    .height(Fill)
                    .into(),
                Pane::Detail => container(self.detail(game, ready))
                    .id(DETAIL_SCOPE)
                    .height(Fill)
                    .into(),
                Pane::Empty => text("Pane opened in a separate window.").size(14).into(),
            };
            pane_grid::Content::new(body)
                .title_bar(
                    super::workspace::title(match pane {
                        Pane::List => {
                            if self.library == Library::Items {
                                "Items"
                            } else {
                                "Destinations"
                            }
                        }
                        Pane::Detail => "Details",
                        Pane::Empty => "Detached",
                    })
                    .controls(super::workspace::pop_out(Message::PopOut(*pane)))
                    .always_show_controls(),
                )
                .style(move |theme| {
                    super::workspace::focus_surface(
                        theme,
                        self.dragging == Some(id),
                        self.focused == *pane,
                    )
                })
        })
        .style(super::workspace::drag_style)
        .on_drag(Message::Drag)
        .spacing(10)
        .on_click(Message::ClickPane)
        .on_resize(8, Message::Resize);
        column![
            row![
                container(navigation).width(Fill),
                button(text("Reset layout").size(12))
                    .style(control_button)
                    .on_press(Message::ResetLayout),
            ]
            .spacing(8)
            .align_y(iced::Center),
            iced::widget::keyed_column([(
                self.drag_epoch,
                super::reflow::animated(&self.panes, self.dragging, panes.into(),)
            )])
            .height(Fill)
        ]
        .spacing(12)
        .height(Fill)
        .into()
    }

    fn list(&self, label: &'static str) -> Element<'_, Message> {
        let start = (self.offset / ROW_HEIGHT).floor() as usize;
        let start = start.saturating_sub(3).min(self.matched.len());
        let end = (start + (self.viewport_height / ROW_HEIGHT).ceil() as usize + 8)
            .min(self.matched.len());
        let entries = column![
            Space::new().height(start as f32 * ROW_HEIGHT),
            column(self.matched[start..end].iter().map(|&index| {
                let entry = &self.entries[index];
                let active = self.selected == Some(index);
                button(
                    column![
                        text(&entry.name).size(14).wrapping(text::Wrapping::None),
                        text(&entry.detail)
                            .size(11)
                            .wrapping(text::Wrapping::None)
                            .color(Color::from_rgb8(180, 177, 188)),
                    ]
                    .spacing(2),
                )
                .height(ROW_HEIGHT)
                .padding([5, 8])
                .width(Fill)
                .style(move |theme, status| list_button(theme, status, active))
                .on_press(Message::Select(index))
                .into()
            })),
            Space::new().height((self.matched.len() - end) as f32 * ROW_HEIGHT),
        ]
        .width(Fill);
        let mut list = column![
            text_input(label, &self.query)
                .style(super::workspace::input)
                .size(14)
                .padding([10, 12])
                .id(SEARCH)
                .on_input(Message::Search),
        ]
        .spacing(8)
        .width(Fill)
        .height(Fill);
        if self.library == Library::Items {
            list = list.push(
                combo_box(
                    &self.categories,
                    "Category",
                    self.category.as_ref(),
                    Message::Category,
                )
                .input_style(super::workspace::input)
                .size(14)
                .padding([10, 12]),
            );
        }
        list = list.push(text(format!("{} results", self.matched.len())).size(12));
        if self.matched.is_empty() {
            list = list.push(text("No matches.").size(14));
        }
        list = list.push(
            crate::scroll::scroll(entries)
                .height(Fill)
                .width(Fill)
                .id(LIST)
                .on_scroll(Message::Scrolled),
        );
        list.into()
    }

    fn detail(&self, game: Game, ready: bool) -> Element<'_, Message> {
        let mut detail = column![].spacing(12).width(Fill);
        if let Some(index) = self.selected
            && let Some(entry) = self.entries.get(index)
        {
            detail = detail.push(text(&entry.name).size(22));
            if !entry.detail.is_empty() {
                detail = detail.push(text(&entry.detail).size(14));
            }
            detail = match self.library {
                Library::Checkpoints | Library::Bosses => {
                    if ready && let Some(status) = travel::status(game, self.library, index) {
                        detail = detail.push(text(status).size(14));
                    }
                    detail.push(travel::actions(game, self.library, ready))
                }
                Library::Items | Library::Categories => {
                    detail.push(self.item_form(game, index, ready))
                }
            };
        } else {
            detail = detail.push(
                text(if self.library == Library::Categories {
                    "Select a category to spawn its items."
                } else {
                    "Select an entry to see its options."
                })
                .size(14),
            );
        }
        container(
            crate::scroll::scroll(detail)
                .height(Fill)
                .width(Fill)
                .id(DETAIL),
        )
        .height(Fill)
        .padding(iced::Padding {
            top: 4.0,
            right: 16.0,
            bottom: 16.0,
            left: 16.0,
        })
        .into()
    }

    fn item_form(&self, game: Game, index: usize, ready: bool) -> Element<'_, Message> {
        let options = items::options(
            game,
            self.library,
            index,
            self.modifier.as_ref().map(|choice| choice.index),
        );
        let mut view = column![].spacing(8);
        if options.quantity {
            view = view.push(
                row![
                    text("Quantity").width(Fill),
                    text_input("1", &self.quantity)
                        .on_input(Message::Quantity)
                        .width(70),
                ]
                .align_y(iced::Center),
            );
        }
        if options.upgrade {
            view = view.push(
                row![
                    text("Upgrade").width(Fill),
                    text_input("0", &self.upgrade)
                        .on_input(Message::Upgrade)
                        .width(70),
                ]
                .align_y(iced::Center),
            );
        }
        if !options.modifiers.is_empty() {
            view = view.push(
                pick_list(options.modifiers, self.modifier.as_ref(), Message::Modifier)
                    .placeholder(options.modifier_label),
            );
        }
        if !options.affinities.is_empty() {
            view = view.push(
                pick_list(
                    options.affinities,
                    self.affinity.as_ref(),
                    Message::Affinity,
                )
                .placeholder("Affinity"),
            );
        }
        view.push(
            button(if self.library == Library::Categories {
                "Spawn category"
            } else {
                "Spawn item"
            })
            .on_press_maybe(ready.then_some(Message::Run(Operation::Spawn))),
        )
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_search_and_category_keep_resource_indices() {
        let mut browser = Browser::default();
        browser.open(Game::EldenRing, Section::Items);
        assert!(browser.matched.len() > 60);
        browser.update(Game::EldenRing, Message::Search("long sword".into()));
        assert!(!browser.matched.is_empty());
        assert!(browser.matched.iter().all(|&index| {
            let name = browser.entries[index].name.to_lowercase();
            name.contains("long") && name.contains("sword")
        }));
        browser.update(Game::EldenRing, Message::Category("Weapons".into()));
        assert!(!browser.matched.is_empty());
        let index = browser.matched[0];
        browser.update(Game::EldenRing, Message::Select(index));
        let action = browser
            .update(Game::EldenRing, Message::Run(Operation::Spawn))
            .unwrap();
        assert_eq!(action.index, index);
        assert_eq!(browser.entries[index].detail, "Weapons");
        browser.update(Game::EldenRing, Message::Category("Armor".into()));
        assert!(browser.matched.is_empty());
        assert!(browser.selected.is_none());
        browser.update(Game::EldenRing, Message::Category("All categories".into()));
        assert!(!browser.matched.is_empty());
    }

    #[test]
    fn palette_reveal_clears_category_and_finds_exact_item() {
        let mut browser = Browser::default();
        browser.open(Game::EldenRing, Section::Items);
        browser.update(Game::EldenRing, Message::Category("Armor".into()));
        let resource = resources(Game::EldenRing)
            .into_iter()
            .find(|(_, name, _, group)| name == "Longsword" && *group == "Item")
            .unwrap()
            .0;
        browser.reveal(Game::EldenRing, resource);
        assert!(browser.matched.contains(&resource.index));
        assert_eq!(browser.selected, Some(resource.index));
    }
}

#[cfg(test)]
mod detached_tests {
    use super::*;

    #[test]
    fn list_and_details_share_selection_after_detaching_and_docking() {
        let mut browser = Browser::default();
        browser.open(Game::EldenRing, Section::Items);
        browser.update(Game::EldenRing, Message::Search("longsword".into()));
        let selected = browser.matched[0];
        browser.update(Game::EldenRing, Message::Select(selected));
        browser.detach(Pane::Detail);
        browser.update(Game::EldenRing, Message::Quantity("3".into()));
        let action = browser
            .update(Game::EldenRing, Message::Run(Operation::Spawn))
            .unwrap();
        assert_eq!(action.index, selected);
        assert_eq!(action.quantity, "3");
        browser.detach(Pane::List);
        assert!(browser.panes.iter().all(|(_, pane)| *pane == Pane::Empty));
        browser.dock(Pane::Detail);
        browser.dock(Pane::List);
        assert_eq!(browser.panes.iter().count(), 2);
        assert_eq!(browser.selected, Some(selected));
    }
}
