//! Service-side game launch, mod set management, auto-attach watcher,
//! stop/restart, and failure log reporting.

use super::State;
use crate::{
    connection,
    launch::{
        self, Active, DiscoveryCache, GameLaunchOptions, IpcLaunch, IpcModOverride, IssueKind,
        LaunchGame, LaunchIssue, PendingIssues, Phase, WAIT_TIMEOUT, build_plan_with_override,
        read_failure_log, spawn_plan, stop_process, validate_plan,
    },
    mods::{
        self, HostState, SetKind, build_mod_override, check_set, default_isolated_save_name,
        import_mod_path,
    },
};
use anyhow::{Context, Result, bail, ensure};
use std::{path::Path, sync::Arc, time::Instant};
use tokio::sync::watch;
use veyveytool_games::AttachOptions;

impl State {
    pub(super) fn refresh_launch_discovery(&mut self) {
        self.snapshot.launch.discovery = Arc::new(DiscoveryCache::probe());
        self.look_for_mods();
    }

    pub(super) fn look_for_mods(&mut self) {
        let launch = &self.snapshot.launch;
        self.mods_look = Some(mods::look(&launch.discovery.steam, &launch.mods.config));
    }

    /// Take over what a look at the folders found. Returns whether it was done.
    pub(super) fn take_mods_look(&mut self) -> bool {
        let Some(Ok(mut found)) = self.mods_look.as_ref().map(|look| look.try_recv()) else {
            return false;
        };
        self.mods_look = None;
        self.snapshot.launch.mods.suggestions = std::mem::take(&mut found.suggestions);
        let mut config = self.snapshot.launch.mods.config.clone();
        if found.update(&mut config)
            && let Err(error) = self.save_mods_config(config)
        {
            self.snapshot.notify(format!("{error:#}"), true);
        }
        self.report_mods();
        true
    }

    /// Show `config` and what there is to say about the chosen mods.
    pub(super) fn set_mods(&mut self, config: mods::ModsConfig) {
        self.snapshot.launch.mods.config = config;
        self.report_mods();
    }

    pub(super) fn report_mods(&mut self) {
        let launch = &self.snapshot.launch;
        let is_offline = launch.discovery.steam.is_offline();
        let reports = LaunchGame::ALL
            .into_iter()
            .filter_map(|game| {
                let set = launch.mods.config.active_for(game)?;
                let options = launch.config.for_game(game);
                let folder = game_folder(&launch.discovery, game, &options);
                let report = mods::Report {
                    checks: check_set(set, folder, &options, is_offline),
                    clashes: mods::find_clashes(set),
                };
                Some((game, report))
            })
            .collect();
        self.snapshot.launch.mods.reports = reports;
    }

    /// Update the set of running games detected on the machine. Returns `true`
    /// only when the set actually changed.
    pub(super) fn refresh_running_games(&mut self) -> bool {
        let mut running = std::collections::BTreeSet::new();
        for process in connection::scan() {
            if let Some(lg) = LaunchGame::from_practice_game(process.game) {
                running.insert(lg);
            }
        }
        if let Some(active) = &self.active_launch
            && active.attached_pid.is_some_and(connection::is_running)
        {
            running.insert(active.game);
        }
        if running == self.snapshot.launch.running_games {
            return false;
        }
        self.snapshot.launch.running_games = running;
        true
    }

    pub(super) fn update_launch_config(
        &mut self,
        game: LaunchGame,
        options: GameLaunchOptions,
    ) -> Result<String> {
        let mut config = self.snapshot.launch.config.clone();
        config.set_game(game, options);
        launch::save(&config)?;
        self.snapshot.launch.config = launch::load().unwrap_or(config);
        self.launch_modified = launch::modified();
        self.report_mods();
        if self
            .snapshot
            .launch
            .pending_issues
            .as_ref()
            .is_some_and(|p| p.game == game)
        {
            self.snapshot.launch.pending_issues = None;
        }
        Ok(String::new())
    }

    pub(super) fn dismiss_launch_issues(&mut self) {
        self.snapshot.launch.pending_issues = None;
    }

    fn save_mods_config(&mut self, config: mods::ModsConfig) -> Result<()> {
        mods::save(&config)?;
        self.set_mods(config);
        self.mods_modified = mods::modified();
        Ok(())
    }

    pub(super) fn apply_mod_request(&mut self, action: mods::ModRequest) -> Result<String> {
        match action {
            mods::ModRequest::Select { game, set_id } => self.select_mod_set(game, set_id),
            mods::ModRequest::AddPath { game, path } => self.add_mod_path(game, &path),
            mods::ModRequest::ToggleEntry { set_id, entry_id } => {
                self.toggle_mod_entry(&set_id, &entry_id)
            }
            mods::ModRequest::ReorderEntry { set_id, from, to } => {
                self.reorder_mod_entry(&set_id, from, to)
            }
            mods::ModRequest::SetIsolatedSave { set_id, enabled } => {
                self.set_mod_isolated_save(&set_id, enabled)
            }
            mods::ModRequest::RemoveSet { set_id } => self.remove_mod_set(&set_id),
            mods::ModRequest::Look => {
                self.look_for_mods();
                Ok(String::new())
            }
            mods::ModRequest::ClearError => {
                self.snapshot.launch.mods.last_error = None;
                self.snapshot.launch.mods.notice = None;
                Ok(String::new())
            }
        }
    }

    fn select_mod_set(&mut self, game: LaunchGame, set_id: Option<String>) -> Result<String> {
        let mut config = self.snapshot.launch.mods.config.clone();
        if let Some(id) = &set_id {
            config.move_first(id);
        }
        config.set_active(game, set_id);
        self.save_mods_config(config)?;
        self.snapshot.launch.mods.last_error = None;
        self.snapshot.launch.mods.notice = None;
        self.snapshot.launch.pending_issues = None;
        Ok(String::new())
    }

    pub(super) fn add_mod_path(&mut self, game: LaunchGame, path: &Path) -> Result<String> {
        self.snapshot.launch.mods.notice = None;
        let set = match import_mod_path(path, game) {
            Ok(set) => set,
            Err(reason) => {
                self.snapshot.launch.mods.last_error = Some(reason.clone());
                bail!("{reason}");
            }
        };
        let (id, for_game) = (set.id.clone(), set.game);
        let message = format!("Added {} ({})", set.name, set.summary);
        let mut config = self.snapshot.launch.mods.config.clone();
        match config.get_mut(&id) {
            Some(known) => mods::merge(known, set),
            None => _ = config.upsert_set(set),
        }
        config.move_first(&id);
        config.set_active(for_game, Some(id));
        self.save_mods_config(config)?;
        self.look_for_mods();
        self.snapshot.launch.mods.last_error = None;
        self.snapshot.launch.mods.notice =
            (for_game != game).then(|| format!("Made for {}, added there", for_game.label()));
        self.snapshot.launch.pending_issues = None;
        Ok(message)
    }

    pub(super) fn toggle_mod_entry(&mut self, set_id: &str, entry_id: &str) -> Result<String> {
        let mut config = self.snapshot.launch.mods.config.clone();
        let set = config
            .get_mut(set_id)
            .with_context(|| format!("Mod set {set_id:?} not found"))?;
        let entry = set
            .entries
            .iter_mut()
            .find(|e| e.id == entry_id)
            .with_context(|| format!("Mod entry {entry_id:?} not found"))?;
        entry.enabled = !entry.enabled;
        self.save_mods_config(config)?;
        self.snapshot.launch.pending_issues = None;
        Ok(String::new())
    }

    pub(super) fn reorder_mod_entry(
        &mut self,
        set_id: &str,
        from: usize,
        to: usize,
    ) -> Result<String> {
        let mut config = self.snapshot.launch.mods.config.clone();
        let set = config
            .get_mut(set_id)
            .with_context(|| format!("Mod set {set_id:?} not found"))?;
        set.move_entry(from, to);
        self.save_mods_config(config)?;
        self.snapshot.launch.pending_issues = None;
        Ok(String::new())
    }

    pub(super) fn set_mod_isolated_save(&mut self, set_id: &str, enabled: bool) -> Result<String> {
        let mut config = self.snapshot.launch.mods.config.clone();
        let set = config
            .get_mut(set_id)
            .with_context(|| format!("Mod set {set_id:?} not found"))?;
        set.isolated_save = if enabled {
            Some(default_isolated_save_name(&set.name))
        } else {
            None
        };
        self.save_mods_config(config)?;
        Ok(String::new())
    }

    pub(super) fn remove_mod_set(&mut self, set_id: &str) -> Result<String> {
        let mut config = self.snapshot.launch.mods.config.clone();
        if config.remove_set(set_id) {
            self.save_mods_config(config)?;
            self.snapshot.launch.pending_issues = None;
        }
        Ok(String::new())
    }

    pub(super) fn start_game(
        &mut self,
        game: LaunchGame,
        ignore_missing: bool,
        auto_attach_override: Option<bool>,
        mod_override: Option<IpcModOverride>,
    ) -> Result<String> {
        if let Some(active) = &mut self.active_launch {
            ensure!(
                active.running.child.try_wait()?.is_some()
                    && !active.attached_pid.is_some_and(connection::is_running),
                "{} is already starting or running",
                active.game.label()
            );
            self.active_launch = None;
        }
        self.refresh_launch_discovery();
        let config = &self.snapshot.launch.mods.config;
        let active_set = mods::for_launch(config, game, mod_override.as_ref())?;
        let mut options = self.snapshot.launch.config.for_game(game);
        let is_managed_mods = active_set
            .as_ref()
            .is_some_and(|s| s.kind == SetKind::Managed);
        let is_seamless_coop = active_set
            .as_ref()
            .is_some_and(|s| s.kind == SetKind::SeamlessCoop);

        // Managed mods always run offline without Easy Anti-Cheat.
        if is_managed_mods {
            options.offline_no_eac = true;
        }

        // Seamless Co-op talks to its own servers by design: never attach
        // practice cheats to it automatically unless explicitly requested.
        let auto_attach = if is_seamless_coop {
            auto_attach_override.unwrap_or(false) && options.can_attach(game)
        } else {
            auto_attach_override.unwrap_or(options.auto_attach) && options.can_attach(game)
        };
        ensure!(
            !auto_attach || self.snapshot.connection.is_none(),
            "Detach before launching another practice game"
        );
        let already_running = game
            .practice_game()
            .is_some_and(|pg| connection::scan().iter().any(|process| process.game == pg));

        let mut issues = validate_plan(
            game,
            &options,
            &self.snapshot.launch.discovery.steam,
            &self.snapshot.launch.discovery.tools,
            self.snapshot.launch.discovery.steam_running,
            already_running,
        );

        let game_dir = game_folder(&self.snapshot.launch.discovery, game, &options);
        let mut checks = Vec::new();
        if let Some(set) = &active_set {
            let is_offline = self.snapshot.launch.discovery.steam.is_offline();
            checks = check_set(set, game_dir, &options, is_offline);
            checks.retain(|chk| !chk.kind.is_note() && !set.has_accepted(chk));
            issues.extend(checks.iter().map(|chk| LaunchIssue {
                kind: IssueKind::ModCheck,
                message: chk.message.clone(),
                can_continue_without: chk.can_continue,
            }));
        }

        let fatal: Vec<_> = issues
            .iter()
            .filter(|i| !i.can_continue_without)
            .cloned()
            .collect();
        if !fatal.is_empty() {
            self.snapshot.launch.pending_issues = None;
            let msg = fatal
                .iter()
                .map(|i| i.message.as_str())
                .collect::<Vec<_>>()
                .join("; ");
            self.snapshot.launch.phase = Phase::Failed;
            self.snapshot.launch.game = Some(game);
            self.snapshot.launch.error = Some(msg.clone());
            self.snapshot.launch.log_tail = None;
            bail!("{msg}");
        }

        if !issues.is_empty() && !ignore_missing {
            let summary = issues
                .iter()
                .map(|i| i.message.as_str())
                .collect::<Vec<_>>()
                .join("; ");
            self.snapshot.launch.pending_issues = Some(PendingIssues {
                game,
                issues,
                restart: false,
            });
            return Ok(summary);
        }

        let (launch_override, mod_log_path) = if let Some(set) = &active_set {
            let mut config = self.snapshot.launch.mods.config.clone();
            if mods::accept(&mut config, set, &checks) {
                self.save_mods_config(config)?;
            }
            mods::keep_textures(set)?;
            build_mod_override(
                game,
                set,
                &options,
                &self.snapshot.launch.discovery.steam,
                ignore_missing,
            )?
        } else {
            (None, None)
        };

        let plan = build_plan_with_override(
            game,
            &options,
            &self.snapshot.launch.discovery.steam,
            &self.snapshot.launch.discovery.tools,
            ignore_missing,
            launch_override.as_ref(),
        )?;

        self.snapshot.launch.pending_issues = None;
        self.snapshot.launch.error = None;
        self.snapshot.launch.log_tail = None;
        self.snapshot.launch.game = Some(game);
        self.snapshot.launch.pid = None;
        self.snapshot.launch.phase = Phase::Starting;

        let running = match spawn_plan(&plan) {
            Ok(running) => running,
            Err(error) => {
                let msg = format!("{error:#}");
                self.snapshot.launch.phase = Phase::Failed;
                self.snapshot.launch.error = Some(msg.clone());
                self.snapshot.launch.log_tail = read_launch_and_mod_logs(
                    &plan.log_path,
                    plan.proton_log_path.as_deref(),
                    mod_log_path.as_deref(),
                    None,
                );
                return Err(error);
            }
        };

        if let Some(pg) = game.practice_game()
            && self.game != pg
            && self.snapshot.connection.is_none()
        {
            let _ = self.select_game(pg);
        }

        if let Some(ws_id) = options.workspace_id {
            let next_seq = self
                .snapshot
                .launch
                .open_workspace
                .map_or(1, |(seq, _)| seq + 1);
            self.snapshot.launch.open_workspace = Some((next_seq, ws_id));
        }

        self.snapshot.launch.phase = if auto_attach {
            Phase::WaitingForGame
        } else {
            Phase::Running
        };
        self.active_launch = Some(Active {
            game,
            running,
            auto_attach,
            skip_logos: options.skip_logos && game.supports_logo_skip(),
            attached_pid: None,
            retry_after: None,
            last_attach_error: None,
            mod_look_at: mod_log_path.is_some().then(Instant::now),
            mod_log_path,
            deadline: Instant::now() + WAIT_TIMEOUT,
        });

        let mod_suffix = active_set
            .as_ref()
            .map(|s| format!(" with {}", s.name))
            .unwrap_or_default();
        let note = if plan.skipped.is_empty() {
            format!("Starting {}{}", game.label(), mod_suffix)
        } else {
            format!(
                "Starting {}{} (without {})",
                game.label(),
                mod_suffix,
                plan.skipped.join(", ")
            )
        };
        Ok(note)
    }

    pub(super) async fn stop_game(&mut self, game: LaunchGame) -> Result<String> {
        if let Some(pg) = game.practice_game()
            && self.game == pg
            && self.snapshot.connection.is_some()
        {
            let _ = self.stop_camera().await;
            let _ = self.detach();
        }
        let was_busy =
            self.snapshot.launch.game == Some(game) && self.snapshot.launch.phase.is_busy();
        let mut active = self.active_launch.take_if(|a| a.game == game);
        let pid = active
            .as_ref()
            .and_then(|a| a.attached_pid)
            .filter(|pid| connection::is_running(*pid))
            .or_else(|| launch::game_process(game).map(|p| p.pid.as_u32()));
        ensure!(
            pid.is_some() || active.is_some(),
            "{} is not running",
            game.label()
        );
        tokio::task::spawn_blocking(move || {
            stop_process(pid, active.as_mut().map(|a| &mut a.running));
        })
        .await?;
        if self.snapshot.launch.game == Some(game) {
            self.snapshot.launch.phase = Phase::Idle;
            self.snapshot.launch.pid = None;
            self.snapshot.launch.pending_issues = None;
            self.snapshot.launch.error = None;
            self.snapshot.launch.log_tail = None;
        }
        self.refresh_running_games();
        Ok(if was_busy {
            format!("Canceled starting {}", game.label())
        } else {
            format!("Stopped {}", game.label())
        })
    }

    pub(super) async fn restart_game(
        &mut self,
        game: LaunchGame,
        ignore_missing: bool,
        mod_override: Option<IpcModOverride>,
    ) -> Result<String> {
        self.stop_game(game).await?;
        tokio::time::sleep(std::time::Duration::from_millis(350)).await;
        self.start_game(game, ignore_missing, None, mod_override)
    }

    pub(super) fn launch_is_waiting(&self) -> bool {
        self.active_launch.as_ref().is_some_and(|a| {
            a.auto_attach
                && a.attached_pid.is_none()
                && self.snapshot.launch.phase == Phase::WaitingForGame
        })
    }

    /// Poll a launched game: auto-attach as soon as the real game process is
    /// parseable, or report failure with the tail of Proton's log if it exits.
    pub(super) async fn poll_launch(&mut self, updates: &watch::Sender<super::Snapshot>) -> bool {
        let Some(active) = self.active_launch.as_mut() else {
            return false;
        };

        let child_exited = match active.running.child.try_wait() {
            Ok(Some(status)) => Some(status),
            Ok(None) => None,
            Err(_) => None,
        };

        // A modded game is left alone until its mods are in.
        let mut mods_start = active.mod_look_at.is_some() && active.attached_pid.is_none();
        if let Some(log) = &active.mod_log_path
            && active.mod_look_at.is_some_and(|at| Instant::now() >= at)
        {
            let next = Instant::now() + std::time::Duration::from_millis(250);
            active.mod_look_at = (next < active.deadline).then_some(next);
            match mods::host_state(log) {
                HostState::Starting => {}
                HostState::Ready { failed_dlls, done } => {
                    mods_start = false;
                    if done {
                        active.mod_look_at = None;
                        if let Some(text) = mods::failed_dlls_text(&failed_dlls) {
                            self.snapshot.notify(text, true);
                            return true;
                        }
                    }
                }
                HostState::Failed(error) => {
                    let msg = format!("{} can't start with mods", active.game.label());
                    self.snapshot.launch.phase = Phase::Failed;
                    self.snapshot.launch.error = Some(msg.clone());
                    self.snapshot.launch.log_tail = Some(error);
                    self.snapshot.launch.pid = None;
                    self.snapshot.notify(msg, true);
                    self.active_launch = None;
                    return true;
                }
            }
        }

        if self.snapshot.launch.phase == Phase::WaitingForGame && active.auto_attach {
            let game = active.game;
            let practice = game.practice_game();
            let skip_logos = active.skip_logos;
            let retry_ready = active.retry_after.is_none_or(|at| Instant::now() >= at);

            if retry_ready
                && !mods_start
                && let Some(pg) = practice
                && let Some(process) = launch::game_process(game)
            {
                let pid = process.pid.as_u32();
                self.snapshot.launch.phase = Phase::Attaching;
                self.snapshot.launch.pid = Some(pid);
                self.snapshot.revision += 1;
                updates.send_replace(self.snapshot.clone());

                let result = async {
                    if self.snapshot.pid == Some(pid) {
                        return Ok(());
                    }
                    if self.game != pg {
                        self.select_game(pg)?;
                    }
                    self.attach_with_options(
                        pid,
                        AttachOptions {
                            skip_logos: Some(skip_logos),
                        },
                    )
                    .await
                }
                .await;
                match result {
                    Ok(()) => {
                        if let Some(active) = self.active_launch.as_mut() {
                            active.attached_pid = Some(pid);
                            active.retry_after = None;
                            active.last_attach_error = None;
                        }
                        self.snapshot.launch.phase = Phase::Running;
                        self.snapshot
                            .notify(format!("Attached to {} ({pid})", game.label()), false);
                        return true;
                    }
                    Err(error) => {
                        let msg = format!("{error:#}");
                        let still_waiting = self.snapshot.connection.is_none()
                            && connection::is_running(pid)
                            && self
                                .active_launch
                                .as_ref()
                                .is_some_and(|a| Instant::now() < a.deadline);
                        if still_waiting {
                            if let Some(active) = self.active_launch.as_mut() {
                                active.retry_after =
                                    Some(Instant::now() + std::time::Duration::from_millis(500));
                                active.last_attach_error = Some(msg);
                            }
                            self.snapshot.launch.phase = Phase::WaitingForGame;
                            self.snapshot.launch.pid = None;
                            return false;
                        }
                        if let Some(active) = self.active_launch.as_mut() {
                            active.attached_pid = Some(pid);
                        }
                        self.snapshot.launch.phase = Phase::Running;
                        self.snapshot.notify(msg, true);
                        return true;
                    }
                }
            }

            if let Some(status) = child_exited {
                let tail = read_launch_and_mod_logs(
                    &active.running.log_path,
                    active.running.proton_log_path.as_deref(),
                    active.mod_log_path.as_deref(),
                    Some(active.running.started_at),
                );
                let msg = format!(
                    "{} exited before starting ({})",
                    active.game.label(),
                    status
                );
                self.snapshot.launch.phase = Phase::Failed;
                self.snapshot.launch.error = Some(msg.clone());
                self.snapshot.launch.log_tail = tail;
                self.snapshot.notify(msg, true);
                self.active_launch = None;
                return true;
            }

            if Instant::now() >= active.deadline {
                if let Some(err) = active.last_attach_error.take()
                    && let Some(process) = launch::game_process(game)
                {
                    let pid = process.pid.as_u32();
                    active.attached_pid = Some(pid);
                    self.snapshot.launch.pid = Some(pid);
                    self.snapshot.launch.phase = Phase::Running;
                    self.snapshot.notify(err, true);
                    return true;
                }
                let tail = read_launch_and_mod_logs(
                    &active.running.log_path,
                    active.running.proton_log_path.as_deref(),
                    active.mod_log_path.as_deref(),
                    Some(active.running.started_at),
                );
                let msg = format!("Timed out waiting for {} to start", active.game.label());
                self.snapshot.launch.phase = Phase::Failed;
                self.snapshot.launch.error = Some(msg.clone());
                self.snapshot.launch.log_tail = tail;
                self.snapshot.notify(msg, true);
                self.active_launch = None;
                return true;
            }

            return false;
        }

        // Running (or non-attachable game): watch for clean exit.
        if let Some(status) = child_exited {
            let pid_still_alive = active.attached_pid.is_some_and(connection::is_running);
            if !pid_still_alive {
                let quick_fail = !status.success()
                    && active
                        .running
                        .started_at
                        .elapsed()
                        .is_ok_and(|d| d < std::time::Duration::from_secs(12))
                    && active.attached_pid.is_none();
                if quick_fail {
                    let tail = read_launch_and_mod_logs(
                        &active.running.log_path,
                        active.running.proton_log_path.as_deref(),
                        active.mod_log_path.as_deref(),
                        Some(active.running.started_at),
                    );
                    let msg = format!("{} failed to start ({status})", active.game.label());
                    self.snapshot.launch.phase = Phase::Failed;
                    self.snapshot.launch.error = Some(msg.clone());
                    self.snapshot.launch.log_tail = tail;
                    self.snapshot.notify(msg, true);
                } else {
                    self.snapshot.launch.phase = Phase::Idle;
                    self.snapshot.launch.pid = None;
                }
                self.active_launch = None;
                return true;
            }
        }
        false
    }

    pub(super) async fn external_launch(
        &mut self,
        command: &crate::ipc::Command,
    ) -> Result<String> {
        match command.name.as_str() {
            "@launch" => {
                let payload: IpcLaunch = serde_json::from_str(
                    command
                        .value
                        .as_deref()
                        .context("Missing @launch payload")?,
                )?;
                let message = if payload.restart {
                    self.restart_game(payload.game, payload.ignore_missing, payload.mod_override)
                        .await?
                } else {
                    self.start_game(
                        payload.game,
                        payload.ignore_missing,
                        payload.auto_attach_override,
                        payload.mod_override,
                    )?
                };
                let pending = self.snapshot.launch.pending_issues.as_ref().map(|p| {
                    p.issues
                        .iter()
                        .map(|i| i.message.clone())
                        .collect::<Vec<_>>()
                });
                Ok(serde_json::json!({
                    "message": message,
                    "phase": self.snapshot.launch.phase,
                    "pending_issues": pending,
                })
                .to_string())
            }
            "@stop-game" => {
                let game = LaunchGame::parse(command.value.as_deref().unwrap_or(&command.game))
                    .context("Unknown game")?;
                let message = self.stop_game(game).await?;
                Ok(serde_json::json!({ "message": message }).to_string())
            }
            _ => bail!("Unknown launch command {}", command.name),
        }
    }
}

/// The folder with the game's executable.
fn game_folder<'a>(
    discovery: &'a DiscoveryCache,
    game: LaunchGame,
    options: &'a GameLaunchOptions,
) -> Option<&'a Path> {
    let found = discovery.steam.games.get(&game).map(|d| &d.exe_path);
    options.executable.as_ref().or(found)?.parent()
}

fn read_launch_and_mod_logs(
    log_path: &Path,
    proton_log: Option<&Path>,
    mod_log: Option<&Path>,
    since: Option<std::time::SystemTime>,
) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(base) = read_failure_log(log_path, proton_log, since, 24) {
        parts.push(base);
    }
    if let Some(mod_path) = mod_log
        && let Some(mod_tail) = read_failure_log(mod_path, None, since, 16)
    {
        parts.push(format!("--- mod host ---\n{mod_tail}"));
    }
    (!parts.is_empty()).then(|| parts.join("\n"))
}
