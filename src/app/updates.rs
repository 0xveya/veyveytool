//! Updates: a quick background check at startup, a full check (with the
//! changelog) from Settings, and building + installing the new commit. All git
//! and cargo work runs on the background executor.
use super::*;
use gpui::component::ElementExt as _;
use veyveytool_update::{Change, SelfTestReport, Status, Step};
use widgets::{card, card_title};

/// Where this process's binary was when it started (taken once, early).
pub(super) fn launch_path() -> Option<std::path::PathBuf> {
    static PATH: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| std::env::current_exe().ok()).clone()
}

pub(super) use crate::update_cli::provenance;

#[derive(Default)]
pub(super) struct Updates {
    pub checking: bool,
    /// Result of the last check (`Err` keeps git's message).
    pub status: Option<Result<Status, String>>,
    /// Copy-pasteable diagnostics from the last failed check.
    pub check_diagnostics: Option<String>,
    /// Whether that check listed the changelog.
    pub history: bool,
    pub installing: bool,
    /// The latest step (and build output line) while installing.
    pub progress: Option<Step>,
    pub installed: Option<String>,
    /// Where the new binary was installed (restart runs this, not
    /// `current_exe()`, which points at the renamed `.old` on Linux).
    pub installed_path: Option<std::path::PathBuf>,
    pub install_error: Option<String>,
    /// Copy-pasteable diagnostics from the last failed update install.
    pub install_diagnostics: Option<String>,
    /// Running the non-destructive updater self-test.
    pub testing: bool,
    /// Result of the last updater self-test.
    pub test_report: Option<SelfTestReport>,
    /// "Restart to update" was clicked once; the next click restarts.
    pub confirm_restart: bool,
    /// Show every changelog version, not just the newest few.
    pub changelog_all: bool,
}

impl Updates {
    /// A newer commit on the branch is confirmed (full check) and not yet installed.
    /// A head-only probe can't tell a newer commit from a local, unpushed build.
    pub fn available(&self) -> bool {
        self.history
            && matches!(self.status, Some(Ok(Status::Available { .. })))
            && self.installed.is_none()
    }
}

impl Desktop {
    /// Asks the remote in the background; `history` also lists the changelog.
    pub(super) fn check_updates(&mut self, history: bool, cx: &mut Context<Self>) {
        if self.updates.checking || self.updates.installing {
            return;
        }
        self.updates.checking = true;
        self.updates.check_diagnostics = None;
        cx.notify();
        let provenance = provenance();
        let exe = launch_path();
        cx.spawn(async move |this, cx| {
            let (result, diag) = cx
                .background_executor()
                .spawn(async move {
                    match veyveytool_update::check(&provenance, history) {
                        Ok(status) => (Ok(status), None),
                        Err(e) => {
                            let msg = format!("{e:#}");
                            let diag = veyveytool_update::diagnostics(
                                &provenance,
                                "Checking",
                                exe.as_deref(),
                                &msg,
                            );
                            (Err(msg), Some(diag))
                        }
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.updates.checking = false;
                this.updates.history = history && result.is_ok();
                let confirm = !history && matches!(result, Ok(Status::Available { .. }));
                this.updates.status = Some(result);
                this.updates.check_diagnostics = diag;
                if confirm {
                    // The head moved: fetch the history to tell an update from local work.
                    this.check_updates(true, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Non-destructive self-test of update folders, permissions, git, and cargo.
    pub(super) fn test_updates(&mut self, cx: &mut Context<Self>) {
        if self.updates.testing || self.updates.installing {
            return;
        }
        self.updates.testing = true;
        self.updates.test_report = None;
        cx.notify();
        let provenance = provenance();
        let exe = launch_path();
        cx.spawn(async move |this, cx| {
            let report = cx
                .background_executor()
                .spawn(async move { veyveytool_update::self_test(&provenance, exe.as_deref()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.updates.testing = false;
                this.updates.test_report = Some(report);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn install_update(&mut self, commit: String, cx: &mut Context<Self>) {
        if self.updates.installing {
            return;
        }
        // The path this process started from: after another instance installs,
        // `current_exe()` on Linux points at the renamed `.old`.
        let Some(executable) = launch_path() else {
            self.updates.install_error = Some("Can't find the running binary".into());
            return;
        };
        self.updates.installing = true;
        self.updates.install_error = None;
        self.updates.install_diagnostics = None;
        self.updates.progress = Some(Step::Fetching);
        cx.notify();
        let provenance = provenance();
        let (sender, receiver) = std::sync::mpsc::channel::<Step>();
        let short = commit.get(..7).unwrap_or(&commit).to_owned();
        let outcome: std::sync::Arc<
            std::sync::Mutex<Option<Result<std::path::PathBuf, (String, String)>>>,
        > = Default::default();
        let finished = outcome.clone();
        cx.background_executor()
            .spawn(async move {
                let mut step_name = "Fetching";
                let result =
                    veyveytool_update::update(&provenance, &commit, &executable, &mut |step| {
                        step_name = match &step {
                            Step::Fetching => "Fetching",
                            Step::FetchingDependencies => "FetchingDependencies",
                            Step::Building { .. } => "Building",
                            Step::Installing => "Installing",
                        };
                        let _ = sender.send(step);
                    });
                let packaged = result.map_err(|error| {
                    let msg = format!("{error:#}");
                    let diag = veyveytool_update::diagnostics(
                        &provenance,
                        step_name,
                        Some(&executable),
                        &msg,
                    );
                    (msg, diag)
                });
                *finished.lock().unwrap_or_else(|e| e.into_inner()) = Some(packaged);
            })
            .detach();
        cx.spawn(async move |this, cx| {
            // Relay build output a few times a second until the job finishes.
            let result = loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                if let Some(step) = receiver.try_iter().last() {
                    let _ = this.update(cx, |this, cx| {
                        this.updates.progress = Some(step);
                        cx.notify();
                    });
                }
                if let Some(result) = outcome.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    break result;
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.updates.installing = false;
                this.updates.progress = None;
                match result {
                    Ok(path) => {
                        this.updates.installed = Some(short);
                        this.updates.installed_path = Some(path);
                    }
                    Err((msg, diag)) => {
                        this.updates.install_error = Some(msg);
                        this.updates.install_diagnostics = Some(diag);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Closes this instance and starts the newly installed binary once pending
    /// saves have landed (see `quit_now`).
    pub(super) fn restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.updates.installed_path.clone() else {
            return;
        };
        self.restart_into = Some(path);
        // The same persistence as closing the window.
        self.persist_before_close(window);
        // Quits (and restarts) at once, or once pending saves land; a failed save
        // keeps this window open with the error.
        self.close_requested(cx);
    }

    /// Quits, starting the new binary first when a restart was asked for.
    /// Returns false (and stays open) when that binary can't be started.
    pub(super) fn quit_now(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(path) = self.restart_into.take()
            && let Err(error) = std::process::Command::new(&path)
                .args(std::env::args_os().skip(1))
                .spawn()
        {
            self.set_status(format!("Restart {}: {error}", path.display()), true);
            self.quitting = false;
            return false;
        }
        cx.quit();
        true
    }

    pub(super) fn updates_view(
        &mut self,
        scroll: ScrollHandle,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let provenance = provenance();
        let state = &self.updates;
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
                                "Create and remove temporary test folders to verify update permissions, git, and cargo without installing",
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
                            !state.checking && !state.installing,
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
            row().gap_4().child(label("Release binary").flex_1()).child(
                Button::new("updates-release")
                    .small()
                    .ghost()
                    .label("Download latest release")
                    .disabled(true)
                    .tooltip("Not available yet: no releases are published"),
            ),
        );
        if let Some(reason) = veyveytool_update::unsupported(&provenance) {
            return view.child(muted(reason));
        }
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
                                    cx.write_to_clipboard(ClipboardItem::new_string(diag.clone()));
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
                let short = match version {
                    Some(version) => format!("{version} · {}", commit.get(..7).unwrap_or(commit)),
                    None => commit.get(..7).unwrap_or(commit).to_owned(),
                };
                let count = if self.updates.history {
                    format!(
                        "{short} · {} new {}",
                        changes.len(),
                        if changes.len() == 1 {
                            "commit"
                        } else {
                            "commits"
                        }
                    )
                } else {
                    format!("{short} · new")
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
                    view = view
                        .child(muted(format!("… {} more", changes.len() - 12)).text_size(px(11.)));
                }
                if !self.updates.history {
                    // A head-only probe: confirm with a full check before offering it.
                } else if let Some(done) = &state.installed {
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
                        .tooltip("Builds this commit in a separate checkout, then replaces the binary (the old one is kept as .old)"),
                    );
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
    pub(super) fn update_button(&self, rail: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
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

/// The steps of building and installing an update, with the current one
/// marked and a bar for the build.
fn progress_view(step: &Step, accent: u32) -> AnyElement {
    let current = match step {
        Step::Fetching => 0,
        Step::FetchingDependencies => 1,
        Step::Building { .. } => 2,
        Step::Installing => 3,
    };
    let mut list = column().gap_1().pt_1();
    for (index, name) in [
        "Download the new version",
        "Fetch dependencies",
        "Build",
        "Install",
    ]
    .into_iter()
    .enumerate()
    {
        let (glyph, color) = match index.cmp(&current) {
            std::cmp::Ordering::Less => ("check", accent),
            std::cmp::Ordering::Equal => ("refresh", accent),
            std::cmp::Ordering::Greater => ("refresh", MUTED),
        };
        let detail = match (index, step) {
            (
                2,
                Step::Building {
                    compiled, total, ..
                },
            ) if *total > 0 => {
                format!("{compiled} / {total} crates")
            }
            _ => String::new(),
        };
        list = list.child(
            row()
                .gap_2()
                .h(px(24.))
                .child(if index > current {
                    div().size(px(14.)).into_any_element()
                } else {
                    icon(glyph)
                        .size(px(14.))
                        .text_color(rgb(color))
                        .into_any_element()
                })
                .child(
                    label(name)
                        .text_size(px(12.))
                        .flex_1()
                        .when(index > current, |l| l.text_color(rgb(MUTED))),
                )
                .child(muted(detail).text_size(px(11.))),
        );
    }
    if let Step::Building {
        line,
        compiled,
        total,
    } = step
    {
        let fraction = if *total == 0 {
            0.
        } else {
            (*compiled as f32 / *total as f32).clamp(0., 1.)
        };
        list = list
            .child(
                div()
                    .h(px(4.))
                    .w_full()
                    .rounded_full()
                    .bg(rgb(BORDER))
                    .child(
                        div()
                            .h_full()
                            .w(relative(fraction))
                            .rounded_full()
                            .bg(rgb(accent)),
                    ),
            )
            .child(muted(line.trim().to_owned()).text_size(px(11.)).truncate());
    }
    list.into_any_element()
}

/// Versions of the changelog shown before "Show older versions".
const CHANGELOG_VERSIONS: usize = 5;

/// The changelog sections as plain elements: `## ` version headings, `### `
/// group names and `- ` bullets (wrapped lines joined), the first `limit`
/// versions only. Returns the view and how many versions were left out.
fn changelog_view(changelog: &str, limit: Option<usize>) -> (Div, usize) {
    let mut items: Vec<(u8, String)> = Vec::new();
    for line in changelog.lines() {
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix("### ") {
            items.push((2, heading.to_owned()));
        } else if let Some(heading) = trimmed.strip_prefix("## ") {
            items.push((1, heading.to_owned()));
        } else if let Some(bullet) = trimmed.strip_prefix("- ") {
            items.push((3, bullet.to_owned()));
        } else if !trimmed.is_empty() {
            match items.last_mut() {
                Some((_, text)) => {
                    text.push(' ');
                    text.push_str(trimmed);
                }
                None => items.push((3, trimmed.to_owned())),
            }
        }
    }
    let versions = items.iter().filter(|(kind, _)| *kind == 1).count();
    let keep = limit.unwrap_or(versions).min(versions);
    let mut seen = 0;
    let items: Vec<(u8, String)> = items
        .into_iter()
        .take_while(|(kind, _)| {
            if *kind == 1 {
                seen += 1;
            }
            seen <= keep.max(1)
        })
        .collect();
    let mut view = column().gap_1();
    for (i, (kind, text)) in items.into_iter().enumerate() {
        let text = text.replace(['`'], "").replace("**", "");
        view = view.child(match kind {
            1 => label(text)
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .when(i > 0, |l| l.pt_2()),
            2 => muted(text).text_size(px(11.)),
            _ => row()
                .items_start()
                .gap_2()
                .child(muted("•").text_size(px(12.)))
                .child(label(text).text_size(px(12.)).flex_1()),
        });
    }
    (view, versions - keep.max(1).min(versions))
}
