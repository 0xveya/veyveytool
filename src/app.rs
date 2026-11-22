use crate::{
    keybind::Bindings,
    practice::{self, Practice},
    runs::{self, Runs},
    saves::{self, Saves},
    sidebar::{Edit, Sidebar},
};
use clap::ValueEnum;
use iced::{
    Background, Border, Color, Element, Fill, Subscription, Task, Theme,
    keyboard::{self, Key, Modifiers},
    widget::{Space, button, column, container, row, rule, scrollable, text},
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const CONTENT: &str = "tab-content";

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, ValueEnum, Serialize, Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum Tab {
    #[default]
    Home,
    Practice,
    Saves,
    Runs,
}

impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Practice => "Practice",
            Self::Saves => "Saves",
            Self::Runs => "Runs",
        }
    }
}

struct App {
    tab: Tab,
    practice: Practice,
    saves: Saves,
    runs: Runs,
    sidebar: Sidebar,
    editing_sidebar: bool,
    sidebar_error: Option<String>,
    bindings: Bindings,
    keybind_error: Option<String>,
}

#[derive(Clone, Debug)]
enum Message {
    Navigate(Tab),
    KeyPressed(Key, Modifiers),
    CustomizeSidebar,
    Sidebar(Edit),
    Practice(practice::Message),
    Saves(saves::Message),
    Runs(runs::Message),
}

pub fn run(tab: Tab) -> iced::Result {
    iced::application(
        move || {
            let (sidebar, sidebar_error) = match Sidebar::load() {
                Ok(sidebar) => (sidebar, None),
                Err(error) => (Sidebar::default(), Some(format!("{error:#}"))),
            };
            let (bindings, keybind_error) = match Bindings::load() {
                Ok(bindings) => (bindings, None),
                Err(error) => (Bindings::default(), Some(format!("{error:#}"))),
            };
            let mut app = App {
                tab: Tab::Home,
                practice: Practice::default(),
                saves: Saves::default(),
                runs: Runs::default(),
                sidebar,
                sidebar_error,
                editing_sidebar: false,
                bindings,
                keybind_error,
            };
            let task = app.navigate(tab);
            (app, task)
        },
        App::update,
        App::view,
    )
    .subscription(App::subscription)
    .title("Veyveytool")
    .window_size((1030.0, 700.0))
    .theme(|_: &App| theme())
    .run()
}

impl App {
    fn subscription(&self) -> Subscription<Message> {
        let keyboard = iced::event::listen_with(|event, status, _| match (event, status) {
            (
                iced::Event::Keyboard(keyboard::Event::KeyPressed {
                    key,
                    modifiers,
                    repeat: false,
                    ..
                }),
                iced::event::Status::Ignored,
            ) => Some(Message::KeyPressed(key, modifiers)),
            _ => None,
        });
        let practice = if self.practice.is_connected() {
            iced::time::every(Duration::from_millis(175))
                .map(|_| Message::Practice(practice::Message::Tick))
        } else {
            Subscription::none()
        };
        Subscription::batch([keyboard, practice])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Navigate(tab) => self.navigate(tab),
            Message::KeyPressed(key, modifiers) => self
                .bindings
                .find(key, modifiers)
                .map_or_else(Task::none, |tab| self.navigate(tab)),
            Message::CustomizeSidebar => {
                self.editing_sidebar = !self.editing_sidebar;
                Task::none()
            }
            Message::Sidebar(edit) => {
                match self.sidebar.edit(edit) {
                    Ok(sidebar) => {
                        self.sidebar = sidebar;
                        self.sidebar_error = None;
                    }
                    Err(error) => self.sidebar_error = Some(format!("{error:#}")),
                }
                Task::none()
            }
            Message::Practice(message) => self.practice.update(message).map(Message::Practice),
            Message::Saves(message) => self.saves.update(message).map(Message::Saves),
            Message::Runs(runs::Message::FindSave(name)) => {
                self.saves.find_backup(name);
                self.navigate(Tab::Saves)
            }
            Message::Runs(message) => {
                self.runs.update(message);
                Task::none()
            }
        }
    }

    fn navigate(&mut self, tab: Tab) -> Task<Message> {
        if self.tab == tab {
            return Task::none();
        }
        self.tab = tab;
        let enter = match tab {
            Tab::Home => Task::none(),
            Tab::Practice => {
                self.practice.scan();
                Task::none()
            }
            Tab::Saves => self.saves.refresh().map(Message::Saves),
            Tab::Runs => {
                self.runs.enter();
                Task::none()
            }
        };
        Task::batch([
            enter,
            iced::widget::operation::snap_to(CONTENT, scrollable::RelativeOffset::START),
        ])
    }

    fn view(&self) -> Element<'_, Message> {
        let links = self
            .sidebar
            .tabs()
            .iter()
            .copied()
            .filter(|tab| self.sidebar.visible(*tab))
            .fold(column![].spacing(4), |links, tab| {
                links.push(self.tab_button(tab))
            });
        let sidebar = container(
            column![
                text("veyveytool").size(22),
                rule::horizontal(1),
                links,
                Space::new().height(Fill),
            ]
            .spacing(18),
        )
        .width(216)
        .height(Fill)
        .padding(18)
        .style(|_| container::Style {
            background: Some(Background::Color(pane())),
            border: Border {
                color: line(),
                width: 1.0,
                ..Border::default()
            },
            ..container::Style::default()
        });
        let page = match self.tab {
            Tab::Home => self.home(),
            Tab::Practice => self.practice.view().map(Message::Practice),
            Tab::Saves => self.saves.view().map(Message::Saves),
            Tab::Runs => self.runs.view().map(Message::Runs),
        };
        let content = column![text(self.tab.label()).size(30), page]
            .spacing(24)
            .width(Fill);
        row![
            sidebar,
            scrollable(container(content).padding(28).width(Fill))
                .id(CONTENT)
                .width(Fill)
                .height(Fill)
        ]
        .height(Fill)
        .into()
    }

    fn tab_button(&self, tab: Tab) -> Element<'_, Message> {
        let active = tab == self.tab;
        let mut label = row![text(tab.label()).size(15), Space::new().width(Fill)];
        if let Some(shortcut) = self.bindings.for_tab(tab) {
            label = label.push(text(shortcut.to_string()).size(12));
        }
        button(label.align_y(iced::Center))
            .width(Fill)
            .padding([9, 12])
            .style(move |theme, status| {
                let mut style = button::text(theme, status);
                if active || status == button::Status::Hovered {
                    style.background = Some(Background::Color(if active {
                        Color::from_rgb8(43, 26, 34)
                    } else {
                        Color::from_rgb8(29, 29, 32)
                    }));
                }
                if active {
                    style.text_color = accent();
                }
                style
            })
            .on_press(Message::Navigate(tab))
            .into()
    }

    fn home(&self) -> Element<'_, Message> {
        let tools = self
            .sidebar
            .tabs()
            .iter()
            .copied()
            .filter(|tab| *tab != Tab::Home);
        let mut menu = column![].spacing(6).max_width(480);
        for tab in tools {
            let description = match tab {
                Tab::Practice => "Connect to a game and run Gubtool commands.",
                Tab::Saves => "Back up and restore saves with Bawa profiles.",
                Tab::Runs => "Track hit counts, splits and personal bests.",
                Tab::Home => continue,
            };
            menu = menu.push(
                button(column![text(tab.label()).size(18), text(description).size(14)].spacing(5))
                    .style(button::secondary)
                    .width(Fill)
                    .padding([12, 14])
                    .on_press(Message::Navigate(tab)),
            );
        }
        let mut view = column![
            menu,
            button(if self.editing_sidebar {
                "Done"
            } else {
                "Customize sidebar"
            })
            .on_press(Message::CustomizeSidebar),
        ]
        .spacing(16);
        if self.editing_sidebar {
            view = view.push(self.sidebar_editor());
        }
        for error in [&self.sidebar_error, &self.keybind_error]
            .into_iter()
            .flatten()
        {
            view = view.push(text(error).size(14));
        }
        view.into()
    }

    fn sidebar_editor(&self) -> Element<'_, Message> {
        let tabs = self.sidebar.tabs();
        let mut rows = column![].spacing(6).max_width(480);
        for (index, &tab) in tabs.iter().enumerate() {
            rows = rows.push(
                row![
                    text(tab.label()).width(Fill),
                    button("Up").on_press_maybe(
                        (index > 0).then_some(Message::Sidebar(Edit::Move(tab, -1)))
                    ),
                    button("Down").on_press_maybe(
                        (index + 1 < tabs.len()).then_some(Message::Sidebar(Edit::Move(tab, 1)))
                    ),
                    button(if self.sidebar.visible(tab) {
                        "Hide"
                    } else {
                        "Show"
                    })
                    .width(65)
                    .on_press_maybe(
                        (tab != Tab::Home).then_some(Message::Sidebar(Edit::Toggle(tab)))
                    ),
                ]
                .spacing(8)
                .align_y(iced::Center),
            );
        }
        rows.into()
    }
}

fn theme() -> Theme {
    Theme::custom(
        "Veyveytool",
        iced::theme::Palette {
            background: Color::from_rgb8(12, 12, 14),
            text: Color::from_rgb8(242, 239, 241),
            primary: accent(),
            success: Color::from_rgb8(143, 212, 177),
            warning: Color::from_rgb8(242, 204, 136),
            danger: Color::from_rgb8(255, 128, 140),
        },
    )
}

fn pane() -> Color {
    Color::from_rgb8(19, 19, 22)
}

fn line() -> Color {
    Color::from_rgb8(41, 39, 44)
}

fn accent() -> Color {
    Color::from_rgb8(246, 154, 192)
}
