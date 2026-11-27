use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Location {
    pub tab: Tab,
    pub context: practice::Context,
    pub settings_section: Option<&'static str>,
}

impl App {
    pub(super) fn location(&self) -> Location {
        Location {
            tab: self.tab,
            context: self.practice.context(),
            settings_section: if self.tab == Tab::Settings {
                self.settings_section
            } else {
                None
            },
        }
    }

    pub(super) fn open_location(&mut self, location: Location) -> Task<Message> {
        if location.context.game != self.practice.game() && !self.practice.can_switch_game() {
            return Task::none();
        }
        self.palette = None;
        self.switch_context(location.context);
        self.tab = location.tab;
        self.settings_section = location.settings_section;
        if let Some(section) = location.settings_section {
            self.settings_landing = Some(std::time::Instant::now());
            return scroll_settings(section);
        }
        Task::none()
    }
}

struct Stop {
    location: Location,
    focus: Option<iced::widget::Id>,
}

#[derive(Default)]
pub(super) struct History {
    entries: Vec<Stop>,
    cursor: usize,
}

impl History {
    pub fn remember(&mut self, focus: Option<iced::widget::Id>) {
        if let Some(focus) = focus
            && let Some(stop) = self.entries.get_mut(self.cursor)
        {
            stop.focus = Some(focus);
        }
    }
    pub fn record(&mut self, location: Location) {
        if self
            .entries
            .get(self.cursor)
            .is_some_and(|stop| stop.location == location)
        {
            return;
        }
        self.entries.truncate(self.cursor + 1);
        self.entries.push(Stop {
            location,
            focus: None,
        });
        if self.entries.len() > 128 {
            self.entries.remove(0);
        }
        self.cursor = self.entries.len() - 1;
    }
}

impl App {
    pub(super) fn jump(&mut self, index: usize) -> Task<Message> {
        let Some(stop) = self.history.entries.get(index) else {
            return Task::none();
        };
        let location = stop.location;
        let focus = stop.focus.clone();
        if location.context.game != self.practice.game() && !self.practice.can_switch_game() {
            return Task::none();
        }
        self.history.cursor = index;
        let open = self.open_location(location);
        self.landing = Some(std::time::Instant::now());
        if let Some(focus) = focus
            && location.tab == Tab::Practice
        {
            if Practice::focus_label(location.context.game, location.context.section, &focus)
                .is_some()
            {
                self.landing = None;
            }
            return Task::batch([
                open,
                self.practice.restore_focus(focus).map(Message::Practice),
            ]);
        }
        open
    }

    pub(super) fn step_history(&mut self, backwards: bool) -> Task<Message> {
        let next = if backwards {
            self.history.cursor.checked_sub(1)
        } else {
            self.history
                .cursor
                .checked_add(1)
                .filter(|index| *index < self.history.entries.len())
        };
        next.map_or_else(Task::none, |index| self.jump(index))
    }

    pub(super) fn search_history(&mut self) -> Task<Message> {
        self.palette = Some(Palette::history(
            self.history
                .entries
                .iter()
                .enumerate()
                .rev()
                .map(|(index, stop)| {
                    let location = stop.location;
                    let label = if location.tab == Tab::Practice {
                        format!(
                            "{} · {}",
                            stop.focus
                                .as_ref()
                                .and_then(|id| Practice::focus_label(
                                    location.context.game,
                                    location.context.section,
                                    id
                                ))
                                .unwrap_or_else(|| location.context.section.label().into()),
                            location.context.game
                        )
                    } else {
                        location.settings_section.map_or_else(
                            || location.tab.label().into(),
                            |section| format!("Settings · {section}"),
                        )
                    };
                    let detail = if index == self.history.cursor {
                        "Current".into()
                    } else {
                        format!("Jump {}", index + 1)
                    };
                    (index, label, detail)
                }),
        ));
        iced::widget::operation::focus(palette::INPUT)
    }
}

pub(super) fn focused() -> Task<Option<iced::widget::Id>> {
    use iced::advanced::widget::{
        Operation,
        operation::{Focusable, Outcome},
    };
    #[derive(Default)]
    struct Focus(Option<iced::widget::Id>);
    impl Operation<Option<iced::widget::Id>> for Focus {
        fn traverse(
            &mut self,
            operate: &mut dyn FnMut(&mut dyn Operation<Option<iced::widget::Id>>),
        ) {
            operate(self);
        }
        fn focusable(
            &mut self,
            id: Option<&iced::widget::Id>,
            _: iced::Rectangle,
            state: &mut dyn Focusable,
        ) {
            if state.is_focused() {
                self.0 = id.cloned();
            }
        }
        fn finish(&self) -> Outcome<Option<iced::widget::Id>> {
            Outcome::Some(self.0.clone())
        }
    }
    iced::advanced::widget::operate(Focus::default())
}

pub(super) fn scroll_settings(section: &'static str) -> Task<Message> {
    use iced::advanced::widget::{
        Operation,
        operation::{Outcome, Scrollable},
    };
    struct Find {
        target: iced::widget::Id,
        top: f32,
        y: Option<f32>,
    }
    impl Operation<f32> for Find {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<f32>)) {
            operate(self);
        }
        fn container(&mut self, id: Option<&iced::widget::Id>, bounds: iced::Rectangle) {
            if id == Some(&self.target) {
                self.y = Some(bounds.y);
            }
        }
        fn scrollable(
            &mut self,
            id: Option<&iced::widget::Id>,
            bounds: iced::Rectangle,
            _: iced::Rectangle,
            _: iced::Vector,
            _: &mut dyn Scrollable,
        ) {
            if id == Some(&"app-page".into()) {
                self.top = bounds.y;
            }
        }
        fn finish(&self) -> Outcome<f32> {
            Outcome::Some((self.y.unwrap_or(self.top) - self.top - 14.0).max(0.0))
        }
    }
    iced::advanced::widget::operate(Find {
        target: format!("settings-{section}").into(),
        top: 0.0,
        y: None,
    })
    .then(|y| {
        iced::widget::operation::scroll_to(
            "app-page",
            scrollable::AbsoluteOffset {
                x: Some(0.0),
                y: Some(y),
            },
        )
    })
}
