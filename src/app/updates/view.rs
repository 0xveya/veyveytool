use super::*;
use gpui::component::switch::Switch;

impl Desktop {
    pub(in crate::app) fn updates_view(
        &mut self,
        scroll: ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.ensure_update_config();
        let provenance = provenance();
        if self.updates.repo_input.is_none() {
            let initial = self
                .updates
                .config
                .repo_dir
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            let input = cx.new(|cx| {
                let mut st = InputState::new(window, cx).placeholder("Auto (clean cache build)");
                if !initial.is_empty() {
                    st.set_value(initial, window, cx);
                }
                st
            });
            let sub = cx.subscribe_in(&input, window, |this, state, event, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let val = state.read(cx).value().to_string();
                    this.apply_repo_dir(val, cx);
                }
            });
            self.updates.repo_input = Some(input);
            self.updates.repo_sub = Some(sub);
        }
        if self.updates.binary_input.is_none() {
            let initial = self.updates.config.binary_path.clone().unwrap_or_default();
            let input = cx.new(|cx| {
                let mut st =
                    InputState::new(window, cx).placeholder("Binary file, folder, or https:// URL");
                if !initial.is_empty() {
                    st.set_value(initial, window, cx);
                }
                st
            });
            let sub = cx.subscribe_in(&input, window, |this, state, event, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let val = state.read(cx).value().to_string();
                    this.apply_binary_path(val, cx);
                }
            });
            self.updates.binary_input = Some(input);
            self.updates.binary_sub = Some(sub);
        }

        let mode = self.updates.config.mode;
        let repo_input = self.updates.repo_input.clone();
        let binary_input = self.updates.binary_input.clone();
        let has_repo = self.updates.config.normalized_repo_dir().is_some();
        let has_binary = self.updates.config.normalized_binary_path().is_some();
        let state = &self.updates;
        let busy = state.checking || state.installing || state.installed.is_some();
        let mut view = card()
            .id("settings-updates")
            .on_prepaint(self.settings_anchor("Updates", scroll, cx))
            .child(
                row()
                    .gap_2()
                    .child(card_title("Updates").flex_1())
                    .child(
                        Button::new("updates-test")
                            .small()
                            .ghost()
                            .label(if state.testing {
                                "Testing…"
                            } else {
                                "Test update"
                            })
                            .disabled(state.testing || state.installing)
                            .tooltip(
                                "Create and remove temporary test folders to verify update permissions, git, cargo, or binary source without installing",
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.test_updates(cx))),
                    )
                    .child(
                        self.button(
                            "updates-check",
                            if state.checking {
                                "Checking…"
                            } else {
                                "Check for updates"
                            },
                            Action::CheckUpdates,
                            !busy,
                            cx,
                        )
                        .small(),
                    ),
            );
        let version = env!("CARGO_PKG_VERSION");
        let installed = if provenance.commit.is_empty() {
            version.to_owned()
        } else if provenance.dirty {
            format!("{version} · {} · with local changes", provenance.short())
        } else {
            format!("{version} · {}", provenance.short())
        };
        view = view.child(
            row()
                .gap_4()
                .child(label("Installed").flex_1())
                .child(muted(installed)),
        );
        view = view.child(
            row()
                .gap_2()
                .items_center()
                .child(label("Mode").flex_1())
                .child(
                    Button::new("updates-mode-source")
                        .small()
                        .ghost()
                        .selected(mode == UpdateMode::Source)
                        .disabled(busy)
                        .label("Source")
                        .tooltip("Build updates from git source (configure a repo folder for incremental compilation)")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_update_mode(UpdateMode::Source, cx);
                        })),
                )
                .child(
                    Button::new("updates-mode-binary")
                        .small()
                        .ghost()
                        .selected(mode == UpdateMode::Binary)
                        .disabled(busy)
                        .label("Binary")
                        .tooltip("Swap in a prebuilt binary from a local file, folder, or HTTP(S) URL")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_update_mode(UpdateMode::Binary, cx);
                        })),
                ),
        );
        view = view.child(
            row()
                .gap_2()
                .items_center()
                .child(label("Auto-update and restart").flex_1())
                .child(
                    Switch::new("updates-auto")
                        .small()
                        .accessibility_label("Auto-update and restart")
                        .tooltip("Check now, at startup and hourly. Install from the saved source in the background, save and restart. Only use sources you trust.")
                        .checked(state.config.auto_update)
                        .disabled(!state.config.auto_update && busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_auto_update(window, cx);
                        })),
                ),
        );
        match mode {
            UpdateMode::Source => {
                if let Some(input) = repo_input {
                    let save_input = input.clone();
                    let clear_input = input.clone();
                    view = view.child(
                        row()
                            .gap_2()
                            .items_center()
                            .child(label("Repo folder").w(px(96.)).flex_shrink_0())
                            .child(Input::new(&input).small().flex_1())
                            .child(
                                Button::new("updates-repo-browse")
                                    .small()
                                    .ghost()
                                    .disabled(busy)
                                    .label("Browse")
                                    .tooltip("Pick a git checkout folder (keeps target/ for incremental builds)")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.browse_update_repo_dir(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("updates-repo-save")
                                    .small()
                                    .ghost()
                                    .disabled(busy)
                                    .label("Save")
                                    .tooltip("Use this repo folder for incremental source updates")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let val = save_input.read(cx).value().to_string();
                                        this.apply_repo_dir(val, cx);
                                    })),
                            )
                            .when(has_repo, |r| {
                                r.child(
                                    Button::new("updates-repo-clear")
                                        .small()
                                        .ghost()
                                        .disabled(busy)
                                        .label("Auto")
                                        .tooltip("Reset to automatic managed cache folder")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            clear_input.update(cx, |st, cx| {
                                                st.set_value("", window, cx);
                                            });
                                            this.apply_repo_dir(String::new(), cx);
                                        })),
                                )
                            }),
                    );
                }
            }
            UpdateMode::Binary => {
                if let Some(input) = binary_input {
                    let save_input = input.clone();
                    let clear_input = input.clone();
                    view = view.child(
                        row()
                            .gap_2()
                            .items_center()
                            .child(label("Binary source").w(px(96.)).flex_shrink_0())
                            .child(Input::new(&input).small().flex_1())
                            .child(
                                Button::new("updates-binary-browse")
                                    .small()
                                    .ghost()
                                    .disabled(busy)
                                    .label("Browse")
                                    .tooltip(
                                        "Pick a local binary file or folder containing veyveytool",
                                    )
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.browse_update_binary_path(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("updates-binary-save")
                                    .small()
                                    .ghost()
                                    .disabled(busy)
                                    .label("Save")
                                    .tooltip("Save binary file, folder, or HTTP(S) URL")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let val = save_input.read(cx).value().to_string();
                                        this.apply_binary_path(val, cx);
                                    })),
                            )
                            .when(has_binary, |r| {
                                r.child(
                                    Button::new("updates-binary-clear")
                                        .small()
                                        .ghost()
                                        .disabled(busy)
                                        .label("Clear")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            clear_input.update(cx, |st, cx| {
                                                st.set_value("", window, cx);
                                            });
                                            this.apply_binary_path(String::new(), cx);
                                        })),
                                )
                            }),
                    );
                }
            }
        }
        let state = &self.updates;
        let unsupported_reason = veyveytool_update::unsupported_for(&provenance, &state.config);
        if let Some(reason) = &unsupported_reason {
            view = view.child(muted(reason.clone()));
        }
        if unsupported_reason.is_none() {
            match &state.status {
                None => {}
                Some(Err(error)) => {
                    view = view.child(
                        label(format!("Couldn't check: {error}"))
                            .text_color(rgb(0xf85149))
                            .text_size(px(12.)),
                    );
                    if let Some(diag) = state.check_diagnostics.clone() {
                        view = view.child(
                            row().child(
                                Button::new("updates-check-copy-diag")
                                    .xsmall()
                                    .ghost()
                                    .label("Copy diagnostics")
                                    .tooltip("Copy troubleshooting details to share")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            diag.clone(),
                                        ));
                                        this.set_status("Copied update diagnostics".into(), false);
                                        cx.notify();
                                    })),
                            ),
                        );
                    }
                }
                Some(Ok(Status::UpToDate)) => {
                    view = view.child(
                        row()
                            .gap_4()
                            .child(label("Latest").flex_1())
                            .child(muted("Up to date")),
                    );
                }
                Some(Ok(Status::Diverged { remote_commit })) => {
                    view = view.child(row().gap_4().child(label("Latest").flex_1()).child(muted(
                        format!(
                            "{} · this build isn't on {}",
                            remote_commit.get(..7).unwrap_or(remote_commit),
                            provenance.branch
                        ),
                    )));
                }
                Some(Ok(Status::Available {
                    commit,
                    changes,
                    version,
                    changelog,
                })) => {
                    let count = if mode == UpdateMode::Binary {
                        version.clone().unwrap_or_else(|| "Binary ready".to_owned())
                    } else {
                        let short = match version {
                            Some(version) => {
                                format!("{version} · {}", commit.get(..7).unwrap_or(commit))
                            }
                            None => commit.get(..7).unwrap_or(commit).to_owned(),
                        };
                        format!(
                            "{short} · {} new {}",
                            changes.len(),
                            if changes.len() == 1 {
                                "commit"
                            } else {
                                "commits"
                            }
                        )
                    };
                    view = view.child(
                        row()
                            .gap_4()
                            .child(label("Latest").flex_1())
                            .child(muted(count)),
                    );
                    if let Some(changelog) = changelog {
                        // The new version's CHANGELOG.md sections inline (no
                        // nested scroll box: the page's wheel steals it), the
                        // newest few unless "Show older versions" was clicked.
                        let limit = (!self.updates.changelog_all).then_some(CHANGELOG_VERSIONS);
                        let (notes, hidden) = changelog_view(changelog, limit);
                        view = view.child(notes);
                        if hidden > 0 {
                            view = view.child(
                                row().child(
                                    Button::new("updates-changelog-all")
                                        .label(format!(
                                            "Show {hidden} older {}",
                                            if hidden == 1 { "version" } else { "versions" }
                                        ))
                                        .xsmall()
                                        .ghost()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.updates.changelog_all = true;
                                            cx.notify();
                                        })),
                                ),
                            );
                        }
                        view = view.child(card_title("Commits").text_size(px(12.)).pt_1());
                    } else if !changes.is_empty() {
                        view = view.child(card_title("What's new").text_size(px(12.)).pt_1());
                    }
                    for Change {
                        commit,
                        date,
                        subject,
                    } in changes.iter().take(12)
                    {
                        view = view.child(
                            row()
                                .gap_3()
                                .child(
                                    muted(date.clone())
                                        .text_size(px(11.))
                                        .w(px(70.))
                                        .flex_shrink_0(),
                                )
                                .child(
                                    label(subject.clone())
                                        .text_size(px(12.))
                                        .truncate()
                                        .flex_1(),
                                )
                                .child(
                                    muted(commit.get(..7).unwrap_or(commit).to_owned())
                                        .text_size(px(11.))
                                        .flex_shrink_0(),
                                ),
                        );
                    }
                    if changes.len() > 12 {
                        view = view.child(
                            muted(format!("… {} more", changes.len() - 12)).text_size(px(11.)),
                        );
                    }
                    if let Some(done) = &state.installed {
                        view = view.child(
                            row()
                                .gap_2()
                                .child(label(format!("Installed {done}")).flex_1())
                                .child(
                                    self.button(
                                        "updates-restart",
                                        "Restart",
                                        Action::RestartApp,
                                        true,
                                        cx,
                                    )
                                    .small()
                                    .primary(),
                                ),
                        );
                    } else {
                        view = view.child(
                        self.button(
                            "updates-install",
                            if state.installing { "Updating…" } else { "Update" },
                            Action::InstallUpdate(commit.clone()),
                            !state.installing && !state.checking,
                            cx,
                        )
                        .small()
                        .primary()
                        .tooltip(if mode == UpdateMode::Binary {
                            "Swaps in the configured binary (the old one is kept as .old)"
                        } else if has_repo {
                            "Builds this commit incrementally in your configured repo folder, then replaces the binary (the old one is kept as .old)"
                        } else {
                            "Builds this commit in a separate checkout, then replaces the binary (the old one is kept as .old)"
                        }),
                    );
                    }
                }
            }
        }
        if state.installing
            && let Some(step) = &state.progress
        {
            view = view.child(progress_view(step, self.appearance.accent()));
        }
        if let Some(error) = &state.install_error {
            view = view.child(
                label(error.clone())
                    .text_color(rgb(0xf85149))
                    .text_size(px(12.)),
            );
            if let Some(diag) = state.install_diagnostics.clone() {
                view = view.child(
                    row().child(
                        Button::new("updates-install-copy-diag")
                            .xsmall()
                            .ghost()
                            .label("Copy diagnostics")
                            .tooltip("Copy troubleshooting details to share")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(diag.clone()));
                                this.set_status("Copied update diagnostics".into(), false);
                                cx.notify();
                            })),
                    ),
                );
            }
        }
        if let Some(report) = &state.test_report {
            let mut box_view = column().gap_1().pt_1();
            for check in &report.checks {
                box_view = box_view.child(
                    row()
                        .gap_2()
                        .items_start()
                        .child(
                            icon(if check.ok { "check" } else { "close" })
                                .size(px(14.))
                                .text_color(rgb(if check.ok {
                                    self.appearance.accent()
                                } else {
                                    0xf85149
                                })),
                        )
                        .child(label(check.name.clone()).text_size(px(12.)).flex_shrink_0())
                        .child(
                            muted(check.detail.clone())
                                .text_size(px(11.))
                                .when(!check.ok, |m| m.text_color(rgb(0xf85149)))
                                .flex_1(),
                        ),
                );
            }
            let diag = report.diagnostics.clone();
            box_view = box_view.child(
                row().pt_1().child(
                    Button::new("updates-test-copy-diag")
                        .xsmall()
                        .ghost()
                        .label("Copy diagnostics")
                        .tooltip("Copy test results and environment details to share")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(diag.clone()));
                            this.set_status("Copied update diagnostics".into(), false);
                            cx.notify();
                        })),
                ),
            );
            view = view.child(box_view);
        }
        view
    }

    /// The sidebar's update button (like T3 Code's): Update available ->
    /// Updating… -> Restart to update (click twice), or Update failed.
    pub(in crate::app) fn update_button(
        &self,
        rail: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = &self.updates;
        let accent = self.appearance.accent();
        let (text, tip, action, color): (String, String, Action, u32) = if state.installing {
            (
                "Updating…".into(),
                match &state.progress {
                    Some(Step::Fetching) | None => "Downloading the new version".into(),
                    Some(Step::FetchingDependencies) => "Fetching dependencies".into(),
                    Some(Step::Building {
                        compiled, total, ..
                    }) if *total > 0 => {
                        format!("Building · {compiled} / {total} crates")
                    }
                    Some(Step::Building { .. }) => "Building".into(),
                    Some(Step::Installing) => "Installing".into(),
                },
                Action::Go(Destination::Settings("Updates")),
                MUTED,
            )
        } else if let Some(error) = &state.install_error {
            (
                "Update failed".into(),
                error
                    .lines()
                    .next()
                    .unwrap_or("The update failed")
                    .to_owned(),
                Action::Go(Destination::Settings("Updates")),
                0xf85149,
            )
        } else if let Some(done) = &state.installed {
            if state.confirm_restart {
                (
                    "Restart now?".into(),
                    "Click again to restart; your work is saved first".into(),
                    Action::RestartApp,
                    accent,
                )
            } else {
                (
                    "Restart to update".into(),
                    format!("Update {done} is installed. Click to restart"),
                    Action::ConfirmRestart,
                    accent,
                )
            }
        } else if let Some(Ok(Status::Available {
            commit,
            changes,
            version,
            ..
        })) = state.status.as_ref().filter(|_| state.available())
        {
            (
                "Update available".into(),
                format!(
                    "{} · {} new {}. Click to build and install",
                    version
                        .as_deref()
                        .unwrap_or_else(|| commit.get(..7).unwrap_or(commit)),
                    changes.len(),
                    if changes.len() == 1 {
                        "commit"
                    } else {
                        "commits"
                    },
                ),
                Action::InstallUpdate(commit.clone()),
                accent,
            )
        } else {
            return None;
        };
        let button = Button::new("sidebar-update")
            .ghost()
            .w_full()
            .accessibility_label(text.clone())
            .tooltip(tip)
            .child(
                row()
                    .w_full()
                    .gap_3()
                    .when(rail, |r| r.justify_center())
                    .text_color(rgb(color))
                    .child(icon(if state.installing {
                        "refresh"
                    } else {
                        "arrow-down"
                    }))
                    .when(!rail, |r| r.child(label(text))),
            )
            .on_click(
                cx.listener(move |this, _, window, cx| this.action(action.clone(), window, cx)),
            );
        Some(button.into_any_element())
    }
}
