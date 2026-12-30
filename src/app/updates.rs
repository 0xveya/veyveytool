//! Background checks, installation and restart for updates.
mod view;

use super::*;
use veyveytool_update::{Change, SelfTestReport, Status, Step, UpdateConfig, UpdateMode};
use widgets::card_title;

/// Where this process's binary was when it started (taken once, early).
pub(super) fn launch_path() -> Option<std::path::PathBuf> {
    static PATH: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| std::env::current_exe().ok()).clone()
}

pub(super) use crate::update_cli::provenance;

pub(super) fn schedule_checks(window: &mut Window, cx: &mut Context<Desktop>) {
    use std::time::Duration;
    cx.spawn_in(window, async move |this, cx| {
        let mut startup = true;
        loop {
            let delay = if startup { 3 } else { 3600 };
            cx.background_executor()
                .timer(Duration::from_secs(delay))
                .await;
            if this
                .update_in(cx, |this, window, cx| {
                    this.ensure_update_config();
                    if startup || this.updates.config.auto_update {
                        this.check_updates(true, window, cx);
                    }
                })
                .is_err()
            {
                break;
            }
            startup = false;
        }
    })
    .detach();
}

type InstallResult = Result<Option<std::path::PathBuf>, (String, String)>;

#[derive(Default)]
pub(super) struct Updates {
    pub checking: bool,
    /// Result of the last check (`Err` keeps git's message).
    pub status: Option<Result<Status, String>>,
    /// Copy-pasteable diagnostics from the last failed check.
    pub check_diagnostics: Option<String>,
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
    /// Show every changelog version, not just the newest few.
    pub changelog_all: bool,
    /// Persistent updater settings (`update.toml`): where updates come from.
    pub config: UpdateConfig,
    pub config_loaded: bool,
    repo_input: Option<Entity<InputState>>,
    repo_sub: Option<Subscription>,
    binary_input: Option<Entity<InputState>>,
    binary_sub: Option<Subscription>,
}

impl Updates {
    pub fn available(&self) -> bool {
        matches!(self.status, Some(Ok(Status::Available { .. }))) && self.installed.is_none()
    }
}

impl Desktop {
    fn ensure_update_config(&mut self) {
        if !self.updates.config_loaded {
            let provenance = provenance();
            self.updates.config =
                veyveytool_update::load_config(&provenance).unwrap_or_else(|error| {
                    self.set_status(format!("Update settings: {error:#}"), true);
                    UpdateConfig::default_for(&provenance)
                });
            self.updates.config_loaded = true;
        }
    }

    fn save_update_config(&mut self, config: UpdateConfig, cx: &mut Context<Self>) {
        match veyveytool_update::save_config(&config) {
            Ok(()) => {
                self.updates.config = config;
                if !self.updates.installing && self.updates.installed.is_none() {
                    self.updates.status = None;
                    self.updates.install_error = None;
                    self.updates.install_diagnostics = None;
                }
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

    fn toggle_auto_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut config = self.updates.config.clone();
        config.auto_update = !config.auto_update;
        let enabling = config.auto_update;
        self.save_update_config(config, cx);
        if enabling && self.updates.config.auto_update {
            self.check_updates(true, window, cx);
        }
    }

    fn set_update_mode(&mut self, mode: UpdateMode, cx: &mut Context<Self>) {
        self.ensure_update_config();
        if self.updates.config.mode == mode {
            return;
        }
        self.save_update_config(
            UpdateConfig {
                mode,
                ..self.updates.config.clone()
            },
            cx,
        );
    }

    fn apply_repo_dir(&mut self, value: String, cx: &mut Context<Self>) {
        self.ensure_update_config();
        let trimmed = value.trim();
        let repo_dir = (!trimmed.is_empty()).then(|| std::path::PathBuf::from(trimmed));
        self.save_update_config(
            UpdateConfig {
                repo_dir,
                ..self.updates.config.clone()
            },
            cx,
        );
    }

    fn apply_binary_path(&mut self, value: String, cx: &mut Context<Self>) {
        self.ensure_update_config();
        let trimmed = value.trim();
        let binary_path = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self.save_update_config(
            UpdateConfig {
                binary_path,
                ..self.updates.config.clone()
            },
            cx,
        );
    }

    fn browse_update_repo_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(repo_picker_options());
        let input = self.updates.repo_input.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = picker.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(dir) = paths.into_iter().next() {
                            let text = dir.to_string_lossy().into_owned();
                            if let Some(st) = &input {
                                st.update(cx, |st, cx| st.set_value(text.clone(), window, cx));
                            }
                            this.apply_repo_dir(text, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => this.set_status(
                        format!("Folder picker unavailable ({error:#}); type the path instead"),
                        true,
                    ),
                    Err(_) => this.set_status(
                        "Folder picker unavailable; type the path instead".into(),
                        true,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn browse_update_binary_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(binary_picker_options());
        let input = self.updates.binary_input.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = picker.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            let text = path.to_string_lossy().into_owned();
                            if let Some(st) = &input {
                                st.update(cx, |st, cx| st.set_value(text.clone(), window, cx));
                            }
                            this.apply_binary_path(text, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => this.set_status(
                        format!("File dialog unavailable ({error:#}); type the path instead"),
                        true,
                    ),
                    Err(_) => this.set_status(
                        "File dialog unavailable; type the path instead".into(),
                        true,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn check_updates(
        &mut self,
        background: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.updates.checking
            || self.updates.installing
            || self.updates.installed.is_some()
            || self.persistence.quitting
        {
            return;
        }
        self.ensure_update_config();
        let config = self.updates.config.clone();
        self.updates.checking = true;
        self.updates.check_diagnostics = None;
        cx.notify();
        let provenance = provenance();
        let exe = launch_path();
        cx.spawn_in(window, async move |this, cx| {
            let checked = config.clone();
            let (result, diag) = cx
                .background_executor()
                .spawn(async move {
                    match veyveytool_update::check_with_config(
                        &provenance,
                        &config,
                        exe.as_deref(),
                        // Only fetch history when the head differs, to confirm ancestry.
                        true,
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
            let _ = this.update_in(cx, |this, window, cx| {
                this.updates.checking = false;
                if this.updates.config != checked {
                    cx.notify();
                    return;
                }
                if !background && let Err(error) = &result {
                    this.set_status(format!("Check for updates: {error}"), true);
                }
                this.updates.status = Some(result);
                this.updates.check_diagnostics = diag;
                if background
                    && checked.auto_update
                    && checked.no_auto_update().is_none()
                    && !this.persistence.quitting
                    && let Some(Ok(Status::Available { commit, .. })) = &this.updates.status
                {
                    this.install_update(commit.clone(), true, window, cx);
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

    pub(super) fn install_update(
        &mut self,
        commit: String,
        automatic: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.updates.installing || self.updates.checking || self.updates.installed.is_some() {
            return;
        }
        // The path this process started from: after another instance installs,
        // `current_exe()` on Linux points at the renamed `.old`.
        let Some(executable) = launch_path() else {
            let error = "Can't find the running binary".to_owned();
            self.set_status(error.clone(), true);
            self.updates.install_error = Some(error);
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
        let short = match config.mode {
            UpdateMode::Binary => "binary".to_owned(),
            UpdateMode::Release => commit.trim_start_matches('v').to_owned(),
            UpdateMode::Source => commit.get(..7).unwrap_or(&commit).to_owned(),
        };
        let outcome: std::sync::Arc<std::sync::Mutex<Option<InstallResult>>> = Default::default();
        let finished = outcome.clone();
        cx.background_executor()
            .spawn(async move {
                let mut step_name = "Fetching";
                let result = veyveytool_update::update_if_changed(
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
        cx.spawn_in(window, async move |this, cx| {
            let mut missing_overlay = false;
            // Relay build output a few times a second until the job finishes.
            let result = loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                if let Some(step) = receiver
                    .try_iter()
                    .inspect(|step| {
                        if let Step::Building { line, .. } = step {
                            missing_overlay |= line.contains("overlay DLL not bundled");
                        }
                    })
                    .last()
                {
                    let _ = this.update_in(cx, |this, _, cx| {
                        this.updates.progress = Some(step);
                        cx.notify();
                    });
                }
                if let Some(result) = outcome.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    break result;
                }
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.updates.installing = false;
                this.updates.progress = None;
                match result {
                    Ok(Some(path)) => {
                        this.updates.installed = Some(if missing_overlay {
                            format!("{short} without the in-game overlay")
                        } else {
                            short
                        });
                        this.updates.installed_path = Some(path);
                        if automatic
                            && this.updates.config.auto_update
                            && !this.persistence.quitting
                            && !this.persistence.discard_on_close
                        {
                            this.restart(window, cx);
                        }
                    }
                    Ok(None) => this.updates.status = Some(Ok(Status::UpToDate)),
                    Err((msg, diag)) => {
                        this.set_status(format!("Update failed: {msg}"), true);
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
        self.persistence.restart_into = Some(path);
        // The same persistence as closing the window.
        self.persist_before_close(window);
        // Quits (and restarts) at once, or once pending saves land; a failed save
        // keeps this window open with the error.
        self.close_requested(cx);
    }

    /// Quits, starting the new binary first when a restart was asked for.
    /// Returns false (and stays open) when that binary can't be started.
    pub(super) fn quit_now(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(path) = self.persistence.restart_into.take()
            && let Err(error) = std::process::Command::new(&path)
                .args(std::env::args_os().skip(1))
                .spawn()
        {
            self.set_status(format!("Restart {}: {error}", path.display()), true);
            self.persistence.quitting = false;
            return false;
        }
        self.saves.close();
        cx.quit();
        true
    }
}

fn repo_picker_options() -> PathPromptOptions {
    PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Choose git repository folder for updates".into()),
    }
}

fn binary_picker_options() -> PathPromptOptions {
    // Neither Windows nor Linux portals can select files and folders in one
    // dialog (setting `directories: true` turns it into a folder-only picker).
    PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Choose binary file".into()),
    }
}

/// The steps of installing an update, with the current one marked and a bar
/// for the build. Only source updates build anything.
fn progress_view(step: &Step, mode: UpdateMode, accent: u32) -> AnyElement {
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
    .filter(|(index, _)| mode == UpdateMode::Source || matches!(index, 0 | 3))
    {
        let (glyph, color) = match index.cmp(&current) {
            std::cmp::Ordering::Less => ("check", accent),
            std::cmp::Ordering::Equal => ("refresh", accent),
            std::cmp::Ordering::Greater => ("refresh", MUTED.get()),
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
                .h(dp(24.))
                .child(if index > current {
                    div().size(dp(14.)).into_any_element()
                } else {
                    icon(glyph)
                        .size(dp(14.))
                        .text_color(rgb(color))
                        .into_any_element()
                })
                .child(
                    label(name)
                        .text_size(dp(12.))
                        .flex_1()
                        .when(index > current, |l| l.text_color(MUTED.rgb())),
                )
                .child(muted(detail).text_size(dp(11.))),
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
                    .h(dp(4.))
                    .w_full()
                    .rounded_full()
                    .bg(BORDER.rgb())
                    .child(
                        div()
                            .h_full()
                            .w(relative(fraction))
                            .rounded_full()
                            .bg(rgb(accent)),
                    ),
            )
            .child(muted(line.trim().to_owned()).text_size(dp(11.)).truncate());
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
                .text_size(dp(13.))
                .font_weight(FontWeight::MEDIUM)
                .when(i > 0, |l| l.pt_2()),
            2 => muted(text).text_size(dp(11.)),
            _ => row()
                .items_start()
                .gap_2()
                .child(muted("•").text_size(dp(12.)))
                .child(label(text).text_size(dp(12.)).flex_1()),
        });
    }
    (view, versions - keep.max(1).min(versions))
}

#[cfg(test)]
mod picker_tests {
    use super::{binary_picker_options, repo_picker_options};

    #[test]
    fn update_pickers_do_not_mix_files_and_folders() {
        let repo = repo_picker_options();
        assert!(!repo.files && repo.directories && !repo.multiple);
        let binary = binary_picker_options();
        assert!(binary.files && !binary.directories && !binary.multiple);
    }
}
