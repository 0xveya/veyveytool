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
