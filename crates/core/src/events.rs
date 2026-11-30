use gubtool_bindings::{Game, bloodborne, darksouls2, darksouls3, eldenring};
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
    pub fn new(game: Game) -> Option<Self> {
        let (logger, hook): (Box<dyn EventLogger>, &dyn ToggleCommand) = match game {
            Game::DarkSouls1 => return None,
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
        Some(Self {
            logger,
            hook,
            enabled: false,
        })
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

    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn logger(&self) -> &dyn EventLogger {
        self.logger.as_ref()
    }
}

pub fn available(game: Game) -> bool {
    game != Game::DarkSouls1
}
