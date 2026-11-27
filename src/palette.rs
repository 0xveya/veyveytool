use crate::{
    app::{self, Tab},
    appearance::Appearance,
    keybind::Bindings,
    practice::{self, Practice, Resource, Section},
    route::game_id,
    sidebar::Sidebar,
};
use gubtool_bindings::{GAMES, Game, commands};
use iced::{
    Background, Border, Color, Element, Fill,
    widget::{
        Space, button, column, container, mouse_area, opaque, row, rule, scrollable, text,
        text_input,
    },
};

pub const INPUT: &str = "command-palette-input";
pub const RESULTS: &str = "command-palette-results";
const ROW_HEIGHT: f32 = 40.0;
const VISIBLE_ROWS: usize = 6;
const MAX_RESULTS: usize = 50;

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Jump(usize),
    SettingsSection(&'static str),
    Tab(Tab),
    Feature(Section),
    Game(Game),
    TogglePin(Section),
    Scan,
    Attach(u32),
    Detach,
    Terminal,
    Theme(Appearance),
    Copy(Game, &'static str, Option<&'static str>),
    Reveal(Resource),
    EventLog,
    FindControl(Section, usize),
}

#[derive(Clone, Debug)]
pub enum Message {
    Query(String),
    Move(isize),
    Hover(usize),
    RunSelected,
    Run(Action),
    Scope(&'static str),
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    All,
    Commands,
    Games,
    Library,
}

impl Scope {
    fn parse(query: &str) -> (Self, &str) {
        match query.trim().as_bytes().first() {
            Some(b'>') => (Self::Commands, query.trim()[1..].trim_start()),
            Some(b'@') => (Self::Games, query.trim()[1..].trim_start()),
            Some(b'#') => (Self::Library, query.trim()[1..].trim_start()),
            _ => (Self::All, query.trim()),
        }
    }
}

struct Entry {
    label: String,
    subtitle: String,
    title_key: String,
    key: String,
    scope: Scope,
    action: Action,
}

impl Entry {
    fn new(
        label: impl Into<String>,
        detail: impl Into<String>,
        group: &'static str,
        scope: Scope,
        action: Action,
    ) -> Self {
        let label = label.into();
        let detail = detail.into();
        let title_key = normalize(&label);
        let key = normalize(&format!("{label} {detail} {group}"));
        let subtitle = if detail.is_empty() {
            group.into()
        } else if matches!(group, "Feature" | "Workspace") {
            detail
        } else {
            format!("{group} · {detail}")
        };
        Self {
            label,
            subtitle,
            title_key,
            key,
            scope,
            action,
        }
    }

    fn score(&self, query: &str) -> Option<u16> {
        if query.is_empty() {
            return Some(0);
        }
        if query == "hp"
            && self.title_key.starts_with("health")
            && matches!(self.action, Action::FindControl(..))
        {
            return Some(0);
        }
        if self.title_key == query {
            return Some(0);
        }
        if self.title_key.starts_with(query) {
            return Some(1);
        }
        query.split_whitespace().try_fold(2u16, |score, token| {
            let penalty = if self
                .title_key
                .split_whitespace()
                .any(|word| word.starts_with(token))
            {
                2
            } else if self.title_key.contains(token) {
                5
            } else if self.key.contains(token) {
                10
            } else if token.len() >= 3 && subsequence(token, &self.title_key) {
                20
            } else {
                return None;
            };
            Some(score.saturating_add(penalty))
        })
    }
}

fn normalize(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|letter| {
            if letter.is_alphanumeric() {
                letter
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn subsequence(query: &str, title: &str) -> bool {
    let mut title = title.chars();
    query
        .chars()
        .all(|letter| title.any(|candidate| candidate == letter))
}

pub struct Palette {
    history: bool,
    query: String,
    selected: usize,
    first_visible: usize,
    entries: Vec<Entry>,
    matched: Vec<usize>,
}

impl Palette {
    pub fn new(practice: &Practice, sidebar: &Sidebar, query: &str) -> Self {
        use Action::*;
        let game = practice.game();
        let mut entries = Vec::new();
        let mut add = |title: &str, detail: String, group, scope, action| {
            entries.push(Entry::new(title, detail, group, scope, action));
        };
        for section in Section::ALL
            .into_iter()
            .filter(|section| section.available(game))
        {
            add(
                section.label(),
                section.description().into(),
                "Feature",
                Scope::All,
                Feature(section),
            );
        }
        add(
            "Event log",
            "Events".into(),
            "Feature",
            Scope::All,
            EventLog,
        );
        add(
            "Home",
            "Browse features and edit pins".into(),
            "Workspace",
            Scope::All,
            Tab(app::Tab::Home),
        );
        add(
            "Saves",
            "Save management".into(),
            "Workspace",
            Scope::All,
            Tab(app::Tab::Saves),
        );
        add(
            "Practice",
            "Return to the current practice feature".into(),
            "Workspace",
            Scope::All,
            Tab(app::Tab::Practice),
        );
        add(
            "Settings",
            "Appearance and keyboard shortcuts".into(),
            "Workspace",
            Scope::All,
            Tab(app::Tab::Settings),
        );
        for section in ["Appearance", "Navigation", "Practice"] {
            add(
                &format!("Settings · {section}"),
                "Settings".into(),
                "Workspace",
                Scope::All,
                SettingsSection(section),
            );
        }
        if practice.can_switch_game() {
            for game in GAMES {
                add(
                    &game.to_string(),
                    format!("Switch game · {}", game_id(game)),
                    "Game",
                    Scope::Games,
                    Game(game),
                );
            }
            add(
                "Scan for a game process",
                game.to_string(),
                "Connection",
                Scope::Commands,
                Scan,
            );
            for (pid, label) in practice.processes() {
                add(
                    &format!("Attach to {label}"),
                    game.to_string(),
                    "Connection",
                    Scope::Commands,
                    Attach(pid),
                );
            }
        } else if practice.is_connected() {
            add(
                "Detach from game",
                game.to_string(),
                "Connection",
                Scope::Commands,
                Detach,
            );
        }
        for section in Section::ALL
            .into_iter()
            .filter(|section| section.available(game))
        {
            let verb = if sidebar.contains(section) {
                "Unpin"
            } else {
                "Pin"
            };
            add(
                &format!("{verb} {}", section.label()),
                "Sidebar".into(),
                "Command",
                Scope::Commands,
                TogglePin(section),
            );
        }
        add(
            "Open Gubtool terminal tools",
            "Upstream TUI".into(),
            "Command",
            Scope::Commands,
            Terminal,
        );
        for appearance in Appearance::ALL {
            add(
                &format!("Use {} theme", appearance.label()),
                "Appearance".into(),
                "Command",
                Scope::Commands,
                Theme(appearance),
            );
        }
        for (section, index, name) in practice.control_names() {
            add(
                &name,
                if name.to_lowercase().starts_with("health") {
                    format!("{} · HP", section.label())
                } else {
                    section.label().into()
                },
                "Control",
                Scope::Library,
                FindControl(section, index),
            );
        }
        for (resource, name, detail, group) in practice::resources(game) {
            add(&name, detail, group, Scope::Library, Reveal(resource));
        }
        let mut catalog = commands(game).entries().iter().collect::<Vec<_>>();
        catalog.sort_unstable_by_key(|entry| entry.name);
        for entry in catalog {
            if crate::action::argument(entry.command).is_some() {
                add(
                    &format!("Copy CLI · {}", entry.command),
                    entry.name.into(),
                    "Hotkey",
                    Scope::Commands,
                    Copy(
                        game,
                        entry.name,
                        crate::action::template_value(entry.command),
                    ),
                );
            }
        }
        let mut palette = Self {
            history: false,
            query: String::new(),
            selected: 0,
            first_visible: 0,
            entries,
            matched: Vec::new(),
        };
        palette.set_query(query.into());
        palette
    }

    pub fn history(entries: impl IntoIterator<Item = (usize, String, String)>) -> Self {
        let mut palette = Self {
            history: true,
            query: String::new(),
            selected: 0,
            first_visible: 0,
            entries: entries
                .into_iter()
                .map(|(index, label, detail)| {
                    Entry::new(label, detail, "History", Scope::All, Action::Jump(index))
                })
                .collect(),
            matched: Vec::new(),
        };
        palette.set_query(String::new());
        palette
    }

    pub fn set_query(&mut self, query: String) {
        self.query = query;
        self.selected = 0;
        self.first_visible = 0;
        let (scope, query) = Scope::parse(&self.query);
        let query = normalize(query);
        let mut ranked = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                if scope != Scope::All && entry.scope != scope {
                    return None;
                }
                if scope == Scope::All
                    && query.is_empty()
                    && (entry.scope == Scope::Library
                        || matches!(entry.action, Action::Copy(..) | Action::TogglePin(_)))
                {
                    return None;
                }
                entry.score(&query).map(|score| (score, index))
            })
            .collect::<Vec<_>>();
        ranked.sort_unstable();
        self.matched = ranked
            .into_iter()
            .take(MAX_RESULTS)
            .map(|(_, index)| index)
            .collect();
    }

    pub fn hover(&mut self, index: usize) {
        if index < self.matched.len() {
            self.selected = index;
        }
    }

    pub fn move_by(&mut self, by: isize) -> f32 {
        self.selected = self
            .selected
            .saturating_add_signed(by)
            .min(self.matched.len().saturating_sub(1));
        self.first_visible = self
            .first_visible
            .min(self.selected)
            .max(self.selected.saturating_sub(VISIBLE_ROWS - 1));
        self.first_visible as f32 * ROW_HEIGHT
    }

    pub fn selected(&self) -> Option<Action> {
        self.matched
            .get(self.selected)
            .map(|&index| self.entries[index].action)
    }

    pub fn view(&self, bindings: &Bindings, sidebar: &Sidebar) -> Element<'_, Message> {
        let mut rows = column![].width(Fill);
        for (index, &entry) in self.matched.iter().enumerate() {
            let entry = &self.entries[entry];
            let active = index == self.selected;
            let label = container(
                column![
                    text(&entry.label).size(14).wrapping(text::Wrapping::None),
                    text(&entry.subtitle)
                        .size(11)
                        .color(muted())
                        .wrapping(text::Wrapping::None),
                ]
                .spacing(1),
            )
            .width(Fill)
            .clip(true);
            let shortcut = match entry.action {
                Action::Tab(tab) => bindings.for_tab(tab).map(|shortcut| shortcut.to_string()),
                Action::Feature(Section::Help) => Some("F1".into()),
                Action::Feature(section) => sidebar
                    .pins()
                    .iter()
                    .position(|&pin| pin == section)
                    .and_then(|index| bindings.pin(index))
                    .map(|shortcut| shortcut.to_string()),
                _ => None,
            };
            let mut result = row![label].spacing(8).align_y(iced::Center);
            if let Some(key) = shortcut {
                result = result.push(app::shortcut_badge(key, active));
            }
            rows = rows.push(
                mouse_area(
                    button(result)
                        .width(Fill)
                        .height(ROW_HEIGHT)
                        .padding([3, 8])
                        .clip(true)
                        .style(move |theme, status| app::list_button(theme, status, active))
                        .on_press(Message::Run(entry.action)),
                )
                .on_enter(Message::Hover(index)),
            );
        }
        let results_height = if self.matched.is_empty() {
            78.0
        } else {
            ROW_HEIGHT * self.matched.len().min(VISIBLE_ROWS) as f32
        };
        let results: Element<'_, Message> = if self.matched.is_empty() {
            container(
                column![
                    text("No matches").size(15),
                    text(if self.history {
                        "No matching visited pages."
                    } else {
                        "Try a feature, boss, checkpoint, item, or command."
                    })
                    .size(13)
                    .color(muted()),
                ]
                .spacing(6),
            )
            .padding([18, 10])
            .into()
        } else {
            crate::scroll::scroll(rows)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::new()
                        .width(3)
                        .scroller_width(3)
                        .margin(1),
                ))
                .id(RESULTS)
                .height(results_height)
                .into()
        };
        let input = text_input(
            if self.history {
                "Search navigation history…"
            } else {
                "Search commands, bosses, checkpoints, items…"
            },
            &self.query,
        )
        .id(INPUT)
        .size(14)
        .on_input(Message::Query)
        .on_submit(Message::RunSelected)
        .padding([10, 8])
        .style(|theme, status| {
            let mut style = text_input::default(theme, status);
            style.background = Background::Color(Color::from_rgb8(27, 27, 33));
            style.border = Border {
                color: Color::from_rgb8(48, 46, 56),
                width: 1.0,
                radius: 6.0.into(),
            };
            style
        });
        let scopes: Element<'_, Message> = if self.history {
            text("Jump history").size(12).into()
        } else {
            row![
                scope_button("> Commands", "> "),
                scope_button("@ Games", "@ "),
                scope_button("# Library", "# ")
            ]
            .spacing(5)
            .into()
        };
        let footer = row![
            scopes,
            Space::new().width(Fill),
            app::shortcut_badge("↑ ↓", false),
            text("Navigate").size(11).color(muted()),
            app::shortcut_badge("Enter", false),
            text("Select").size(11).color(muted()),
            button(app::shortcut_badge("Esc", false))
                .style(button::text)
                .padding(0)
                .on_press(Message::Close),
        ]
        .spacing(5)
        .align_y(iced::Center);
        let panel = opaque(
            container(
                column![
                    input,
                    container(results).height(results_height),
                    rule::horizontal(1),
                    container(footer).padding([0, 8]),
                ]
                .spacing(6),
            )
            .padding(8)
            .width(Fill)
            .max_width(620)
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgb8(20, 20, 24))),
                border: Border {
                    color: Color::from_rgb8(63, 60, 69),
                    width: 1.0,
                    radius: 11.0.into(),
                },
                shadow: iced::Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.52),
                    offset: iced::Vector::new(0.0, 16.0),
                    blur_radius: 38.0,
                },
                ..container::Style::default()
            }),
        );
        container(panel)
            .width(Fill)
            .height(Fill)
            .align_x(iced::Center)
            .padding([49, 19])
            .into()
    }
}

fn scope_button(label: &'static str, prefix: &'static str) -> Element<'static, Message> {
    button(text(label).size(11).color(muted()))
        .style(button::text)
        .padding([4, 5])
        .on_press(Message::Scope(prefix))
        .into()
}

fn muted() -> Color {
    Color::from_rgb8(166, 164, 175)
}

pub fn cli(game: Game, name: &str, argument: Option<&str>) -> String {
    let game = game_id(game);
    match argument {
        Some(argument) => format!("veyveytool command run --game {game} {name} {argument}"),
        None => format!("veyveytool command run --game {game} {name}"),
    }
}
