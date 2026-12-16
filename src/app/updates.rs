//! Updates: a quick background check at startup, a full check (with the
//! changelog) from Settings, and building + installing the new commit. All git
//! and cargo work runs on the background executor.
use super::*;
use gpui::component::ElementExt as _;
use veyveytool_update::{Change, SelfTestReport, Status, Step, UpdateConfig, UpdateMode};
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
    /// Persistent updater settings (`update.toml`): source/binary mode and paths.
    pub config: UpdateConfig,
    pub config_loaded: bool,
    repo_input: Option<Entity<InputState>>,
    repo_sub: Option<Subscription>,
    binary_input: Option<Entity<InputState>>,
    binary_sub: Option<Subscription>,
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
    fn ensure_update_config(&mut self) {
        if !self.updates.config_loaded {
            self.updates.config = veyveytool_update::load_config();
            self.updates.config_loaded = true;
        }
    }

    fn save_update_config(&mut self, cx: &mut Context<Self>) {
        match veyveytool_update::save_config(&self.updates.config) {
            Ok(()) => {
                self.updates.status = None;
                self.updates.check_diagnostics = None;
                self.updates.test_report = None;
                self.set_status("Saved update settings".into(), false);
            }
            Err(err) => {
                self.set_status(format!("Couldn't save update settings: {err:#}"), true);
            }
        }
        cx.notify();
    }

    fn set_update_mode(&mut self, mode: UpdateMode, cx: &mut Context<Self>) {
        self.ensure_update_config();
        if self.updates.config.mode == mode {
            return;
        }
        self.updates.config.mode = mode;
        self.save_update_config(cx);
    }

    fn apply_repo_dir(&mut self, value: String, cx: &mut Context<Self>) {
        self.ensure_update_config();
        let trimmed = value.trim();
        self.updates.config.repo_dir =
            (!trimmed.is_empty()).then(|| std::path::PathBuf::from(trimmed));
        self.save_update_config(cx);
    }

    fn apply_binary_path(&mut self, value: String, cx: &mut Context<Self>) {
        self.ensure_update_config();
        let trimmed = value.trim();
        self.updates.config.binary_path = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self.save_update_config(cx);
    }

    fn browse_update_repo_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose git repository folder for updates".into()),
        });
        let input = self.updates.repo_input.clone();
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(dir) = paths.into_iter().next()
            {
                let text = dir.to_string_lossy().into_owned();
                let _ = this.update_in(cx, |this, window, cx| {
                    if let Some(st) = &input {
                        st.update(cx, |st, cx| st.set_value(text.clone(), window, cx));
                    }
                    this.apply_repo_dir(text, cx);
                });
            }
        })
        .detach();
    }

    fn browse_update_binary_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: false,
            prompt: Some("Choose binary file or folder".into()),
        });
        let input = self.updates.binary_input.clone();
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(path) = paths.into_iter().next()
            {
                let text = path.to_string_lossy().into_owned();
                let _ = this.update_in(cx, |this, window, cx| {
                    if let Some(st) = &input {
                        st.update(cx, |st, cx| st.set_value(text.clone(), window, cx));
                    }
                    this.apply_binary_path(text, cx);
                });
            }
        })
        .detach();
    }

    /// Asks the remote (or checks configured binary) in the background; `history`
    /// also lists the changelog.
    pub(super) fn check_updates(&mut self, history: bool, cx: &mut Context<Self>) {
        if self.updates.checking || self.updates.installing {
            return;
        }
        self.ensure_update_config();
        let config = self.updates.config.clone();
        let mode = config.mode;
        self.updates.checking = true;
        self.updates.check_diagnostics = None;
        cx.notify();
        let provenance = provenance();
        let exe = launch_path();
        cx.spawn(async move |this, cx| {
            let (result, diag) = cx
                .background_executor()
                .spawn(async move {
                    match veyveytool_update::check_with_config(
                        &provenance,
                        &config,
                        exe.as_deref(),
                        history,
                    ) {
                        Ok(status) => (Ok(status), None),
                        Err(e) => {
                            let msg = format!("{e:#}");
                            let diag = veyveytool_update::diagnostics_with_config(
                                &provenance,
                                &config,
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
                this.updates.history = (history || mode == UpdateMode::Binary) && result.is_ok();
                let confirm = !history
                    && mode == UpdateMode::Source
                    && matches!(result, Ok(Status::Available { .. }));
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
        self.ensure_update_config();
        let config = self.updates.config.clone();
        self.updates.testing = true;
        self.updates.test_report = None;
        cx.notify();
        let provenance = provenance();
        let exe = launch_path();
        cx.spawn(async move |this, cx| {
            let report = cx
                .background_executor()
                .spawn(async move {
                    veyveytool_update::self_test_with_config(&provenance, &config, exe.as_deref())
                })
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
        self.ensure_update_config();
        let config = self.updates.config.clone();
        self.updates.installing = true;
        self.updates.install_error = None;
        self.updates.install_diagnostics = None;
        self.updates.progress = Some(Step::Fetching);
        cx.notify();
        let provenance = provenance();
        let (sender, receiver) = std::sync::mpsc::channel::<Step>();
        let short = if config.mode == UpdateMode::Binary {
            "binary".to_owned()
        } else {
            commit.get(..7).unwrap_or(&commit).to_owned()
        };
        let outcome: std::sync::Arc<
            std::sync::Mutex<Option<Result<std::path::PathBuf, (String, String)>>>,
        > = Default::default();
        let finished = outcome.clone();
        cx.background_executor()
            .spawn(async move {
                let mut step_name = "Fetching";
                let result = veyveytool_update::update_with_config(
                    &provenance,
                    &config,
                    &commit,
                    &executable,
                    &mut |step| {
                        step_name = match &step {
                            Step::Fetching => "Fetching",
                            Step::FetchingDependencies => "FetchingDependencies",
                            Step::Building { .. } => "Building",
                            Step::Installing => "Installing",
                        };
                        let _ = sender.send(step);
                    },
                );
                let packaged = result.map_err(|error| {
                    let msg = format!("{error:#}");
                    let diag = veyveytool_update::diagnostics_with_config(
                        &provenance,
                        &config,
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
        let busy = state.checking || state.installing;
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
                        if self.updates.history {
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
                        }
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
