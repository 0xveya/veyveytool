use crate::{
    practice::{self, Practice},
    runs::{self, Runs},
    saves::{self, Saves},
};
use clap::ValueEnum;
use iced::{
    Background, Border, Color, Element, Fill, Subscription, Task, Theme,
    widget::{Space, button, column, container, row, rule, scrollable, text},
};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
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
}

#[derive(Clone, Debug)]
enum Message {
    Navigate(Tab),
    Practice(practice::Message),
    Saves(saves::Message),
    Runs(runs::Message),
}

pub fn run(tab: Tab) -> iced::Result {
    iced::application(
        move || {
            let mut app = App {
                tab: Tab::Home,
                practice: Practice::default(),
                saves: Saves::default(),
                runs: Runs::default(),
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
        if self.practice.is_connected() {
            iced::time::every(Duration::from_millis(175))
                .map(|_| Message::Practice(practice::Message::Tick))
        } else {
            Subscription::none()
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Navigate(tab) => self.navigate(tab),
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
        match tab {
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
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let links = Tab::value_variants()
            .iter()
            .copied()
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
                .width(Fill)
                .height(Fill)
        ]
        .height(Fill)
        .into()
    }

    fn tab_button(&self, tab: Tab) -> Element<'_, Message> {
        let active = tab == self.tab;
        button(text(tab.label()).size(15))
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
        let mut links = Tab::value_variants()
            .iter()
            .copied()
            .filter(|tab| *tab != Tab::Home)
            .peekable();
        if links.peek().is_none() {
            return text("Souls practice tools").into();
        }
        column(links.map(|tab| self.tab_button(tab)))
            .spacing(6)
            .max_width(360)
            .into()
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
