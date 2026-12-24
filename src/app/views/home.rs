use super::*;
use veyveytool_core::connection::Process;

impl Desktop {
    pub(super) fn home_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let header = page_header()
            .child(page_title("Home"))
            .child(div().flex_1())
            .child(
                self.button(
                    "edit-pins",
                    if self.ui.editing_pins {
                        "Done"
                    } else {
                        "Customize pins"
                    },
                    Action::EditPins,
                    true,
                    cx,
                )
                .ghost()
                .tooltip("Pinned features appear in the sidebar and get Ctrl+1–9 shortcuts")
                .when(!self.ui.editing_pins, |s| s.icon(icon("pin"))),
            );
        let content = if self.ui.editing_pins {
            self.pins_editor(cx)
        } else {
            let room =
                scale::units(window.viewport_size().width) - self.sidebar_width(window) - 32.;
            self.home_cards(room >= 820., cx)
        };
        let scroll = self.ui.scrolls.entry("home".into()).or_default().clone();
        column()
            .flex_1()
            .child(header)
            .child(
                div()
                    .id("home-page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .vertical_scrollbar(&scroll)
                    .child(column().gap_5().p_4().child(content)),
            )
            .into_any_element()
    }

    /// Every feature of the game with its pin switch and place in the sidebar.
    fn pins_editor(&self, cx: &Context<Self>) -> Div {
        let game = self.context().game;
        let rows = Section::ALL
            .into_iter()
            .filter(|section| section.available(game))
            .map(|section| self.pin_row(section, cx));
        card().gap_1().p_2().max_w(dp(640.)).children(rows)
    }

    fn pin_row(&self, section: Section, cx: &Context<Self>) -> Div {
        let pinned = self.ui.pins.contains(section);
        row()
            .h(dp(44.))
            .gap_3()
            .px_2()
            .rounded_md()
            .hover(|s| s.bg(rgb(HOVER)))
            .child(icon(section_icon(section)))
            .child(label(section.label()).flex_1())
            .child(
                self.icon_button(
                    format!("up-{section:?}"),
                    "arrow-up",
                    "Move up",
                    Action::Pin(PinEdit::Move(section, -1)),
                    pinned,
                    cx,
                )
                .small(),
            )
            .child(
                self.icon_button(
                    format!("down-{section:?}"),
                    "arrow-down",
                    "Move down",
                    Action::Pin(PinEdit::Move(section, 1)),
                    pinned,
                    cx,
                )
                .small(),
            )
            .child(
                scale::switch(SharedString::from(format!("edit-{section:?}")))
                    .accessibility_label(format!("Pin {}", section.label()))
                    .checked(pinned)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action(Action::Pin(PinEdit::Toggle(section)), window, cx)
                    })),
            )
    }

    /// The selected game, with status and general tools beside it when `wide`.
    fn home_cards(&self, wide: bool, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .gap_4()
            .items_start()
            .when(!wide, |s| s.flex_col())
            .child(
                column()
                    .flex_1()
                    .when(!wide, |s| s.w_full())
                    .gap_4()
                    .child(self.game_card(cx)),
            )
            .child(
                column()
                    .when(!wide, |s| s.w_full())
                    .gap_4()
                    .when(wide, |s| s.w(dp(280.)).flex_shrink_0())
                    .child(self.health_card(cx))
                    .child(self.tools_card(cx)),
            )
    }

    fn health_card(&self, cx: &Context<Self>) -> Div {
        let update = home_update_summary(&self.updates);
        let hotkeys = home_hotkeys_summary(
            &self.hotkeys.config.entries,
            self.hotkeys.desktop_kind.in_process(),
            self.hotkeys.active,
        );
        let errors = self.feedback.errors.len();
        let error_label = match errors {
            0 => "No errors".to_owned(),
            1 => "1 error".to_owned(),
            n => format!("{n} errors"),
        };
        let open_settings = |page: SettingsPage| {
            cx.listener(move |this, _, window, cx| {
                this.action(Action::SettingsPage(page), window, cx);
                this.action(Action::Go(Destination::Tab(Tab::Settings)), window, cx);
            })
        };
        let update_action = match update.action {
            HomeUpdateAction::Restart => self
                .button(
                    "home-update-restart",
                    "Restart",
                    Action::RestartApp,
                    true,
                    cx,
                )
                .xsmall()
                .primary()
                .into_any_element(),
            HomeUpdateAction::Install(commit) => self
                .button(
                    "home-update-install",
                    "Update",
                    Action::InstallUpdate(commit),
                    true,
                    cx,
                )
                .xsmall()
                .primary()
                .into_any_element(),
            HomeUpdateAction::Check { busy } => self
                .icon_button(
                    "home-update-check",
                    "refresh",
                    "Check for updates",
                    Action::CheckUpdates,
                    !busy,
                    cx,
                )
                .xsmall()
                .into_any_element(),
        };
        let update_row = row()
            .id("home-health-updates")
            .gap_2()
            .p_2()
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .on_click(open_settings(SettingsPage::Updates))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .child(label(format!("v{}", env!("CARGO_PKG_VERSION"))).text_size(dp(13.)))
                    .child(
                        label(update.detail)
                            .text_size(dp(12.))
                            .text_color(if update.is_error {
                                Theme::global(cx).danger
                            } else if update.highlight {
                                rgb(self.ui.appearance.accent()).into()
                            } else {
                                rgb(MUTED).into()
                            })
                            .truncate(),
                    ),
            )
            .child(update_action);
        let hotkeys_row = row()
            .id("home-health-hotkeys")
            .gap_2()
            .p_2()
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .on_click(open_settings(SettingsPage::Hotkeys))
            .child(label("Hotkeys").text_size(dp(13.)).flex_1())
            .child(muted(hotkeys).text_size(dp(12.)));
        let errors_row = row()
            .id("home-health-errors")
            .gap_2()
            .p_2()
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .on_click(cx.listener(|this, _, window, cx| {
                this.action(
                    Action::Go(Destination::Feature(Section::Events)),
                    window,
                    cx,
                );
            }))
            .child(label("Session").text_size(dp(13.)).flex_1())
            .child(
                label(error_label)
                    .text_size(dp(12.))
                    .text_color(if errors > 0 {
                        Theme::global(cx).danger
                    } else {
                        rgb(MUTED).into()
                    }),
            );
        card()
            .gap_0p5()
            .p_2()
            .child(update_row)
            .child(hotkeys_row)
            .child(errors_row)
    }

    fn game_card(&self, cx: &Context<Self>) -> Div {
        let context = self.context();
        let attached = self.snapshot.connection.is_some();
        let idle = self.practice.pending.is_none();
        let connection_label = self
            .snapshot
            .connection
            .clone()
            .unwrap_or_else(|| "Not attached".into());
        let title = row()
            .gap_3()
            .items_center()
            .child(
                column()
                    .flex_1()
                    .gap_1()
                    .child(
                        label(context.game.to_string())
                            .text_size(dp(22.))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(muted(connection_label).text_size(dp(12.))),
            )
            .when(!attached, |r| {
                r.child(self.button("choose-game", "Switch game", Action::GamePicker, idle, cx))
            });
        let actions = row()
            .gap_2()
            .child(
                self.button(
                    "continue",
                    format!("Continue {}", context.section.label()),
                    Action::Go(Destination::Tab(Tab::Practice)),
                    true,
                    cx,
                )
                .primary(),
            )
            .child(if attached {
                self.button("detach", "Detach", Action::Detach, idle, cx)
            } else {
                self.button("scan", "Scan", Action::Scan, idle, cx)
                    .icon(icon("refresh"))
                    .tooltip("Scan for a running game to attach")
            });
        let mut game_card = card().p_5().gap_4().child(title).child(actions);
        if attached {
            return game_card;
        }
        let processes = processes_of(&self.snapshot.processes, context.game);
        if self.snapshot.scanned && processes.is_empty() {
            game_card = game_card.child(muted("No matching process found"));
        }
        game_card.children(processes.into_iter().map(|process| {
            let pid = process.pid;
            row()
                .gap_2()
                .child(label(process.label.clone()).flex_1())
                .child(
                    self.button(
                        format!("attach-{pid}"),
                        "Attach",
                        Action::Attach(pid),
                        idle,
                        cx,
                    )
                    .small(),
                )
        }))
    }

    fn tools_card(&self, cx: &Context<Self>) -> Div {
        let game = self.context().game;
        let tools = [Section::AttachOptions, Section::Diagnostics]
            .into_iter()
            .filter(|section| section.available(game))
            .map(|section| {
                div()
                    .id(SharedString::from(format!("tool-feature-{section:?}")))
                    .flex()
                    .flex_col()
                    .p_2()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .role(Role::Button)
                    .aria_label(section.label())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action(Action::Go(Destination::Feature(section)), window, cx)
                    }))
                    .child(label(section.label()))
            });
        card().gap_1().p_2().children(tools)
    }

    pub(super) fn attach_feedback(&self, cx: &Context<Self>) -> AnyElement {
        let processes = processes_of(&self.snapshot.processes, self.context().game);
        let mut view = row()
            .flex_wrap()
            .gap_3()
            .p_3()
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_md();
        if processes.is_empty() {
            view = view.child(muted("No matching process found"));
        }
        for process in processes {
            view = view.child(self.button(
                format!("process-{}", process.pid),
                process.label.clone(),
                Action::Attach(process.pid),
                self.practice.pending.is_none(),
                cx,
            ));
        }
        view.into_any_element()
    }
}

#[derive(Debug, PartialEq, Eq)]
enum HomeUpdateAction {
    Restart,
    Install(String),
    Check { busy: bool },
}

#[derive(Debug, PartialEq, Eq)]
struct HomeUpdateSummary {
    detail: String,
    action: HomeUpdateAction,
    highlight: bool,
    is_error: bool,
}

fn home_update_summary(updates: &updates::Updates) -> HomeUpdateSummary {
    use veyveytool_update::Status;
    if let Some(version) = &updates.installed {
        return HomeUpdateSummary {
            detail: format!("Restart for {version}"),
            action: HomeUpdateAction::Restart,
            highlight: true,
            is_error: false,
        };
    }
    if updates.installing {
        return HomeUpdateSummary {
            detail: "Installing update…".into(),
            action: HomeUpdateAction::Check { busy: true },
            highlight: true,
            is_error: false,
        };
    }
    if updates.checking {
        return HomeUpdateSummary {
            detail: "Checking…".into(),
            action: HomeUpdateAction::Check { busy: true },
            highlight: false,
            is_error: false,
        };
    }
    if updates.install_error.is_some() {
        return HomeUpdateSummary {
            detail: "Update failed".into(),
            action: HomeUpdateAction::Check { busy: false },
            highlight: false,
            is_error: true,
        };
    }
    match &updates.status {
        Some(Ok(Status::Available {
            commit, version, ..
        })) => {
            let label = version.as_deref().unwrap_or_else(|| {
                let short = commit.trim_start_matches('v');
                short.get(..7).unwrap_or(short)
            });
            HomeUpdateSummary {
                detail: format!("Update available ({label})"),
                action: HomeUpdateAction::Install(commit.clone()),
                highlight: true,
                is_error: false,
            }
        }
        Some(Ok(Status::UpToDate)) => HomeUpdateSummary {
            detail: "Up to date".into(),
            action: HomeUpdateAction::Check { busy: false },
            highlight: false,
            is_error: false,
        },
        Some(Ok(Status::Diverged { .. })) => HomeUpdateSummary {
            detail: "Local changes".into(),
            action: HomeUpdateAction::Check { busy: false },
            highlight: false,
            is_error: false,
        },
        Some(Err(_)) => HomeUpdateSummary {
            detail: "Check failed".into(),
            action: HomeUpdateAction::Check { busy: false },
            highlight: false,
            is_error: true,
        },
        None => HomeUpdateSummary {
            detail: "Not checked".into(),
            action: HomeUpdateAction::Check { busy: false },
            highlight: false,
            is_error: false,
        },
    }
}

fn home_hotkeys_summary(
    entries: &[veyveytool_core::desktop_hotkeys::Hotkey],
    in_process: bool,
    active: bool,
) -> String {
    let bound = entries
        .iter()
        .filter(|h| !h.combo.trim().is_empty() || !h.pad.trim().is_empty())
        .count();
    if bound == 0 {
        "None".into()
    } else if in_process && !active {
        format!("{bound} paused")
    } else if in_process {
        format!("{bound} active")
    } else {
        format!("{bound} set")
    }
}

/// The running processes that are `game`, which are the ones it can attach to.
pub(in crate::app) fn processes_of(processes: &[Process], game: Game) -> Vec<&Process> {
    processes.iter().filter(|p| p.game == game).collect()
}

#[cfg(test)]
mod tests {
    use super::{
        Game, HomeUpdateAction, Process, home_hotkeys_summary, home_update_summary, processes_of,
        updates::Updates,
    };
    use veyveytool_core::desktop_hotkeys::Hotkey;
    use veyveytool_update::Status;

    #[test]
    fn only_processes_of_the_selected_game_can_be_attached() {
        let process = |pid, game| Process {
            pid,
            game,
            label: format!("process {pid}"),
        };
        let running = [
            process(1, Game::EldenRing),
            process(2, Game::DarkSouls3),
            process(3, Game::EldenRing),
        ];
        let pids = |game| -> Vec<u32> {
            let found = processes_of(&running, game);
            found.into_iter().map(|p| p.pid).collect()
        };
        assert_eq!(pids(Game::EldenRing), [1, 3]);
        assert!(pids(Game::DarkSouls1).is_empty());
    }

    #[test]
    fn home_update_summary_reflects_each_state() {
        let mut u = Updates::default();
        assert_eq!(home_update_summary(&u).detail, "Not checked");
        u.checking = true;
        assert_eq!(
            home_update_summary(&u).action,
            HomeUpdateAction::Check { busy: true }
        );
        u.checking = false;
        u.status = Some(Ok(Status::Available {
            commit: "v0.5.5".into(),
            version: Some("0.5.5".into()),
            changelog: None,
            changes: Vec::new(),
        }));
        let available = home_update_summary(&u);
        assert!(available.highlight);
        assert_eq!(available.action, HomeUpdateAction::Install("v0.5.5".into()));
        u.installed = Some("0.5.5".into());
        assert_eq!(home_update_summary(&u).action, HomeUpdateAction::Restart);
    }

    #[test]
    fn home_hotkeys_summary_counts_bound_entries_and_pause_state() {
        let bound = Hotkey {
            game: "dark-souls-1".into(),
            games: Vec::new(),
            command: "no-death".into(),
            value: None,
            combo: "F5".into(),
            pad: String::new(),
        };
        let empty = Hotkey {
            combo: String::new(),
            ..bound.clone()
        };
        assert_eq!(
            home_hotkeys_summary(std::slice::from_ref(&empty), true, true),
            "None"
        );
        assert_eq!(
            home_hotkeys_summary(&[bound.clone(), empty], true, true),
            "1 active"
        );
        assert_eq!(
            home_hotkeys_summary(std::slice::from_ref(&bound), true, false),
            "1 paused"
        );
        assert_eq!(home_hotkeys_summary(&[bound], false, true), "1 set");
    }
}
