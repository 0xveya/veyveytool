//! Compact launch options popover anchored right under the split Start button
//! (or on right-click of an installed game tile on Home).

use super::{InlinePicker, LaunchAction};
use crate::app::*;
use gpui::component::{Icon, IconName, tooltip::Tooltip};
use veyveytool_core::launch::{DiscoveredGame, DiscoveryCache, GameLaunchOptions, LaunchGame};

const POPOVER_WIDTH: f32 = 324.;
const POPOVER_MAX_HEIGHT: f32 = 520.;

fn div_tooltip(text: String) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

fn shorten_home(path: &std::path::Path) -> String {
    if let Some(home) = dirs::home_dir()
        && let Ok(rel) = path.strip_prefix(&home)
    {
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

fn game_source_tooltip(options: &GameLaunchOptions, discovered: Option<&DiscoveredGame>) -> String {
    if let Some(custom) = &options.executable {
        return shorten_home(custom);
    }
    if let Some(found) = discovered {
        return format!("Steam · {}", shorten_home(&found.install_dir));
    }
    "Not found in Steam".into()
}

fn launch_lock(game: LaunchGame, field: &str) -> Option<String> {
    let path = format!("launch.games.{}.{field}", game.id());
    veyveytool_core::config::layer()
        .place(&path)
        .map(str::to_owned)
}

struct ToggleChip {
    id: &'static str,
    name: &'static str,
    active: bool,
    missing: bool,
    lock: Option<String>,
    action: Action,
}

struct SwitchRow {
    id: &'static str,
    name: &'static str,
    tip: Option<String>,
    checked: bool,
    lock: Option<String>,
    action: Action,
}

/// Overlay a control row when its value comes from `init.lua`, matching Settings.
fn locked_row(id: &'static str, content: impl IntoElement, place: Option<String>) -> AnyElement {
    let Some(place) = place else {
        return content.into_any_element();
    };
    let cover = div()
        .id(SharedString::from(format!("{id}-lock")))
        .absolute()
        .inset_0()
        .occlude()
        .tooltip(div_tooltip(format!("Set in {place}")));
    row()
        .relative()
        .gap_2()
        .capture_key_down(|event, _, cx| {
            if matches!(event.keystroke.key.as_str(), "space" | "enter") {
                cx.stop_propagation();
            }
        })
        .child(div().flex_1().min_w_0().opacity(0.6).child(content))
        .child(icon("lock").size(dp(12.)).text_color(MUTED.rgb()))
        .child(cover)
        .into_any_element()
}

impl Desktop {
    pub(super) fn launch_popover_content(
        &mut self,
        game: LaunchGame,
        show_start: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let launch = self.snapshot.launch.clone();
        let options = launch.config.for_game(game);
        let discovered = launch.discovery.steam.games.get(&game);
        let can_start = self.can_launch(game);

        let header = row()
            .gap_2()
            .child(
                div()
                    .id("launch-pop-title")
                    .flex_1()
                    .min_w_0()
                    .tooltip(div_tooltip(game_source_tooltip(&options, discovered)))
                    .child(
                        label(game.label())
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate(),
                    ),
            )
            .child(
                self.icon_button(
                    "launch-pop-refresh",
                    "refresh",
                    "Refresh installed games and Proton",
                    Action::Launch(LaunchAction::Refresh),
                    true,
                    cx,
                )
                .xsmall(),
            )
            .when(show_start, |r| {
                r.child(
                    self.button(
                        "launch-pop-start",
                        "Start",
                        Action::Launch(LaunchAction::Start {
                            game,
                            ignore_missing: false,
                        }),
                        can_start,
                        cx,
                    )
                    .primary()
                    .xsmall()
                    .icon(icon("play")),
                )
            });

        let mods = self.popover_mods_section(game, cx);
        let toggles = self.popover_quick_toggles(game, &options, &launch.discovery, cx);
        let workspace = self.popover_workspace_row(game, options.workspace_id, cx);
        let advanced = self.popover_advanced_section(
            game,
            &options,
            discovered,
            &launch.discovery,
            window,
            cx,
        );

        let scroll = self
            .ui
            .scrolls
            .entry("launch-popover".into())
            .or_default()
            .clone();

        div()
            .id("launch-popover-scroll")
            .w(dp(POPOVER_WIDTH))
            .max_h(dp(POPOVER_MAX_HEIGHT))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .vertical_scrollbar(&scroll)
            .p_3()
            .child(
                column()
                    .gap_2p5()
                    .child(header)
                    .child(mods)
                    .when_some(toggles, |c, t| c.child(t))
                    .child(workspace)
                    .child(div().h(px(1.)).bg(BORDER.rgb()))
                    .child(advanced),
            )
            .into_any_element()
    }

    fn popover_toggle_chip(&self, chip: ToggleChip, cx: &Context<Self>) -> AnyElement {
        let ToggleChip {
            id,
            name,
            active,
            missing,
            lock,
            action,
        } = chip;
        let tip = if missing {
            format!("{name} is not installed")
        } else {
            name.to_owned()
        };
        let mut btn = self
            .button(id, name, action, lock.is_none() && (!missing || active), cx)
            .small()
            .flex_1()
            .selected(active)
            .tooltip(tip);
        if active {
            btn = btn.icon(icon("check").size(dp(12.)));
        }
        let Some(place) = lock else {
            return btn.into_any_element();
        };
        let cover = div()
            .id(SharedString::from(format!("{id}-lock")))
            .absolute()
            .inset_0()
            .occlude()
            .tooltip(div_tooltip(format!("Set in {place}")));
        div()
            .relative()
            .flex_1()
            .flex()
            .capture_key_down(|event, _, cx| {
                if matches!(event.keystroke.key.as_str(), "space" | "enter") {
                    cx.stop_propagation();
                }
            })
            .child(div().flex_1().flex().opacity(0.6).child(btn))
            .child(
                div()
                    .absolute()
                    .right_2()
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .child(icon("lock").size(dp(11.)).text_color(MUTED.rgb())),
            )
            .child(cover)
            .into_any_element()
    }

    fn popover_quick_toggles(
        &self,
        game: LaunchGame,
        options: &GameLaunchOptions,
        discovery: &DiscoveryCache,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let mut chips: Vec<AnyElement> = Vec::new();
        #[cfg(target_os = "linux")]
        {
            let tools = &discovery.tools;
            if tools.has_mangohud() || options.mangohud {
                chips.push(self.popover_toggle_chip(
                    ToggleChip {
                        id: "pop-mangohud",
                        name: "MangoHud",
                        active: options.mangohud,
                        missing: !tools.has_mangohud(),
                        lock: launch_lock(game, "mangohud"),
                        action: Action::Launch(LaunchAction::ToggleMangoHud(game)),
                    },
                    cx,
                ));
            }
            if tools.has_gamemode() || options.gamemode {
                chips.push(self.popover_toggle_chip(
                    ToggleChip {
                        id: "pop-gamemode",
                        name: "GameMode",
                        active: options.gamemode,
                        missing: !tools.has_gamemode(),
                        lock: launch_lock(game, "gamemode"),
                        action: Action::Launch(LaunchAction::ToggleGameMode(game)),
                    },
                    cx,
                ));
            }
            if tools.has_gamescope() || options.gamescope {
                chips.push(self.popover_toggle_chip(
                    ToggleChip {
                        id: "pop-gamescope",
                        name: "gamescope",
                        active: options.gamescope,
                        missing: !tools.has_gamescope(),
                        lock: launch_lock(game, "gamescope"),
                        action: Action::Launch(LaunchAction::ToggleGamescope(game)),
                    },
                    cx,
                ));
            }
            chips.push(self.popover_toggle_chip(
                ToggleChip {
                    id: "pop-hdr",
                    name: "HDR",
                    active: options.hdr,
                    missing: false,
                    lock: launch_lock(game, "hdr"),
                    action: Action::Launch(LaunchAction::ToggleHdr(game)),
                },
                cx,
            ));
        }
        #[cfg(not(target_os = "linux"))]
        let _ = discovery;

        if options.can_attach(game) && game.supports_logo_skip() {
            chips.push(self.popover_toggle_chip(
                ToggleChip {
                    id: "pop-skip-logos",
                    name: "Skip logos",
                    active: options.skip_logos,
                    missing: false,
                    lock: launch_lock(game, "skip_logos"),
                    action: Action::Launch(LaunchAction::ToggleSkipLogos(game)),
                },
                cx,
            ));
        }

        if chips.is_empty() {
            return None;
        }
        let per_row = match chips.len() {
            0..=3 => chips.len(),
            4 => 2,
            _ => 3,
        };
        let mut grid = column().gap_1p5();
        let mut iter = chips.into_iter().peekable();
        while iter.peek().is_some() {
            let line: Vec<_> = iter.by_ref().take(per_row).collect();
            grid = grid.child(row().gap_1p5().children(line));
        }
        Some(grid)
    }

    fn popover_workspace_row(
        &self,
        game: LaunchGame,
        selected: Option<u64>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let lock = launch_lock(game, "workspace_id");
        let current = selected
            .and_then(|id| self.workspaces.store.get(id).map(|w| w.name.clone()))
            .unwrap_or_else(|| "None".into());
        let open =
            lock.is_none() && self.game_launch.inline_picker == Some(InlinePicker::Workspace);
        let trigger = self
            .button(
                "pop-ws-trigger",
                current,
                Action::Launch(LaunchAction::ToggleInlinePicker(InlinePicker::Workspace)),
                lock.is_none(),
                cx,
            )
            .small()
            .dropdown_caret(true);

        let mut col = column().gap_1().child(
            row()
                .gap_2()
                .child(label("Workspace").text_size(dp(13.)).flex_1())
                .child(trigger),
        );

        if open {
            let mut list = column()
                .p_1()
                .gap_0p5()
                .rounded_md()
                .bg(BG.rgb())
                .border_1()
                .border_color(BORDER.rgb());
            list = list.child(self.popover_choice_line(
                "pop-ws-none".into(),
                "None".into(),
                selected.is_none(),
                Action::Launch(LaunchAction::SetWorkspace(game, None)),
                cx,
            ));
            for ws in &self.workspaces.store.entries {
                list = list.child(self.popover_choice_line(
                    format!("pop-ws-{}", ws.id).into(),
                    ws.name.clone(),
                    selected == Some(ws.id),
                    Action::Launch(LaunchAction::SetWorkspace(game, Some(ws.id))),
                    cx,
                ));
            }
            col = col.child(list);
        }
        locked_row("pop-ws", col, lock)
    }

    pub(super) fn popover_choice_line(
        &self,
        id: SharedString,
        text: String,
        active: bool,
        action: Action,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        row()
            .id(id)
            .px_2()
            .py_1()
            .gap_2()
            .rounded_sm()
            .cursor_pointer()
            .role(Role::RadioButton)
            .aria_selected(active)
            .when(active, |r| r.bg(ACCENT.alpha(0x24)))
            .when(!active, |r| r.hover(|s| s.bg(HOVER.rgb())))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.action(action.clone(), window, cx);
            }))
            .child(
                div()
                    .w(dp(14.))
                    .flex_shrink_0()
                    .children(active.then(|| icon("check").size(dp(12.)).text_color(ACCENT.rgb()))),
            )
            .child(label(text).text_size(dp(12.)).flex_1().truncate())
    }

    fn popover_advanced_section(
        &mut self,
        game: LaunchGame,
        options: &GameLaunchOptions,
        discovered: Option<&DiscoveredGame>,
        discovery: &DiscoveryCache,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = self.game_launch.advanced_open;
        let toggle = row()
            .id("pop-advanced-toggle")
            .py_0p5()
            .gap_1p5()
            .rounded_sm()
            .cursor_pointer()
            .hover(|s| s.bg(HOVER.rgb()))
            .on_click(cx.listener(|this, _, window, cx| {
                this.action(Action::Launch(LaunchAction::ToggleAdvanced), window, cx);
            }))
            .child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .size(dp(12.))
                .text_color(MUTED.rgb()),
            )
            .child(muted("Advanced").text_size(dp(12.)));

        let mut col = column().gap_2().child(toggle);
        if !open {
            return col;
        }

        #[cfg(target_os = "linux")]
        {
            col =
                col.child(self.popover_proton_row(game, options.proton.as_deref(), discovery, cx));
        }
        #[cfg(not(target_os = "linux"))]
        let _ = discovery;

        col = col.child(self.popover_executable_row(game, options, discovered, cx));

        if game.has_eac() {
            col = col.child(self.popover_switch_row(
                SwitchRow {
                    id: "pop-offline",
                    name: "Offline (no EAC)",
                    tip: None,
                    checked: options.offline_no_eac,
                    lock: launch_lock(game, "offline_no_eac"),
                    action: Action::Launch(LaunchAction::ToggleOffline(game)),
                },
                cx,
            ));
        }

        if let Some(steam_opts) = discovered.and_then(|d| d.steam_launch_options.as_ref()) {
            col = col.child(self.popover_switch_row(
                SwitchRow {
                    id: "pop-steam-opts",
                    name: "Steam launch options",
                    tip: Some(steam_opts.summary()),
                    checked: options.use_steam_launch_options,
                    lock: launch_lock(game, "use_steam_launch_options"),
                    action: Action::Launch(LaunchAction::ToggleSteamOptions(game)),
                },
                cx,
            ));
        }

        if options.can_attach(game) {
            col = col.child(self.popover_switch_row(
                SwitchRow {
                    id: "pop-auto-attach",
                    name: "Attach automatically",
                    tip: None,
                    checked: options.auto_attach,
                    lock: launch_lock(game, "auto_attach"),
                    action: Action::Launch(LaunchAction::ToggleAutoAttach(game)),
                },
                cx,
            ));
        }

        #[cfg(target_os = "linux")]
        if options.gamescope {
            let gs_input = self
                .input(
                    self.context(),
                    Field::LaunchGamescopeArgs(game),
                    options.gamescope_args.clone(),
                    "-W 1920 -H 1080 -f",
                    window,
                    cx,
                )
                .small();
            col = col.child(
                column()
                    .gap_1()
                    .child(muted("gamescope args").text_size(dp(11.)))
                    .child(gs_input),
            );
        }

        let args_input = self
            .input(
                self.context(),
                Field::LaunchArgs(game),
                options.args.clone(),
                "Extra arguments",
                window,
                cx,
            )
            .small();
        let env_input = self
            .input(
                self.context(),
                Field::LaunchEnv(game),
                options.env.clone(),
                "KEY=value",
                window,
                cx,
            )
            .small();

        col.child(locked_row(
            "pop-args",
            column()
                .gap_1()
                .child(muted("Arguments").text_size(dp(11.)))
                .child(args_input),
            launch_lock(game, "args"),
        ))
        .child(
            column()
                .gap_1()
                .child(muted("Environment").text_size(dp(11.)))
                .child(env_input),
        )
    }

    fn popover_switch_row(&self, switch: SwitchRow, cx: &Context<Self>) -> AnyElement {
        let SwitchRow {
            id,
            name,
            tip,
            checked,
            lock,
            action,
        } = switch;
        let mut lbl = div()
            .id(SharedString::from(format!("{id}-lbl")))
            .flex_1()
            .min_w_0()
            .child(label(name).text_size(dp(12.)).truncate());
        if let Some(tip) = tip {
            lbl = lbl.tooltip(div_tooltip(tip));
        }
        locked_row(
            id,
            row()
                .gap_2()
                .child(lbl)
                .child(self.setting_switch(id, name, checked, action, cx).small()),
            lock,
        )
    }

    fn popover_executable_row(
        &self,
        game: LaunchGame,
        options: &GameLaunchOptions,
        discovered: Option<&DiscoveredGame>,
        cx: &Context<Self>,
    ) -> Div {
        let (text, full, missing) = if let Some(custom) = &options.executable {
            let short = shorten_home(custom);
            let exists = custom.is_file();
            let display = if exists {
                short.clone()
            } else {
                format!("{short} (missing)")
            };
            (display, short, !exists)
        } else if let Some(found) = discovered {
            let name = found
                .exe_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| shorten_home(&found.exe_path));
            (name, shorten_home(&found.exe_path), false)
        } else {
            ("Not found".into(), "Not found in Steam".into(), true)
        };

        column()
            .gap_1()
            .child(
                row()
                    .gap_2()
                    .child(label("Executable").text_size(dp(12.)).flex_1())
                    .child(
                        self.button(
                            "pop-exe-choose",
                            "Choose…",
                            Action::Launch(LaunchAction::PickExecutable(game)),
                            true,
                            cx,
                        )
                        .xsmall(),
                    )
                    .children(options.executable.is_some().then(|| {
                        self.button(
                            "pop-exe-reset",
                            "Reset",
                            Action::Launch(LaunchAction::ClearExecutable(game)),
                            true,
                            cx,
                        )
                        .ghost()
                        .xsmall()
                    })),
            )
            .child(
                div()
                    .id("pop-exe-path")
                    .min_w_0()
                    .tooltip(div_tooltip(full))
                    .child(
                        muted(text)
                            .text_size(dp(11.))
                            .when(missing, |d| d.text_color(BAD.rgb()))
                            .truncate(),
                    ),
            )
    }

    #[cfg(target_os = "linux")]
    fn popover_proton_row(
        &self,
        game: LaunchGame,
        selected: Option<&str>,
        discovery: &DiscoveryCache,
        cx: &Context<Self>,
    ) -> AnyElement {
        let lock = launch_lock(game, "proton");
        let steam = &discovery.steam;
        let default_label = steam
            .resolve_proton(game, None)
            .map(|p| format!("Auto ({})", p.display_name))
            .unwrap_or_else(|| "None".into());
        let current = match selected {
            None => default_label.clone(),
            Some(id) => steam
                .find_proton(id)
                .map(|p| p.display_name.clone())
                .unwrap_or_else(|| format!("{id} (missing)")),
        };
        let open = lock.is_none() && self.game_launch.inline_picker == Some(InlinePicker::Proton);
        let trigger = self
            .button(
                "pop-proton-trigger",
                current,
                Action::Launch(LaunchAction::ToggleInlinePicker(InlinePicker::Proton)),
                lock.is_none(),
                cx,
            )
            .xsmall()
            .dropdown_caret(true);

        let mut col = column().gap_1().child(
            row()
                .gap_2()
                .child(label("Proton").text_size(dp(12.)).flex_1())
                .child(trigger),
        );

        if open {
            let mut list = column()
                .p_1()
                .gap_0p5()
                .rounded_md()
                .bg(BG.rgb())
                .border_1()
                .border_color(BORDER.rgb());
            list = list.child(self.popover_choice_line(
                "pop-proton-auto".into(),
                default_label,
                selected.is_none(),
                Action::Launch(LaunchAction::SetProton(game, None)),
                cx,
            ));
            for tool in &steam.protons {
                let id = tool.id.clone();
                list = list.child(self.popover_choice_line(
                    format!("pop-proton-{id}").into(),
                    tool.display_name.clone(),
                    selected == Some(id.as_str()),
                    Action::Launch(LaunchAction::SetProton(game, Some(id))),
                    cx,
                ));
            }
            col = col.child(list);
        }
        locked_row("pop-proton", col, lock)
    }
}
