use gubtool_bindings::{Game, bloodborne, darksouls1, darksouls2, darksouls3, eldenring};
use shared::{command::ToggleCommand, event_log::EventLogger};

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Toggle,
    Clear,
    Duplicates,
    Export,
    Exclude(u32),
}

pub struct Events {
    logger: Box<dyn EventLogger>,
    hook: &'static dyn ToggleCommand,
    enabled: bool,
}

impl Events {
    pub fn new(game: Game) -> Option<Self> {
        let (logger, hook): (Box<dyn EventLogger>, &dyn ToggleCommand) = match game {
            Game::DarkSouls1 => (
                Box::new(darksouls1::event::Ds1EventLogger::default()),
                &darksouls1::event::StartEventLogger,
            ),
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

    pub fn poll(&mut self) -> anyhow::Result<()> {
        self.enabled = self.hook.is()?;
        if self.enabled {
            self.logger.poll()?;
        }
        Ok(())
    }

    pub fn apply(&mut self, action: Action) -> anyhow::Result<String> {
        match action {
            Action::Toggle => self.logger.toggle_hook()?,
            Action::Clear => self.logger.clear()?,
            Action::Exclude(flag) => self.logger.exclude(flag),
            Action::Duplicates => self.logger.toggle_show_duplicates(),
            Action::Export => return Ok(format!("Exported to {}", self.logger.export()?)),
        }
        self.poll()?;
        Ok(String::new())
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn logger(&self) -> &dyn EventLogger {
        self.logger.as_ref()
    }
}
