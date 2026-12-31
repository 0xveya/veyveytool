//! Carries out requests on the game worker.
use super::{Request, Snapshot, SpawnJob, SpawnProgress, State};
use crate::{catalog, connection, domain::Section, events, library, utility};
use anyhow::{Context, Result, ensure};
use veyveytool_games::eldenring::flask;
use veyveytool_games::{Command, Game, attached, darksouls1, darksouls2};

impl State {
    pub(super) async fn apply(&mut self, request: Request) -> Result<String> {
        let acknowledgement = request.acknowledgement(self.game);
        match request {
            Request::Camera(_) | Request::OpenCamera { .. } => unreachable!(),
            Request::Game(game) => self.select_game(game)?,
            Request::Scan => {
                ensure!(self.snapshot.connection.is_none(), "Detach before scanning");
                self.snapshot.processes = connection::scan();
                if !(self.snapshot.processes.iter()).any(|process| process.game == self.game) {
                    return Ok(format!("{} isn't running", self.game));
                }
            }
            Request::Attach(pid) => self.attach(pid).await?,
            Request::Detach => self.detach()?,
            Request::CountHits(on) => {
                if self.snapshot.connection.is_some() {
                    self.hits.wanted = on;
                    self.poll_hits();
                }
            }
            Request::SaveSettings(game, settings) => {
                let is_playing =
                    self.game == game && self.snapshot.connection.is_some() && self.player_loaded();
                self.keeper.want(game, &settings, is_playing);
            }
            Request::Control {
                section,
                index,
                input,
                clear,
            } => self.control(section, index, &input, clear)?,
            Request::Increment {
                section,
                index,
                amount,
            } => self.increment(section, index, amount)?,
            Request::Library(action) => self.library(action).await?,
            Request::MapWarp(request) => {
                ensure!(
                    self.is_attached_to(request.game, request.expected_pid),
                    "Attach to the requested game process first"
                );
                self.map_warp(&request.target).await?;
            }
            Request::WatchMap(request) => {
                ensure!(
                    self.is_attached_to(request.game, request.expected_pid),
                    "Attach to the requested game process before observing its map"
                );
                request.validate()?;
                self.map_watches = request.watches;
                self.map_last_poll = None;
                self.snapshot.map = None;
                self.poll();
            }
            Request::Facts(reply) => {
                // Whoever asked can do without.
                if let Ok(facts) = self.facts() {
                    let _ = reply.send(facts);
                }
            }
            Request::Event(action) => {
                self.ensure_attached()?;
                return self
                    .events
                    .as_mut()
                    .context("Event logging is unavailable for this game")?
                    .apply(action);
            }
            Request::Utility(tool, index) => {
                self.ensure_attached()?;
                ensure!(self.flask.is_none(), "Finish the flask dialog first");
                self.ensure_ready()?;
                utility::open(self.game, tool, index)?;
            }
            Request::ErFlask(action) => self.open_flask(action)?,
            Request::CancelSpawn => self.cancel_spawn(),
            Request::Fights(action) => self.fights.apply(action)?,
            Request::StartupSpawn(game, change) => return self.startup_spawn(game, change),
            Request::Preset(game, command) => return self.preset(game, command),
            Request::Ds1Practice(action) => {
                ensure!(
                    self.game == Game::DarkSouls1
                        || matches!(action, crate::ds1_practice::Action::Shortcuts(_)),
                    "Select Dark Souls Remastered first"
                );
                let control = match &action {
                    crate::ds1_practice::Action::Toggle(preference) => preference.control(),
                    _ => None,
                };
                let result = self.practice(action).await;
                self.snapshot.ds1_settings = self.ds1.settings.clone();
                result?;
                if let Some(control) = control {
                    self.keeper.by_hand(self.game, control);
                }
                self.snapshot.ds1_event = self.ds1.last_event;
                return Ok(self.ds1.notice.take().unwrap_or(acknowledgement));
            }
            Request::SelectDestination {
                game,
                library,
                index,
            } => self.select_destination(game, library, index)?,
            #[cfg(feature = "launch")]
            Request::LaunchGame {
                game,
                ignore_missing,
            } => return self.start_game(game, ignore_missing, None, None),
            #[cfg(feature = "launch")]
            Request::StopGame(game) => return self.stop_game(game).await,
            #[cfg(feature = "launch")]
            Request::RestartGame {
                game,
                ignore_missing,
            } => return self.restart_game(game, ignore_missing, None).await,
            #[cfg(feature = "launch")]
            Request::UpdateLaunchConfig(game, options) => {
                return self.update_launch_config(game, options);
            }
            #[cfg(feature = "launch")]
            Request::RefreshLaunchDiscovery => {
                self.refresh_launch_discovery();
                return Ok(String::new());
            }
            #[cfg(feature = "launch")]
            Request::DismissLaunchIssues => {
                self.dismiss_launch_issues();
                return Ok(String::new());
            }
            #[cfg(feature = "launch")]
            Request::Mods(action) => return self.apply_mod_request(action),
            Request::External {
                command,
                reply,
                cancelled,
                deadline,
            } => {
                let name = command.name.clone();
                let result = self
                    .external(command, cancelled, deadline)
                    .await
                    .map_err(|error| format!("{error:#}"));
                let _ = reply.send(result.clone());
                // Agent queries ("@state") are not hotkeys and do not flash.
                let failed = result.as_ref().err().cloned();
                if !name.starts_with('@')
                    && (failed.is_none() || name == crate::fights::hotkey::COMMAND)
                {
                    let sequence = self
                        .snapshot
                        .hotkey
                        .as_ref()
                        .map_or(0, |last| last.sequence + 1);
                    self.snapshot.hotkey = Some(super::HotkeyRun {
                        sequence,
                        name,
                        failed,
                    });
                }
                result.map_err(anyhow::Error::msg)?;
            }
            Request::RepeatAct(act) => {
                self.ensure_attached()?;
                crate::target::repeat_act(self.game, act)?;
            }
            Request::ForcePhase(name) => {
                self.ensure_attached()?;
                self.ensure_ready()?;
                crate::target::force_phase(self.game, name)?;
            }
            Request::Covenant(value) => {
                ensure!(
                    self.snapshot.connection.is_some() && self.game == Game::DarkSouls2,
                    "Attach to Dark Souls II first"
                );
                darksouls2::covenant::Covenant.set(
                    darksouls2::covenant::CovenantKind::try_from(value)
                        .map_err(|()| anyhow::anyhow!("Choose a valid covenant"))?,
                )?;
            }
        }
        Ok(acknowledgement)
    }

    fn ensure_attached(&self) -> Result<()> {
        ensure!(self.snapshot.connection.is_some(), "Attach to a game first");
        Ok(())
    }

    fn is_attached_to(&self, game: crate::maps::GameEdition, pid: u32) -> bool {
        self.snapshot.connection.is_some()
            && self.game == game.backend()
            && self.snapshot.pid == Some(pid)
    }

    pub(super) fn select_game(&mut self, game: Game) -> Result<()> {
        ensure!(
            self.snapshot.connection.is_none(),
            "Detach before switching games"
        );
        self.map_watches.clear();
        self.map_last_poll = None;
        self.game = game;
        #[cfg(feature = "launch")]
        let launch = std::mem::take(&mut self.snapshot.launch);
        self.snapshot = Snapshot {
            revision: self.snapshot.revision,
            game: Some(game),
            #[cfg(feature = "launch")]
            launch,
            ..Snapshot::default()
        };
        self.snapshot.ds1_settings = self.ds1.settings.clone();
        self.snapshot.startup_spawn = crate::startup_spawn::Settings::load()?;
        self.snapshot.presets = library::presets::Shelves::load().unwrap_or_default();
        self.events = events::Events::new(game);
        if let Some(events) = &self.events {
            self.snapshot.events = events.history();
        }
        self.snapshot.search = Some(std::sync::Arc::new(crate::search::Index::new(game)));
        self.refresh_values();
        Ok(())
    }

    async fn attach(&mut self, pid: u32) -> Result<()> {
        self.attach_with_options(pid, veyveytool_games::AttachOptions::default())
            .await
    }

    pub(super) async fn attach_with_options(
        &mut self,
        pid: u32,
        options: veyveytool_games::AttachOptions,
    ) -> Result<()> {
        ensure!(self.camera.is_none(), "Close the camera preview first");
        ensure!(
            self.snapshot.connection.is_none(),
            "Already attached to a game"
        );
        let (label, failed) = connection::connect_with_options(self.game, pid, options)
            .await
            .map_err(anyhow::Error::msg)?;
        #[cfg(feature = "overlay")]
        crate::game_overlay::come_back(self.game);
        self.snapshot.connection = Some(label);
        self.snapshot.pid = Some(pid);
        self.map_watches.clear();
        self.snapshot.map = None;
        self.map_last_poll = None;
        if self.game == Game::DarkSouls1 {
            veyveytool_game::command::ToggleCommand::set(
                &darksouls1::target::SaveTargetHook,
                self.ds1.settings.target_polling,
            )?;
        }
        self.ds1.reset();
        self.poll();
        // It is attached, only this has to be said.
        failed.map_or(Ok(()), |failed| Err(failed.into()))
    }

    /// An error tells what's still in the game, which is let go of either way.
    pub(super) fn detach(&mut self) -> Result<()> {
        self.flask = None;
        self.map_watches.clear();
        self.map_last_poll = None;
        self.snapshot.map = None;
        self.cancel_spawn();
        let problems = self.let_go();
        // Takes its hook out while the game is still attached.
        self.damage = None;
        self.fights.release();
        #[cfg(feature = "overlay")]
        crate::practice_status::leave(self.game);
        attached::detach();
        self.ds1.reset();
        self.snapshot.connection = None;
        self.snapshot.ds1_ready = false;
        self.snapshot.pid = None;
        self.snapshot.target = None;
        self.snapshot.player_effects.clear();
        self.snapshot.values.clear();
        self.refresh_running_games();
        ensure!(
            problems.is_empty(),
            "Detached, but not cleanly. {}",
            problems.join(". ")
        );
        Ok(())
    }

    fn control(&mut self, section: Section, index: usize, input: &str, clear: bool) -> Result<()> {
        // Attach options are chosen before attaching.
        if section != Section::AttachOptions {
            self.ensure_attached()?;
        }
        let command = catalog::controls(self.game, section)
            .get(index)
            .context("Choose a control")?;
        if self.game == Game::DarkSouls1 {
            self.ds1.execute_control(command, input, clear)?;
        } else {
            connection::execute(command, input, clear)?;
        }
        if let Some(key) = command.key() {
            self.keeper.by_hand(self.game, key);
        }
        self.refresh_values();
        Ok(())
    }

    fn increment(&mut self, section: Section, index: usize, amount: i32) -> Result<()> {
        self.ensure_attached()?;
        self.ensure_ready()?;
        let Some(Command::Stat(command)) = catalog::controls(self.game, section).get(index) else {
            anyhow::bail!("Choose a stat");
        };
        command.increment(amount)?;
        self.refresh_values();
        Ok(())
    }

    async fn library(&mut self, action: library::Action) -> Result<()> {
        use library::Library::{Bosses, Categories, Checkpoints};
        ensure!(
            self.snapshot.connection.is_some() && action.game == self.game,
            "Attach to the selected game first"
        );
        self.ensure_ready()?;
        if action.game == Game::DarkSouls1 {
            match action.library {
                Categories => return self.spawn_category(action.index),
                Bosses | Checkpoints => {
                    self.ds1
                        .begin_transition(!library::ds1_warp_waits_for_load(
                            action.library,
                            action.index,
                        )?)?;
                }
                _ => {}
            }
        }
        let result = library::execute(action).await;
        if result.is_err() {
            self.ds1.transition_failed();
        }
        result
    }

    /// Queue a Dark Souls category; the spawn ticker works through it.
    fn spawn_category(&mut self, index: usize) -> Result<()> {
        ensure!(
            !self.snapshot.spawn_progress.running,
            "A category spawn is already running"
        );
        let requests = library::ds1_category_requests(index)?;
        self.snapshot.spawn_progress = SpawnProgress {
            done: 0,
            total: requests.len(),
            running: true,
        };
        self.spawn_job = Some(SpawnJob {
            next: std::time::Instant::now(),
            requests: requests.into(),
        });
        Ok(())
    }

    fn ensure_elden_ring(&self) -> Result<()> {
        ensure!(
            self.snapshot.connection.is_some() && self.game == Game::EldenRing,
            "Attach to Elden Ring first"
        );
        Ok(())
    }

    fn open_flask(&mut self, action: flask::Action) -> Result<()> {
        self.ensure_elden_ring()?;
        ensure!(self.flask.is_none(), "Finish the flask dialog first");
        self.flask = action.begin()?;
        Ok(())
    }

    fn ensure_attached_to(&self, game: Game) -> Result<()> {
        ensure!(
            self.snapshot.connection.is_some() && self.game == game,
            "Attach to {game} first"
        );
        self.ensure_ready()
    }

    fn preset(&mut self, game: Game, command: library::presets::Command) -> Result<String> {
        use library::presets::{Command, Edit, Presets, Shelf, Shelves};
        match command {
            Command::Edit(edit) => {
                let (presets, message) = library::presets::update(game, edit)?;
                self.snapshot.presets.set(game, presets);
                self.presets_modified = Shelves::modified();
                Ok(message)
            }
            Command::SavePosition(name) => {
                self.ensure_attached_to(game)?;
                let edit = Edit::AddPosition(name, library::presets::here(game)?);
                self.preset(game, Command::Edit(edit))
            }
            Command::Run(kind, name) => {
                self.ensure_attached_to(game)?;
                let presets = Presets::load(game)?;
                let message = presets.run(Shelf { game, kind }, &name)?;
                self.snapshot.presets.set(game, presets);
                Ok(message)
            }
        }
    }

    fn select_destination(
        &mut self,
        game: Game,
        library: library::Library,
        index: usize,
    ) -> Result<()> {
        use library::Library::{Bosses, Checkpoints};
        ensure!(
            game == self.game && matches!(library, Bosses | Checkpoints),
            "Select travel for the current game"
        );
        ensure!(
            index < library::entry_count(game, library),
            "Choose a destination"
        );
        if game == Game::DarkSouls1 {
            self.ds1_destination = Some((library, index));
        }
        Ok(())
    }

    pub(super) fn startup_spawn(
        &mut self,
        game: Game,
        change: crate::startup_spawn::Change,
    ) -> Result<String> {
        let settings = crate::startup_spawn::update(game, change)?;
        let message = crate::startup_spawn::describe(game, settings.get(game));
        self.snapshot.startup_spawn = settings;
        self.startup_spawn_modified = crate::startup_spawn::Settings::modified();
        Ok(message)
    }

    pub(super) async fn practice(&mut self, action: crate::ds1_practice::Action) -> Result<()> {
        if matches!(action, crate::ds1_practice::Action::WarpSelected) {
            let (library, index) = self
                .ds1_destination
                .context("Choose a destination in Travel first")?;
            ensure!(
                self.snapshot.connection.is_some(),
                "Attach to the game first"
            );
            self.ds1
                .begin_transition(!library::ds1_warp_waits_for_load(library, index)?)?;
            let result = library::execute(library::Action {
                game: self.game,
                library,
                index,
                operation: library::Operation::Warp,
                quantity: String::new(),
                upgrade: String::new(),
                modifier: None,
                affinity: None,
            })
            .await;
            if result.is_err() {
                self.ds1.transition_failed();
            }
            result
        } else {
            if matches!(action, crate::ds1_practice::Action::RepeatAct(Some(_))) {
                self.ds1.ensure_target()?;
            }
            self.ds1.apply(action)
        }
    }

    pub(super) async fn map_warp(&mut self, target: &crate::maps::warp::WarpTarget) -> Result<()> {
        self.ensure_ready()?;
        crate::maps::warp::validate(self.game.into(), target)?;
        self.snapshot.map = None;
        self.map_last_poll = None;
        if self.game == Game::DarkSouls1 {
            self.ds1
                .begin_transition(!crate::maps::warp::ds1_waits_for_load(target)?)?;
        }
        if let Err(error) = crate::maps::warp::execute(self.game.into(), target).await {
            self.ds1.transition_failed();
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
