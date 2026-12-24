//! Event flag logging with a durable history.
//!
//! The game crates' logger reads the game's event ring buffer; every poll moves its
//! new records into veyveytool's own history (so its 5000-record cap never
//! silently stops recording). The history keeps the newest
//! [`EVENT_HISTORY_LIMIT`] rows per game, is stored in `data.sqlite` as it
//! grows, and is loaded again when the game is attached later.
use std::sync::Arc;
use veyveytool_game::{command::ToggleCommand, event_log::EventLogger};
use veyveytool_games::{Game, bloodborne, darksouls1, darksouls2, darksouls3, eldenring};
pub use veyveytool_storage::{EVENT_HISTORY_LIMIT, EventRow};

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
    /// Reads the same records for the hit counter, which starts and stops on
    /// its own and leaves nothing out.
    watcher: Box<dyn EventLogger>,
    hook: &'static dyn ToggleCommand,
    /// The hit counter reads flags.
    watching: bool,
    /// The hook is in only for the hit counter; nothing goes into the history.
    borrowed: bool,
    enabled: bool,
    game: &'static str,
    history: Arc<Vec<EventRow>>,
    /// Why the history isn't being saved, once something failed.
    unsaved: Option<String>,
}

/// `HH:MM:SS` in local time for a row's timestamp.
pub fn clock(at_ms: i64) -> String {
    use chrono::{Local, TimeZone};
    Local
        .timestamp_millis_opt(at_ms)
        .single()
        .map(|t| t.format("%H:%M:%S").to_string())
        .unwrap_or_default()
}

/// `YYYY-MM-DD HH:MM` in local time.
pub fn date(at_ms: i64) -> String {
    use chrono::{Local, TimeZone};
    Local
        .timestamp_millis_opt(at_ms)
        .single()
        .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

/// Leaves out what was recorded until now.
fn skip(logger: &mut dyn EventLogger) -> anyhow::Result<()> {
    logger.poll()?;
    logger.event_log_mut().records.clear();
    Ok(())
}

impl Events {
    pub fn new(game: Game) -> Option<Self> {
        type New = fn() -> Box<dyn EventLogger>;
        let (new, hook): (New, &dyn ToggleCommand) = match game {
            Game::DarkSouls1 => (
                || Box::new(darksouls1::event::Ds1EventLogger::default()),
                &darksouls1::event::StartEventLogger,
            ),
            Game::DarkSouls2 => (
                || Box::new(darksouls2::event::Ds2EventLogger::default()),
                &darksouls2::event::StartEventLogger,
            ),
            Game::DarkSouls3 => (
                || Box::new(darksouls3::event::Ds3EventLogger::default()),
                &darksouls3::event::StartEventLogger,
            ),
            Game::Bloodborne => (
                || Box::new(bloodborne::event::BbEventLogger::default()),
                &bloodborne::event::StartEventLogger,
            ),
            Game::EldenRing => (
                || Box::new(eldenring::event::ErEventLogger::default()),
                &eldenring::event::StartEventLogger,
            ),
        };
        let game = crate::route::game_id(game);
        let (history, unsaved) = match veyveytool_storage::global()
            .and_then(|storage| storage.events(game, EVENT_HISTORY_LIMIT))
        {
            Ok(rows) => (rows, None),
            Err(error) => (Vec::new(), Some(format!("{error:#}"))),
        };
        // A flag may be set again without having been cleared.
        let mut watcher = new();
        watcher.toggle_show_duplicates();
        Some(Self {
            logger: new(),
            watcher,
            hook,
            watching: false,
            borrowed: false,
            enabled: false,
            game,
            history: Arc::new(history),
            unsaved,
        })
    }

    /// Read new events. Returns a message when saving the history failed for
    /// the first time (rows stay in memory either way).
    pub fn poll(&mut self) -> anyhow::Result<Option<String>> {
        self.enabled = self.hook.is()? && !self.borrowed;
        if !self.enabled {
            return Ok(None);
        }
        self.logger.poll()?;
        let fresh: Vec<EventRow> = self
            .logger
            .event_log_mut()
            .records
            .drain(..)
            .map(|r| EventRow {
                at_ms: r.time_stamp.timestamp_millis(),
                flag: r.event_id,
                state: r.state,
            })
            .collect();
        if fresh.is_empty() {
            return Ok(None);
        }
        let history = Arc::make_mut(&mut self.history);
        history.extend_from_slice(&fresh);
        if history.len() > EVENT_HISTORY_LIMIT {
            // Drop the oldest tenth at once, not one row per event.
            let excess = history.len() - EVENT_HISTORY_LIMIT + EVENT_HISTORY_LIMIT / 10;
            history.drain(..excess.min(history.len()));
        }
        let saved = veyveytool_storage::global().and_then(|s| s.append_events(self.game, &fresh));
        Ok(match saved {
            Err(error) if self.unsaved.is_none() => {
                let message = format!("{error:#}");
                self.unsaved = Some(message.clone());
                Some(format!("Event history isn't being saved: {message}"))
            }
            _ => None,
        })
    }

    pub fn apply(&mut self, action: Action) -> anyhow::Result<String> {
        let storage = veyveytool_storage::global();
        match action {
            Action::Toggle if self.watching => {
                // The hook stays in for the hit counter either way.
                self.borrowed = !self.borrowed;
                if !self.borrowed {
                    skip(self.logger.as_mut())?;
                }
            }
            Action::Toggle => self.logger.toggle_hook()?,
            Action::Clear => {
                self.logger.clear()?;
                // It may have started the game's own count again.
                skip(self.watcher.as_mut())?;
                self.history = Arc::new(Vec::new());
                storage?.clear_events(self.game)?;
            }
            Action::Exclude(flag) => {
                self.logger.exclude(flag);
                Arc::make_mut(&mut self.history).retain(|r| r.flag != flag);
                storage?.exclude_event(self.game, flag)?;
            }
            Action::Duplicates => self.logger.toggle_show_duplicates(),
            Action::Export => {
                let path = self.export()?;
                return Ok(format!("Exported to {}", path.display()));
            }
        }
        self.poll()?;
        Ok(String::new())
    }

    /// Write the history to `<data dir>/event_logs/<game>-events-<time>.log`
    /// (`HH:MM:SS flag STATE` lines, like the old Gubtool export).
    fn export(&self) -> anyhow::Result<std::path::PathBuf> {
        use std::io::Write;
        anyhow::ensure!(!self.history.is_empty(), "No events to export");
        let dir = veyveytool_storage::data_dir()?.join("event_logs");
        std::fs::create_dir_all(&dir)?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let path = dir.join(format!("{}-events-{stamp}.log", self.game));
        let mut file = std::io::BufWriter::new(std::fs::File::create(&path)?);
        for row in self.history.iter() {
            writeln!(
                file,
                "{} {:<10} {}",
                clock(row.at_ms),
                row.flag,
                if row.state { "TRUE" } else { "FALSE" }
            )?;
        }
        file.flush()?;
        Ok(path)
    }

    /// Starts or stops reading flags for the hit counter.
    pub fn watch(&mut self, on: bool) -> anyhow::Result<()> {
        if on == self.watching {
            return Ok(());
        }
        if on {
            let was_in = self.hook.is()?;
            anyhow::ensure!(
                !was_in || self.watcher.is_ours()?,
                "Another tool already reads the game's event flags"
            );
            if !was_in {
                self.hook.set(true)?;
            }
            self.borrowed = !was_in;
            self.watching = true;
            if let Err(error) = skip(self.watcher.as_mut()) {
                self.watch(false)?;
                return Err(error);
            }
        } else {
            if self.borrowed && self.watcher.is_ours()? {
                self.hook.set(false)?;
            }
            self.borrowed = false;
            self.watching = false;
        }
        Ok(())
    }

    /// The game is gone, and the hook with it.
    pub fn forget(&mut self) {
        self.watching = false;
        self.borrowed = false;
    }

    /// The flags set since the last call, each as often as it was.
    pub fn flags(&mut self) -> anyhow::Result<Vec<u32>> {
        if !self.watching {
            return Ok(Vec::new());
        }
        self.watcher.poll()?;
        Ok((self.watcher.event_log_mut().records.drain(..))
            .filter(|record| record.state)
            .map(|record| record.event_id)
            .collect())
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn logger(&self) -> &dyn EventLogger {
        self.logger.as_ref()
    }
    /// The whole history, oldest first (cheap to clone).
    pub fn history(&self) -> Arc<Vec<EventRow>> {
        self.history.clone()
    }
}
