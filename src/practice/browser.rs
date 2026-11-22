mod items;
mod travel;

use super::Section;
use crate::app::{control_button, list_button};
use gubtool_bindings::Game;
use iced::{
    Border, Color, Element, Fill, Task, Theme,
    widget::{
        Space, button, column, container, pane_grid, pick_list, row, rule, scrollable, text,
        text_input,
    },
};

const PAGE_SIZE: usize = 60;
pub const SEARCH: &str = "practice-browser-search";
pub const LIST: &str = "practice-browser-list";
const DETAIL: &str = "practice-browser-detail";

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
    Search(String),
    Select(usize),
    Page(usize),
    Quantity(String),
    Upgrade(String),
    Modifier(Choice),
    Affinity(Choice),
    Resize(pane_grid::ResizeEvent),
    ClickPane(pane_grid::Pane),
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

#[derive(Clone, Copy)]
enum Pane {
    List,
    Detail,
}

pub struct Browser {
    library: Library,
    entries: Vec<Entry>,
    query: String,
    page: usize,
    selected: Option<usize>,
    quantity: String,
    upgrade: String,
    modifier: Option<Choice>,
    affinity: Option<Choice>,
    panes: pane_grid::State<Pane>,
    focused: Pane,
}

impl Default for Browser {
    fn default() -> Self {
        Self {
            library: Library::default(),
            entries: Vec::new(),
            query: String::new(),
            page: 0,
            selected: None,
            quantity: String::new(),
            upgrade: String::new(),
            modifier: None,
            affinity: None,
            panes: pane_grid::State::with_configuration(pane_grid::Configuration::Split {
                axis: pane_grid::Axis::Vertical,
                ratio: 0.43,
                a: Box::new(pane_grid::Configuration::Pane(Pane::List)),
                b: Box::new(pane_grid::Configuration::Pane(Pane::Detail)),
            }),
            focused: Pane::List,
        }
    }
}

impl Browser {
    pub fn focus_list(&mut self) {
        self.focused = Pane::List;
    }

    pub fn cycle_pane<M: 'static>(&mut self) -> Task<M> {
        let focus = match self.focused {
            Pane::List => {
                self.focused = Pane::Detail;
                DETAIL
            }
            Pane::Detail => {
                self.focused = Pane::List;
                SEARCH
            }
        };
        iced::widget::operation::focus(focus)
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
            _ => {}
        }
    }

    pub fn reveal(&mut self, game: Game, resource: Resource) {
        if self.library != resource.library {
            self.load(game, resource.library);
        }
        if let Some(entry) = self.entries.get(resource.index) {
            self.query.clone_from(&entry.name);
            self.page = 0;
            self.selected = Some(resource.index);
            self.modifier = None;
            self.affinity = None;
        }
    }

    fn load(&mut self, game: Game, library: Library) {
        self.library = library;
        self.entries = match library {
            Library::Checkpoints | Library::Bosses => travel::entries(game, library),
            Library::Items | Library::Categories => items::entries(game, library),
        };
        self.query.clear();
        self.page = 0;
        self.selected = None;
        self.focus_list();
        self.modifier = None;
        self.affinity = None;
    }

    pub fn update(&mut self, game: Game, message: Message) -> Option<Action> {
        match message {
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
                self.page = 0;
                self.selected = None;
            }
            Message::Select(index) if Some(index) != self.selected => {
                self.selected = self.entries.get(index).map(|_| index);
                self.modifier = None;
                self.affinity = None;
            }
            Message::Select(_) => {}
            Message::Page(page) => self.page = page,
            Message::Quantity(quantity) => self.quantity = quantity,
            Message::Upgrade(upgrade) => self.upgrade = upgrade,
            Message::Modifier(modifier) => {
                self.modifier = Some(modifier);
                self.affinity = None;
            }
            Message::Affinity(affinity) => self.affinity = Some(affinity),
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
        let panes = pane_grid::PaneGrid::new(&self.panes, |_, pane, _| {
            pane_grid::Content::new(match pane {
                Pane::List => row![self.list(label), rule::vertical(1)].spacing(8).into(),
                Pane::Detail => self.detail(game, ready),
            })
        })
        .spacing(10)
        .on_click(Message::ClickPane)
        .on_resize(8, Message::Resize);
        column![navigation, panes].spacing(12).height(Fill).into()
    }

    fn list(&self, label: &'static str) -> Element<'_, Message> {
        let query = self.query.trim().to_lowercase();
        let matches = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                query
                    .split_whitespace()
                    .all(|term| entry.search.contains(term))
            })
            .collect::<Vec<_>>();
        let pages = matches.len().div_ceil(PAGE_SIZE);
        let entries = column(
            matches
                .iter()
                .skip(self.page * PAGE_SIZE)
                .take(PAGE_SIZE)
                .map(|&(index, entry)| {
                    let active = self.selected == Some(index);
                    let mut label = column![text(&entry.name).size(14)].spacing(3);
                    if !entry.detail.is_empty() {
                        label = label.push(text(&entry.detail).size(12));
                    }
                    button(label)
                        .width(Fill)
                        .style(move |theme, status| list_button(theme, status, active))
                        .on_press(Message::Select(index))
                        .into()
                }),
        )
        .spacing(4)
        .width(Fill);

        let mut list = column![
            text_input(label, &self.query)
                .id(SEARCH)
                .on_input(Message::Search),
            scrollable(entries)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::new()
                        .width(6)
                        .scroller_width(6)
                        .spacing(5)
                ))
                .height(Fill)
                .id(LIST),
        ]
        .spacing(8)
        .width(Fill)
        .height(Fill);
        if pages > 1 {
            list = list.push(
                row![
                    button(text("Previous").size(13))
                        .style(control_button)
                        .on_press_maybe(self.page.checked_sub(1).map(Message::Page)),
                    Space::new().width(Fill),
                    text(format!("{} / {pages}", self.page + 1)).size(13),
                    Space::new().width(Fill),
                    button(text("Next").size(13))
                        .style(control_button)
                        .on_press_maybe(
                            (self.page + 1 < pages).then_some(Message::Page(self.page + 1))
                        ),
                ]
                .spacing(4)
                .align_y(iced::Center),
            );
        } else if matches.is_empty() {
            list = list.push(text("No matches.").size(14));
        }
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
        container(scrollable(detail).height(Fill).width(Fill).id(DETAIL))
            .height(Fill)
            .padding([7, 9])
            .style(|theme: &Theme| container::Style {
                border: Border {
                    color: if matches!(self.focused, Pane::Detail) {
                        theme.palette().primary
                    } else {
                        Color::TRANSPARENT
                    },
                    width: 1.0,
                    radius: 5.0.into(),
                },
                ..container::Style::default()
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
