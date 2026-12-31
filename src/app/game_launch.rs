//! Desktop UI state, actions, header Start/Stop/Attach controls, compact
//! launch popover, Home game tiles, banners, and Ctrl+K entries.

mod header;
mod home_games;
mod mods;
mod popover;

use super::*;
use veyveytool_core::{
    launch::{GameLaunchOptions, LaunchGame, Phase},
    mods::ModRequest,
};

/// Where the compact launch popover is anchored while open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PopoverAnchor {
    Header,
    HomeTile(LaunchGame),
}

/// Which inline picker inside the launch popover is expanded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InlinePicker {
    Mods,
    Workspace,
    #[cfg(target_os = "linux")]
    Proton,
}

pub(super) struct LaunchUiState {
    pub(super) selected: LaunchGame,
    pub(super) popover: Option<(PopoverAnchor, LaunchGame)>,
    pub(super) advanced_open: bool,
    pub(super) inline_picker: Option<InlinePicker>,
    pub(super) show_log: bool,
    pub(super) last_workspace_seq: u64,
}

impl LaunchUiState {
    pub(super) fn new(game: Game) -> Self {
        Self {
            selected: LaunchGame::from_practice_game(game).unwrap_or(LaunchGame::EldenRing),
            popover: None,
            advanced_open: false,
            inline_picker: None,
            show_log: false,
            last_workspace_seq: 0,
        }
    }

    pub(super) fn close_popover(&mut self) -> bool {
        let was_open = self.popover.take().is_some();
        if was_open {
            self.inline_picker = None;
        }
        was_open
    }

    pub(super) fn is_popover_open(&self, anchor: PopoverAnchor, game: LaunchGame) -> bool {
        self.popover == Some((anchor, game))
    }
}

#[derive(Clone, Debug)]
pub(super) enum LaunchAction {
    Start {
        game: LaunchGame,
        ignore_missing: bool,
    },
    Stop(LaunchGame),
    Restart {
        game: LaunchGame,
        ignore_missing: bool,
    },
    SetPopover {
        anchor: PopoverAnchor,
        game: LaunchGame,
        open: bool,
    },
    OpenOptions(LaunchGame),
    ToggleAdvanced,
    ToggleInlinePicker(InlinePicker),
    ToggleOffline(LaunchGame),
    ToggleAutoAttach(LaunchGame),
    ToggleSkipLogos(LaunchGame),
    ToggleSteamOptions(LaunchGame),
    #[cfg(target_os = "linux")]
    ToggleMangoHud(LaunchGame),
    #[cfg(target_os = "linux")]
    ToggleGameMode(LaunchGame),
    #[cfg(target_os = "linux")]
    ToggleGamescope(LaunchGame),
    #[cfg(target_os = "linux")]
    ToggleHdr(LaunchGame),
    #[cfg(target_os = "linux")]
    SetProton(LaunchGame, Option<String>),
    SetWorkspace(LaunchGame, Option<u64>),
    PickExecutable(LaunchGame),
    ClearExecutable(LaunchGame),
    SelectModSet(LaunchGame, Option<String>),
    PickModFolder(LaunchGame),
    PickModFile(LaunchGame),
    AddModPath(LaunchGame, std::path::PathBuf),
    ToggleModEntry(String, String),
    ReorderModEntry(String, usize, usize),
    SetModIsolatedSave(String, bool),
    RemoveModSet(String),
    ClearModError,
    Refresh,
    DismissIssues,
    ToggleLog,
}

impl Desktop {
    pub(super) fn launch_action(
        &mut self,
        action: LaunchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            LaunchAction::SetPopover { anchor, game, open } => {
                if open {
                    self.game_launch.selected = game;
                    self.game_launch.popover = Some((anchor, game));
                    self.game_launch.inline_picker = None;
                    self.request(Request::Mods(ModRequest::Look));
                } else if self.game_launch.is_popover_open(anchor, game) {
                    self.game_launch.close_popover();
                }
            }
            LaunchAction::OpenOptions(game) => {
                self.game_launch.selected = game;
                if let Some(pg) = game.practice_game()
                    && self.snapshot.connection.is_none()
                    && self.context().game != pg
                {
                    self.workspace.location.context.game = pg;
                    self.request(Request::Game(pg));
                }
                if !matches!(self.workspace.location.tab, Tab::Home | Tab::Practice) {
                    self.workspace.location.tab = Tab::Practice;
                    self.workspaces.open = None;
                }
                self.game_launch.popover = Some((PopoverAnchor::Header, game));
                self.game_launch.inline_picker = None;
                self.request(Request::Mods(ModRequest::Look));
            }
            LaunchAction::ToggleAdvanced => {
                self.game_launch.advanced_open = !self.game_launch.advanced_open;
                self.game_launch.inline_picker = None;
            }
            LaunchAction::ToggleInlinePicker(picker) => {
                self.game_launch.inline_picker = if self.game_launch.inline_picker == Some(picker) {
                    None
                } else {
                    Some(picker)
                };
            }
            LaunchAction::Start {
                game,
                ignore_missing,
            } => {
                self.game_launch.close_popover();
                self.game_launch.show_log = false;
                self.request(Request::LaunchGame {
                    game,
                    ignore_missing,
                });
            }
            LaunchAction::Stop(game) => {
                self.game_launch.close_popover();
                self.request(Request::StopGame(game));
            }
            LaunchAction::Restart {
                game,
                ignore_missing,
            } => {
                self.game_launch.close_popover();
                self.game_launch.show_log = false;
                self.request(Request::RestartGame {
                    game,
                    ignore_missing,
                });
            }
            LaunchAction::Refresh => {
                self.request(Request::RefreshLaunchDiscovery);
            }
            LaunchAction::DismissIssues => {
                self.request(Request::DismissLaunchIssues);
            }
            LaunchAction::ToggleLog => {
                self.game_launch.show_log = !self.game_launch.show_log;
            }
            LaunchAction::PickExecutable(game) => {
                let picker = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(format!("Choose {} executable", game.label()).into()),
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = picker.await
                        && let Some(path) = paths.into_iter().next()
                    {
                        let _ = this.update(cx, |this, cx| {
                            this.edit_launch_options(game, |opts| opts.executable = Some(path));
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            LaunchAction::ClearExecutable(game) => {
                self.edit_launch_options(game, |opts| opts.executable = None);
            }
            LaunchAction::SelectModSet(game, set_id) => {
                self.game_launch.inline_picker = None;
                self.request(Request::Mods(ModRequest::Select { game, set_id }));
            }
            LaunchAction::PickModFolder(game) => {
                self.pick_mod_path(game, true, cx);
            }
            LaunchAction::PickModFile(game) => {
                self.pick_mod_path(game, false, cx);
            }
            LaunchAction::AddModPath(game, path) => {
                self.game_launch.inline_picker = None;
                self.request(Request::Mods(ModRequest::AddPath { game, path }));
            }
            LaunchAction::ToggleModEntry(set_id, entry_id) => {
                self.request(Request::Mods(ModRequest::ToggleEntry { set_id, entry_id }));
            }
            LaunchAction::ReorderModEntry(set_id, from, to) => {
                self.request(Request::Mods(ModRequest::ReorderEntry { set_id, from, to }));
            }
            LaunchAction::SetModIsolatedSave(set_id, enabled) => {
                self.request(Request::Mods(ModRequest::SetIsolatedSave {
                    set_id,
                    enabled,
                }));
            }
            LaunchAction::RemoveModSet(set_id) => {
                self.request(Request::Mods(ModRequest::RemoveSet { set_id }));
            }
            LaunchAction::ClearModError => {
                self.request(Request::Mods(ModRequest::ClearError));
            }
            LaunchAction::ToggleOffline(game) => {
                self.edit_launch_options(game, |opts| opts.offline_no_eac = !opts.offline_no_eac);
            }
            LaunchAction::ToggleAutoAttach(game) => {
                self.edit_launch_options(game, |opts| opts.auto_attach = !opts.auto_attach);
            }
            LaunchAction::ToggleSkipLogos(game) => {
                self.edit_launch_options(game, |opts| opts.skip_logos = !opts.skip_logos);
            }
            LaunchAction::ToggleSteamOptions(game) => {
                self.edit_launch_options(game, |opts| {
                    opts.use_steam_launch_options = !opts.use_steam_launch_options;
                });
            }
            #[cfg(target_os = "linux")]
            LaunchAction::ToggleMangoHud(game) => {
                self.edit_launch_options(game, |opts| opts.mangohud = !opts.mangohud);
            }
            #[cfg(target_os = "linux")]
            LaunchAction::ToggleGameMode(game) => {
                self.edit_launch_options(game, |opts| opts.gamemode = !opts.gamemode);
            }
            #[cfg(target_os = "linux")]
            LaunchAction::ToggleGamescope(game) => {
                self.edit_launch_options(game, |opts| opts.gamescope = !opts.gamescope);
            }
            #[cfg(target_os = "linux")]
            LaunchAction::ToggleHdr(game) => {
                self.edit_launch_options(game, |opts| opts.hdr = !opts.hdr);
            }
            #[cfg(target_os = "linux")]
            LaunchAction::SetProton(game, proton) => {
                self.game_launch.inline_picker = None;
                self.edit_launch_options(game, |opts| opts.proton = proton);
            }
            LaunchAction::SetWorkspace(game, ws_id) => {
                self.game_launch.inline_picker = None;
                self.edit_launch_options(game, |opts| opts.workspace_id = ws_id);
            }
        }
        let _ = window;
    }

    fn pick_mod_path(&mut self, game: LaunchGame, directories: bool, cx: &mut Context<Self>) {
        let prompt = if directories {
            format!("Choose {} mods folder", game.label())
        } else {
            format!("Choose {} mod .zip, profile, or DLL", game.label())
        };
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = match picker.await {
                Ok(Ok(paths)) => paths.and_then(|paths| paths.into_iter().next()).map(Ok),
                Ok(Err(error)) => Some(Err(format!("{error:#}"))),
                Err(_) => Some(Err("no answer".into())),
            };
            let _ = this.update(cx, |this, cx| {
                match picked {
                    Some(Ok(path)) => {
                        this.game_launch.inline_picker = None;
                        this.request(Request::Mods(ModRequest::AddPath { game, path }));
                    }
                    Some(Err(error)) => this.set_status(
                        format!("No file dialog ({error}): drop the mod onto the window"),
                        true,
                    ),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn edit_launch_options(
        &mut self,
        game: LaunchGame,
        modify: impl FnOnce(&mut GameLaunchOptions),
    ) {
        let mut opts = self.snapshot.launch.config.for_game(game);
        modify(&mut opts);
        // Update local snapshot immediately so rapid typing/toggling never lags.
        self.snapshot.launch.config.set_game(game, opts.clone());
        let _ = self.client.send(Request::UpdateLaunchConfig(game, opts));
    }

    pub(super) fn launch_text_edit(&mut self, field: Field, value: String) {
        match field {
            Field::LaunchArgs(game) => self.edit_launch_options(game, |opts| opts.args = value),
            Field::LaunchEnv(game) => self.edit_launch_options(game, |opts| opts.env = value),
            #[cfg(target_os = "linux")]
            Field::LaunchGamescopeArgs(game) => {
                self.edit_launch_options(game, |opts| opts.gamescope_args = value)
            }
            _ => {}
        }
    }

    /// React to launch-triggered game switches or workspace opens published on
    /// the service snapshot. Never steals focus from the running game.
    pub(super) fn sync_launch_state(&mut self, cx: &mut Context<Self>) {
        if let Some((seq, ws_id)) = self.snapshot.launch.open_workspace
            && seq != self.game_launch.last_workspace_seq
        {
            self.game_launch.last_workspace_seq = seq;
            if self.workspaces.store.get(ws_id).is_some() {
                self.workspaces.open = Some(ws_id);
                cx.notify();
            }
        }
        if let Some(service_game) = self.snapshot.game
            && self.snapshot.launch.phase.is_active()
            && self.context().game != service_game
        {
            self.workspace.location.context.game = service_game;
            if let Some(lg) = LaunchGame::from_practice_game(service_game) {
                self.game_launch.selected = lg;
            }
        }
    }

    /// Whether `game` can be launched right now (discovered in Steam or has a
    /// custom executable configured).
    pub(super) fn can_launch(&self, game: LaunchGame) -> bool {
        self.snapshot
            .launch
            .discovery
            .steam
            .games
            .contains_key(&game)
            || self
                .snapshot
                .launch
                .config
                .for_game(game)
                .executable
                .is_some()
    }

    /// Pre-launch missing-option confirmation banner and failure log banner.
    pub(super) fn launch_feedback(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let launch = &self.snapshot.launch;
        if let Some(pending) = &launch.pending_issues {
            let game = pending.game;
            let text = pending
                .issues
                .iter()
                .map(|i| i.message.as_str())
                .collect::<Vec<_>>()
                .join(" · ");
            let start_action = if pending.restart {
                Action::Launch(LaunchAction::Restart {
                    game,
                    ignore_missing: true,
                })
            } else {
                Action::Launch(LaunchAction::Start {
                    game,
                    ignore_missing: true,
                })
            };
            return Some(
                row()
                    .flex_wrap()
                    .gap_3()
                    .p_3()
                    .mx_2()
                    .bg(SURFACE.rgb())
                    .border_1()
                    .border_color(WARNING.rgb())
                    .rounded_md()
                    .child(label(text).flex_1().text_size(dp(13.)))
                    .child(
                        self.button(
                            "launch-ignore-missing",
                            "Start anyway",
                            start_action,
                            true,
                            cx,
                        )
                        .primary()
                        .small(),
                    )
                    .child(
                        self.button(
                            "launch-cancel-issues",
                            "Cancel",
                            Action::Launch(LaunchAction::DismissIssues),
                            true,
                            cx,
                        )
                        .ghost()
                        .small(),
                    )
                    .into_any_element(),
            );
        }
        if launch.phase == Phase::Failed
            && let Some(error) = &launch.error
        {
            let mut box_view = column()
                .gap_2()
                .p_3()
                .mx_2()
                .bg(SURFACE.rgb())
                .border_1()
                .border_color(BAD.rgb())
                .rounded_md()
                .child(
                    row()
                        .gap_2()
                        .child(
                            label(error.clone())
                                .flex_1()
                                .text_size(dp(13.))
                                .text_color(BAD.rgb()),
                        )
                        .children(launch.log_tail.as_ref().map(|_| {
                            self.button(
                                "launch-toggle-log",
                                if self.game_launch.show_log {
                                    "Hide log"
                                } else {
                                    "Proton log"
                                },
                                Action::Launch(LaunchAction::ToggleLog),
                                true,
                                cx,
                            )
                            .ghost()
                            .small()
                        })),
                );
            if self.game_launch.show_log
                && let Some(tail) = &launch.log_tail
            {
                box_view = box_view.child(
                    div()
                        .p_2()
                        .rounded_sm()
                        .bg(BG.rgb())
                        .text_size(dp(11.))
                        .text_color(MUTED.rgb())
                        .font_family("monospace")
                        .child(tail.clone()),
                );
            }
            return Some(box_view.into_any_element());
        }
        if let Some(err) = &launch.mods.last_error
            && self.game_launch.popover.is_none()
        {
            return Some(
                row()
                    .gap_2()
                    .p_2p5()
                    .mx_2()
                    .bg(SURFACE.rgb())
                    .border_1()
                    .border_color(BAD.rgb())
                    .rounded_md()
                    .child(
                        label(err.clone())
                            .flex_1()
                            .text_size(dp(13.))
                            .text_color(BAD.rgb()),
                    )
                    .child(
                        self.icon_button(
                            "launch-clear-mod-err",
                            "close",
                            "Dismiss",
                            Action::Launch(LaunchAction::ClearModError),
                            true,
                            cx,
                        )
                        .xsmall(),
                    )
                    .into_any_element(),
            );
        }
        None
    }

    /// Handle a folder, `.zip`, profile, or DLL dragged onto the main window.
    pub(super) fn drop_mod_paths(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        let Some(path) = paths.paths().first().cloned() else {
            return;
        };
        let target = LaunchGame::from_practice_game(self.context().game)
            .unwrap_or(self.game_launch.selected);
        self.game_launch.selected = target;
        self.game_launch.popover = Some((PopoverAnchor::Header, target));
        self.game_launch.inline_picker = None;
        self.request(Request::Mods(ModRequest::AddPath { game: target, path }));
        cx.notify();
    }

    /// Ctrl+K palette items for starting, stopping, restarting, and opening
    /// launch options.
    pub(super) fn launch_palette_items(&self) -> Vec<PickItem> {
        let mut items = Vec::new();
        let launch = &self.snapshot.launch;
        for game in LaunchGame::ALL {
            if !self.can_launch(game) {
                continue;
            }
            let opts = launch.config.for_game(game);
            let active_mod = launch.mods.config.active_for(game);
            let mut detail_parts: Vec<String> = Vec::new();
            if let Some(set) = active_mod {
                detail_parts.push(set.name.clone());
            }
            if game.has_eac() && (opts.offline_no_eac || active_mod.is_some()) {
                detail_parts.push("offline".into());
            }
            #[cfg(target_os = "linux")]
            if opts.mangohud {
                detail_parts.push("MangoHud".into());
            }
            let detail = if detail_parts.is_empty() {
                "Launch".into()
            } else {
                format!("Launch · {}", detail_parts.join(", "))
            };
            let title = match active_mod {
                Some(set) => format!("Start {} · {}", game.label(), set.name),
                None => format!("Start {}", game.label()),
            };
            items.push(PickItem {
                title,
                detail,
                action: Action::Launch(LaunchAction::Start {
                    game,
                    ignore_missing: false,
                }),
                game: game.practice_game(),
            });
        }
        if let Some(active) = launch.game
            && launch.phase.is_active()
        {
            items.push(PickItem {
                title: format!("Restart {}", active.label()),
                detail: "Launch".into(),
                action: Action::Launch(LaunchAction::Restart {
                    game: active,
                    ignore_missing: false,
                }),
                game: active.practice_game(),
            });
            items.push(PickItem {
                title: format!("Stop {}", active.label()),
                detail: "Launch".into(),
                action: Action::Launch(LaunchAction::Stop(active)),
                game: active.practice_game(),
            });
        }
        if let Some(current) = LaunchGame::from_practice_game(self.context().game) {
            items.push(PickItem {
                title: format!("Launch options · {}", current.label()),
                detail: "Launch".into(),
                action: Action::Launch(LaunchAction::OpenOptions(current)),
                game: current.practice_game(),
            });
        }
        items
    }
}
