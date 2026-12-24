use super::*;
use gpui::component::switch::Switch;
use veyveytool_update::Provenance;

impl Desktop {
    pub(in crate::app) fn updates_view(
        &mut self,
        scroll: ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.ensure_update_config();
        let provenance = provenance();
        self.ensure_update_inputs(window, cx);

        let mode = self.updates.config.mode;
        let state = &self.updates;
        let busy = state.checking || state.installing || state.installed.is_some();
        let no_auto_update = state.config.no_auto_update();
        let unsupported_reason = veyveytool_update::unsupported_for(&provenance, &state.config);
        let (title, action) = state.primary_action();
        let enabled =
            !state.checking && !state.installing && !state.testing && unsupported_reason.is_none();
        let anchor = self.settings_anchor("Updates", scroll, cx);
        let show_test = state.testing
            || state.install_error.is_some()
            || state.status.as_ref().is_some_and(Result::is_err);
        let mut view = widgets::SettingsSection::new("Updates");
        if show_test {
            view = view.action(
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
                        "Create and remove temporary test folders to verify update permissions, git, cargo, releases or binary source without installing",
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.test_updates(cx))),
            );
        }
        let mut view = view.action(
            (self
                .button("updates-action", title, action, enabled, cx)
                .small()
                .primary())
            .when_some(unsupported_reason.clone(), |button, reason| {
                button.tooltip(reason)
            }),
        );
        let installed = installed_version_label(env!("CARGO_PKG_VERSION"), &provenance);
        view = view
            .child(
                row()
                    .gap_4()
                    .child(label("Installed").flex_1())
                    .child(muted(installed)),
            )
            .child(self.updates_mode_row(mode, busy, cx))
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .child(label("Auto-update and restart").flex_1())
                    .child(
                        Switch::new("updates-auto")
                            .small()
                            .accessibility_label("Auto-update and restart")
                            .tooltip(no_auto_update.unwrap_or("Check now, at startup and hourly. Install updates in the background, save and restart. Only use sources you trust."))
                            .checked(state.config.auto_update && no_auto_update.is_none())
                            .disabled(no_auto_update.is_some() || !state.config.auto_update && busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_auto_update(window, cx);
                            })),
                    ),
            );
        if let Some(source_row) = self.updates_source_row(busy, cx) {
            view = view.child(source_row);
        }
        if let Some(reason) = &unsupported_reason {
            view = view.child(muted(reason.clone()));
        } else {
            view = self.updates_status_section(view, &provenance, cx);
        }
        if self.updates.installing
            && let Some(step) = &self.updates.progress
        {
            view = view.child(progress_view(step, mode, self.ui.appearance.accent()));
        }
        if let Some(error) = &self.updates.install_error {
            view = view.child(
                label(error.clone())
                    .text_color(Theme::global(cx).danger)
                    .text_size(px(12.)),
            );
            if let Some(diag) = self.updates.install_diagnostics.clone() {
                view = view.child(row().child(self.copy_diagnostics_button(
                    "updates-install-copy-diag",
                    "Copy troubleshooting details to share",
                    diag,
                    cx,
                )));
            }
        }
        if let Some(report) = &self.updates.test_report {
            view = view.child(self.updates_test_report(report, cx));
        }
        view.view().id("settings-updates").on_prepaint(anchor)
    }

    fn ensure_update_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
    }

    fn updates_mode_row(&self, mode: UpdateMode, busy: bool, cx: &Context<Self>) -> Div {
        row()
            .gap_2()
            .items_center()
            .child(label("Mode").flex_1())
            .child(
                Button::new("updates-mode-release")
                    .small()
                    .ghost()
                    .selected(mode == UpdateMode::Release)
                    .disabled(busy)
                    .label("Releases")
                    .tooltip("Download the newest published version")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_update_mode(UpdateMode::Release, cx);
                    })),
            )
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
            )
    }

    fn updates_source_row(&self, busy: bool, cx: &Context<Self>) -> Option<Div> {
        let config = &self.updates.config;
        match config.mode {
            UpdateMode::Release => None,
            UpdateMode::Source => {
                let input = self.updates.repo_input.clone()?;
                let save_input = input.clone();
                let clear_input = input.clone();
                Some(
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
                        .when(config.normalized_repo_dir().is_some(), |r| {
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
                )
            }
            UpdateMode::Binary => {
                let input = self.updates.binary_input.clone()?;
                let save_input = input.clone();
                let clear_input = input.clone();
                Some(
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
                                .tooltip("Pick a local binary file")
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
                        .when(config.normalized_binary_path().is_some(), |r| {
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
                )
            }
        }
    }

    fn updates_status_section(
        &self,
        mut view: widgets::SettingsSection,
        provenance: &veyveytool_update::Provenance,
        cx: &Context<Self>,
    ) -> widgets::SettingsSection {
        let state = &self.updates;
        match &state.status {
            None => view,
            Some(Err(error)) => {
                view = view.child(
                    label(format!("Couldn't check: {error}"))
                        .text_color(Theme::global(cx).danger)
                        .text_size(px(12.)),
                );
                if let Some(diag) = state.check_diagnostics.clone() {
                    view = view.child(row().child(self.copy_diagnostics_button(
                        "updates-check-copy-diag",
                        "Copy troubleshooting details to share",
                        diag,
                        cx,
                    )));
                }
                view
            }
            Some(Ok(Status::UpToDate)) => view.child(
                row()
                    .gap_4()
                    .child(label("Latest").flex_1())
                    .child(muted("Up to date")),
            ),
            Some(Ok(Status::Diverged { remote_commit })) => view.child(
                row()
                    .gap_4()
                    .child(label("Latest").flex_1())
                    .child(muted(format!(
                        "{} · this build isn't on {}",
                        short_commit(remote_commit),
                        provenance.branch
                    ))),
            ),
            Some(Ok(Status::Available {
                commit,
                changes,
                version,
                changelog,
            })) => self.updates_available_section(
                view,
                commit,
                changes,
                version.as_deref(),
                changelog.as_deref(),
                cx,
            ),
        }
    }

    fn updates_available_section(
        &self,
        mut view: widgets::SettingsSection,
        commit: &str,
        changes: &[Change],
        version: Option<&str>,
        changelog: Option<&str>,
        cx: &Context<Self>,
    ) -> widgets::SettingsSection {
        let mode = self.updates.config.mode;
        let count = available_update_summary(mode, commit, version, changes.len());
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
            if !changes.is_empty() {
                view = view.child(card_title("Commits").text_size(px(12.)).pt_1());
            }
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
                        muted(short_commit(commit).to_owned())
                            .text_size(px(11.))
                            .flex_shrink_0(),
                    ),
            );
        }
        if changes.len() > 12 {
            view = view.child(muted(format!("… {} more", changes.len() - 12)).text_size(px(11.)));
        }
        if let Some(done) = &self.updates.installed {
            view = view.child(label(format!("Installed {done}")));
        }
        view
    }

    fn updates_test_report(&self, report: &SelfTestReport, cx: &Context<Self>) -> Div {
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
                                self.ui.appearance.accent()
                            } else {
                                0xf85149
                            })),
                    )
                    .child(label(check.name.clone()).text_size(px(12.)).flex_shrink_0())
                    .child(
                        muted(check.detail.clone())
                            .text_size(px(11.))
                            .when(!check.ok, |m| m.text_color(Theme::global(cx).danger))
                            .flex_1(),
                    ),
            );
        }
        box_view.child(row().pt_1().child(self.copy_diagnostics_button(
            "updates-test-copy-diag",
            "Copy test results and environment details to share",
            report.diagnostics.clone(),
            cx,
        )))
    }

    fn copy_diagnostics_button(
        &self,
        id: &'static str,
        tooltip: &'static str,
        diag: String,
        cx: &Context<Self>,
    ) -> Button {
        Button::new(id)
            .xsmall()
            .ghost()
            .label("Copy diagnostics")
            .tooltip(tooltip)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(diag.clone()));
                this.set_status("Copied update diagnostics".into(), false);
                cx.notify();
            }))
    }

    pub(in crate::app) fn update_button(
        &self,
        rail: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = &self.updates;
        let accent = self.ui.appearance.accent();
        let (text, action) = state.primary_action();
        let (tip, color) = if state.installing {
            let progress = match &state.progress {
                Some(Step::Fetching) | None => "Downloading the new version".into(),
                Some(Step::FetchingDependencies) => "Fetching dependencies".into(),
                Some(Step::Building {
                    compiled, total, ..
                }) if *total > 0 => {
                    format!("Building · {compiled} / {total} crates")
                }
                Some(Step::Building { .. }) => "Building".into(),
                Some(Step::Installing) => "Installing".into(),
            };
            (progress, MUTED)
        } else if let Some(done) = &state.installed {
            (format!("Save and restart to use {done}"), accent)
        } else if let Some(Ok(Status::Available {
            version, commit, ..
        })) = &state.status
        {
            if state.checking {
                return None;
            }
            let target = version
                .as_deref()
                .unwrap_or_else(|| commit.get(..7).unwrap_or(commit));
            if let Some(error) = &state.install_error {
                (format!("Retry update to {target} · {error}"), 0xf85149)
            } else {
                (format!("Install {target}"), accent)
            }
        } else {
            return None;
        };
        let button = Button::new("sidebar-update")
            .ghost()
            .w_full()
            .accessibility_label(text)
            .tooltip(tip)
            .child(
                row()
                    .w_full()
                    .gap_3()
                    .when(rail, |r| r.justify_center())
                    .text_color(rgb(color))
                    .child(icon(if state.installing || state.installed.is_some() {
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

impl Updates {
    fn primary_action(&self) -> (&'static str, Action) {
        if self.installing {
            ("Updating…", Action::Go(Destination::Settings("Updates")))
        } else if self.installed.is_some() {
            ("Restart to update", Action::RestartApp)
        } else if self.checking {
            ("Checking…", Action::CheckUpdates)
        } else if let Some(Ok(Status::Available { commit, .. })) = &self.status {
            let label = if self.install_error.is_some() {
                "Retry update"
            } else {
                "Update"
            };
            (label, Action::InstallUpdate(commit.clone()))
        } else {
            ("Check for updates", Action::CheckUpdates)
        }
    }
}

fn short_commit(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

/// The running version with the commit it was built from, if known.
fn installed_version_label(version: &str, provenance: &Provenance) -> String {
    if provenance.commit.is_empty() {
        version.to_owned()
    } else if provenance.dirty {
        format!("{version} · {} · with local changes", provenance.short())
    } else {
        format!("{version} · {}", provenance.short())
    }
}

fn available_update_summary(
    mode: UpdateMode,
    commit: &str,
    version: Option<&str>,
    commits: usize,
) -> String {
    match mode {
        UpdateMode::Binary => return version.unwrap_or("Binary ready").to_owned(),
        UpdateMode::Release => return version.unwrap_or(commit).to_owned(),
        UpdateMode::Source => {}
    }
    let short = short_commit(commit);
    let build = version.map_or_else(|| short.to_owned(), |v| format!("{v} · {short}"));
    let noun = if commits == 1 { "commit" } else { "commits" };
    format!("{build} · {commits} new {noun}")
}

#[cfg(test)]
mod tests {
    use super::{
        Action, Provenance, Status, UpdateMode, Updates, available_update_summary,
        installed_version_label,
    };

    #[test]
    fn installed_version_names_its_build() {
        let mut built = Provenance {
            commit: "0123456789abcdef".into(),
            ..Provenance::default()
        };
        assert_eq!(installed_version_label("0.5.1", &built), "0.5.1 · 0123456");
        built.dirty = true;
        assert_eq!(
            installed_version_label("0.5.1", &built),
            "0.5.1 · 0123456 · with local changes"
        );
        built.commit.clear();
        assert_eq!(installed_version_label("0.5.1", &built), "0.5.1");
    }

    #[test]
    fn available_update_counts_commits_only_for_source_updates() {
        let summary = |mode, version, commits| {
            available_update_summary(mode, "0123456789abcdef", version, commits)
        };
        let source = UpdateMode::Source;
        assert_eq!(summary(source, None, 1), "0123456 · 1 new commit");
        assert_eq!(
            summary(source, Some("0.5.2"), 3),
            "0.5.2 · 0123456 · 3 new commits"
        );
        assert_eq!(summary(UpdateMode::Binary, Some("0.5.2"), 3), "0.5.2");
        assert_eq!(summary(UpdateMode::Binary, None, 0), "Binary ready");
    }

    #[test]
    fn the_main_button_does_what_comes_next() {
        let mut updates = Updates::default();
        let (text, action) = updates.primary_action();
        assert_eq!(text, "Check for updates");
        assert!(matches!(action, Action::CheckUpdates));
        for status in [Ok(Status::UpToDate), Err("offline".into())] {
            updates.status = Some(status);
            assert_eq!(updates.primary_action().0, "Check for updates");
        }

        updates.status = Some(Ok(Status::Available {
            commit: "abc".into(),
            changes: Vec::new(),
            version: None,
            changelog: None,
        }));
        let (text, action) = updates.primary_action();
        assert_eq!(text, "Update");
        assert!(matches!(action, Action::InstallUpdate(commit) if commit == "abc"));
        updates.install_error = Some("no space".into());
        assert_eq!(updates.primary_action().0, "Retry update");

        // What's going on now matters more than what was found.
        updates.checking = true;
        assert_eq!(updates.primary_action().0, "Checking…");
        updates.installed = Some("0.9.0".into());
        assert!(matches!(updates.primary_action().1, Action::RestartApp));
        updates.installing = true;
        assert_eq!(updates.primary_action().0, "Updating…");
    }
}
