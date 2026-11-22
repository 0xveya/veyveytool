use gubtool_bindings::{Game, bloodborne, darksouls2, darksouls3, eldenring};
use iced::{
    Element, Fill,
    widget::{button, column, row, text},
};
use shared::{command::ToggleCommand, event_log::EventLogger};

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Toggle,
    Clear,
    Duplicates,
    Export,
}

pub struct Events {
    logger: Box<dyn EventLogger>,
    hook: &'static dyn ToggleCommand,
    enabled: bool,
}

impl Events {
    pub fn new(game: Game) -> Self {
        let (logger, hook): (Box<dyn EventLogger>, &dyn ToggleCommand) = match game {
            Game::DarkSouls2 => (
                Box::new(darksouls2::event::Ds2EventLogger::default()),
                &darksouls2::event::StartEventLogger,
            ),
            Game::DarkSouls3 => (
                Box::new(darksouls3::event::Ds3EventLogger::default()),
                &darksouls3::event::StartEventLogger,
            ),
            Game::Bloodborne => (
                Box::new(bloodborne::event::BbEventLogger::default()),
                &bloodborne::event::StartEventLogger,
            ),
            Game::EldenRing => (
                Box::new(eldenring::event::ErEventLogger::default()),
                &eldenring::event::StartEventLogger,
            ),
        };
        Self {
            logger,
            hook,
            enabled: false,
        }
    }

    pub fn poll(&mut self) {
        self.enabled = self.hook.is().unwrap_or_default();
        if self.enabled {
            let _ = self.logger.poll();
        }
    }

    pub fn apply(&mut self, action: Action) -> anyhow::Result<String> {
        match action {
            Action::Toggle => self.logger.toggle_hook()?,
            Action::Clear => self.logger.clear()?,
            Action::Duplicates => self.logger.toggle_show_duplicates(),
            Action::Export => return Ok(format!("Exported to {}", self.logger.export()?)),
        }
        self.poll();
        Ok(String::new())
    }

    pub fn view(&self, ready: bool) -> Element<'_, Action> {
        let has_entries = !self.logger.entries().is_empty();
        let label = if self.enabled {
            "Stop logging"
        } else {
            "Start logging"
        };
        let duplicates = if self.logger.is_show_duplicates() {
            "Hide duplicates"
        } else {
            "Show duplicates"
        };
        let mut view = column![
            row![
                button(label).on_press_maybe(ready.then_some(Action::Toggle)),
                button("Clear").on_press_maybe((ready && has_entries).then_some(Action::Clear)),
                button(duplicates).on_press_maybe(ready.then_some(Action::Duplicates)),
                button("Export").on_press_maybe((ready && has_entries).then_some(Action::Export)),
            ]
            .spacing(6)
            .wrap(),
        ]
        .spacing(9);
        if has_entries {
            view = view.push(row![
                text("Time").width(115),
                text("Flag").width(Fill),
                text("State").width(90)
            ]);
            for record in self.logger.entries().iter().rev().take(60) {
                view = view.push(row![
                    text(record.time_stamp.format("%H:%M:%S").to_string())
                        .size(14)
                        .width(115),
                    text(record.event_id.to_string()).size(14).width(Fill),
                    text(if record.state { "Set" } else { "Clear" })
                        .size(14)
                        .width(90),
                ]);
            }
        } else {
            view = view.push(text("No events recorded.").size(14));
        }
        view.into()
    }
}
