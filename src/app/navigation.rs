use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Location {
    pub tab: Tab,
    pub context: practice::Context,
}

impl App {
    pub(super) fn location(&self) -> Location {
        Location {
            tab: self.tab,
            context: self.practice.context(),
        }
    }

    pub(super) fn open_location(&mut self, location: Location) -> Task<Message> {
        if location.context.game != self.practice.game() && !self.practice.can_switch_game() {
            return Task::none();
        }
        self.palette = None;
        self.switch_context(location.context);
        self.tab = location.tab;
        Task::none()
    }
}

#[derive(Default)]
pub(super) struct History {
    entries: Vec<Location>,
    cursor: usize,
}

impl History {
    pub fn record(&mut self, location: Location) {
        if self.entries.get(self.cursor) == Some(&location) {
            return;
        }
        self.entries.truncate(self.cursor + 1);
        self.entries.push(location);
        if self.entries.len() > 128 {
            self.entries.remove(0);
        }
        self.cursor = self.entries.len() - 1;
    }
}

impl App {
    pub(super) fn jump(&mut self, index: usize) -> Task<Message> {
        let Some(&location) = self.history.entries.get(index) else {
            return Task::none();
        };
        if location.context.game != self.practice.game() && !self.practice.can_switch_game() {
            return Task::none();
        }
        self.history.cursor = index;
        self.open_location(location)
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
                .map(|(index, location)| {
                    let label = if location.tab == Tab::Practice {
                        format!(
                            "{} · {}",
                            location.context.section.label(),
                            location.context.game
                        )
                    } else {
                        location.tab.label().into()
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
