//! Service-side game launch, auto-attach watcher, stop/restart, and failure
//! log reporting.

use super::State;
use crate::{
    connection,
    launch::{
        self, Active, DiscoveryCache, GameLaunchOptions, IpcLaunch, LaunchGame, PendingIssues,
        Phase, WAIT_TIMEOUT, build_plan, read_failure_log, spawn_plan, stop_process, validate_plan,
    },
};
use anyhow::{Context, Result, bail, ensure};
use std::{sync::Arc, time::Instant};
use tokio::sync::watch;
use veyveytool_games::AttachOptions;

impl State {
    pub(super) fn refresh_launch_discovery(&mut self) {
        self.snapshot.launch.discovery = Arc::new(DiscoveryCache::probe());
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

    pub(super) fn start_game(
        &mut self,
        game: LaunchGame,
        ignore_missing: bool,
        auto_attach_override: Option<bool>,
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
        let options = self.snapshot.launch.config.for_game(game);
        let auto_attach =
            auto_attach_override.unwrap_or(options.auto_attach) && options.can_attach(game);
        ensure!(
            !auto_attach || self.snapshot.connection.is_none(),
            "Detach before launching another practice game"
        );
        let already_running = game
            .practice_game()
            .is_some_and(|pg| connection::scan().iter().any(|process| process.game == pg));

        let issues = validate_plan(
            game,
            &options,
            &self.snapshot.launch.discovery.steam,
            &self.snapshot.launch.discovery.tools,
            self.snapshot.launch.discovery.steam_running,
            already_running,
        );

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

        let plan = build_plan(
            game,
            &options,
            &self.snapshot.launch.discovery.steam,
            &self.snapshot.launch.discovery.tools,
            ignore_missing,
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
                self.snapshot.launch.log_tail =
                    read_failure_log(&plan.log_path, plan.proton_log_path.as_deref(), None, 24);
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
            deadline: Instant::now() + WAIT_TIMEOUT,
        });

        let note = if plan.skipped.is_empty() {
            format!("Starting {}", game.label())
        } else {
            format!(
                "Starting {} (without {})",
                game.label(),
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
    ) -> Result<String> {
        self.stop_game(game).await?;
        tokio::time::sleep(std::time::Duration::from_millis(350)).await;
        self.start_game(game, ignore_missing, None)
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

        if self.snapshot.launch.phase == Phase::WaitingForGame && active.auto_attach {
            let game = active.game;
            let practice = game.practice_game();
            let skip_logos = active.skip_logos;
            let retry_ready = active.retry_after.is_none_or(|at| Instant::now() >= at);

            if retry_ready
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
                        // Attached with warnings, or timed out trying to attach: keep Stop/Restart available.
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
                let tail = read_failure_log(
                    &active.running.log_path,
                    active.running.proton_log_path.as_deref(),
                    Some(active.running.started_at),
                    24,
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
                let tail = read_failure_log(
                    &active.running.log_path,
                    active.running.proton_log_path.as_deref(),
                    Some(active.running.started_at),
                    24,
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
                    let tail = read_failure_log(
                        &active.running.log_path,
                        active.running.proton_log_path.as_deref(),
                        Some(active.running.started_at),
                        24,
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
                    self.restart_game(payload.game, payload.ignore_missing)
                        .await?
                } else {
                    self.start_game(
                        payload.game,
                        payload.ignore_missing,
                        payload.auto_attach_override,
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
