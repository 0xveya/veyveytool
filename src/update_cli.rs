//! `veyveytool update`: check for and install updates without the window,
//! choose where updates come from, and the build's provenance (shared with
//! Settings → Updates).
use anyhow::Result;
use clap::{Args, Subcommand};
use std::path::PathBuf;
use veyveytool_update::{Provenance, Status, Step, UpdateConfig, UpdateMode};

/// What this binary was built from (see build.rs).
pub fn provenance() -> Provenance {
    Provenance {
        kind: env!("VEYVEYTOOL_INSTALL_KIND").into(),
        version: env!("CARGO_PKG_VERSION").into(),
        commit: env!("VEYVEYTOOL_COMMIT").into(),
        dirty: env!("VEYVEYTOOL_DIRTY") == "true",
        remote: env!("VEYVEYTOOL_REMOTE").into(),
        branch: env!("VEYVEYTOOL_BRANCH").into(),
        source: env!("VEYVEYTOOL_SOURCE").into(),
    }
}

#[derive(Subcommand)]
pub enum Action {
    /// Show this build and check for updates (releases, source repo or configured binary).
    Check,
    /// Download or build the newest update and replace this binary
    /// (the old one stays as `<name>.old`).
    Install,
    /// Create and remove temporary test folders to verify update permissions,
    /// git, cargo, and remote/binary access without installing.
    Test,
    /// Show or edit updater settings (`update.toml`): mode, incremental repo
    /// directory, and binary source path/URL.
    Config(ConfigEdit),
}

// Not a doc comment: clap would show it in place of the command's help.
#[derive(Args, Default)]
pub struct ConfigEdit {
    /// Update mode: `release`, `source` or `binary`.
    #[arg(long)]
    pub mode: Option<String>,
    /// Repo directory for source updates (keeps `target/` for incremental builds).
    #[arg(long)]
    pub repo_dir: Option<PathBuf>,
    /// Reset repo directory back to the automatic managed cache folder.
    #[arg(long)]
    pub clear_repo_dir: bool,
    /// Binary file, folder, or HTTP(S) URL for binary updates.
    #[arg(long)]
    pub binary_path: Option<String>,
    /// Clear the configured binary source path/URL.
    #[arg(long)]
    pub clear_binary_path: bool,
}

impl ConfigEdit {
    /// Whether anything was given to change.
    fn apply(self, config: &mut UpdateConfig) -> Result<bool> {
        let mut changed = false;
        if let Some(mode) = self.mode {
            config.mode = UpdateMode::parse(&mode)?;
            changed = true;
        }
        if self.clear_repo_dir || self.repo_dir.is_some() {
            config.repo_dir = self.repo_dir.filter(|_| !self.clear_repo_dir);
            changed = true;
        }
        if self.clear_binary_path || self.binary_path.is_some() {
            config.binary_path = self.binary_path.filter(|_| !self.clear_binary_path);
            changed = true;
        }
        Ok(changed)
    }
}

pub fn run(action: Action) -> Result<()> {
    let mut config = veyveytool_update::load_config(&provenance())?;
    if let Action::Config(edit) = action {
        if edit.apply(&mut config)? {
            veyveytool_update::save_config(&config)?;
        }
        print_config(&config);
        return Ok(());
    }

    let updater = Updater {
        provenance: provenance(),
        config,
        executable: std::env::current_exe().ok(),
    };
    updater.print_build();
    if matches!(action, Action::Test) {
        return updater.self_test();
    }
    if let Some(reason) = veyveytool_update::unsupported_for(&updater.provenance, &updater.config) {
        anyhow::bail!("{reason}");
    }
    let Some(commit) = updater.check()? else {
        return Ok(());
    };
    if matches!(action, Action::Check) {
        return Ok(());
    }
    updater.install(&commit)
}

fn print_config(config: &UpdateConfig) {
    println!("mode: {}", config.mode.as_str());
    println!("auto_update: {}", config.auto_update);
    println!(
        "repo_dir: {}",
        config
            .normalized_repo_dir()
            .map(|p| format!("{} (incremental)", p.display()))
            .unwrap_or_else(|| "auto".into())
    );
    println!(
        "binary_path: {}",
        config
            .normalized_binary_path()
            .map(|s| veyveytool_update::sanitize_remote(&s))
            .unwrap_or_else(|| "(unset)".into())
    );
    if let Some(path) = veyveytool_update::config_path() {
        println!("config file: {}", path.display());
    }
}

/// This build, and how it's set to update.
struct Updater {
    provenance: Provenance,
    config: UpdateConfig,
    executable: Option<PathBuf>,
}

impl Updater {
    fn print_build(&self) {
        println!(
            "installed {} ({}){} · mode: {}",
            env!("CARGO_PKG_VERSION"),
            self.provenance.short(),
            if self.provenance.dirty {
                " with local changes"
            } else {
                ""
            },
            self.config.mode.as_str()
        );
    }

    fn self_test(&self) -> Result<()> {
        let report = veyveytool_update::self_test_with_config(
            &self.provenance,
            &self.config,
            self.executable.as_deref(),
        );
        for check in &report.checks {
            println!(
                "[{}] {}: {}",
                if check.ok { "OK" } else { "FAIL" },
                check.name,
                check.detail
            );
        }
        if !report.ok {
            print_diagnostics(&report.diagnostics);
            anyhow::bail!("Update self-test failed");
        }
        Ok(())
    }

    /// Print what's new; the commit to install, if any.
    fn check(&self) -> Result<Option<String>> {
        let status = veyveytool_update::check_with_config(
            &self.provenance,
            &self.config,
            self.executable.as_deref(),
            true,
        )
        .inspect_err(|error| self.explain("Checking", error))?;
        match status {
            Status::UpToDate => {
                println!("up to date");
                Ok(None)
            }
            Status::Diverged { remote_commit } => {
                println!(
                    "this build isn't on {} (remote is at {}); nothing to install",
                    self.provenance.branch,
                    short(&remote_commit)
                );
                Ok(None)
            }
            Status::Available {
                commit,
                changes,
                version,
                changelog,
            } => {
                let name = version.as_deref().unwrap_or(&commit);
                if self.config.mode == UpdateMode::Release {
                    println!("new release: {name}");
                    if let Some(notes) = &changelog {
                        println!("\n{notes}\n");
                    }
                } else if self.config.mode == UpdateMode::Binary {
                    println!("binary update ready: {name}");
                } else {
                    println!(
                        "{} new commits up to {}{}:",
                        changes.len(),
                        short(&commit),
                        version
                            .as_deref()
                            .map(|v| format!(" (version {v})"))
                            .unwrap_or_default()
                    );
                    for change in &changes {
                        println!("  {} {}", short(&change.commit), change.subject);
                    }
                }
                Ok(Some(commit))
            }
        }
    }

    fn install(&self, commit: &str) -> Result<()> {
        let executable = (self.executable.as_ref())
            .ok_or_else(|| anyhow::anyhow!("Can't find the running binary"))?;
        let mut last_step = "Fetching";
        let installed = veyveytool_update::update_if_changed(
            &self.provenance,
            &self.config,
            commit,
            executable,
            &mut |step| {
                last_step = step_name(&step);
                match step {
                    Step::Fetching => println!("fetching…"),
                    Step::FetchingDependencies => println!("fetching dependencies…"),
                    Step::Building { line, .. } if is_milestone(&line) => {
                        println!("  {}", line.trim());
                    }
                    Step::Building { .. } => {}
                    Step::Installing => println!("installing…"),
                }
            },
        )
        .inspect_err(|error| self.explain(last_step, error))?;
        match installed {
            Some(path) => println!("installed {} at {}", short(commit), path.display()),
            None => println!("up to date"),
        }
        Ok(())
    }

    /// Print what someone needs to find out why `step` failed.
    fn explain(&self, step: &str, error: &anyhow::Error) {
        print_diagnostics(&veyveytool_update::diagnostics_with_config(
            &self.provenance,
            &self.config,
            step,
            self.executable.as_deref(),
            &format!("{error:#}"),
        ));
    }
}

fn print_diagnostics(diagnostics: &str) {
    eprintln!("\n--- copy-paste diagnostics ---\n{diagnostics}--- end diagnostics ---");
}

fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

/// What the diagnostics call a step.
fn step_name(step: &Step) -> &'static str {
    match step {
        Step::Fetching => "Fetching",
        Step::FetchingDependencies => "FetchingDependencies",
        Step::Building { .. } => "Building",
        Step::Installing => "Installing",
    }
}

/// Whether a line of cargo's output is worth showing: not each dependency.
fn is_milestone(line: &str) -> bool {
    line.trim_start().starts_with("Compiling veyveytool ")
        || line.contains("overlay DLL not bundled")
        || line.contains("Finished")
        || line.contains("error")
}

#[cfg(test)]
mod tests {
    use super::{ConfigEdit, UpdateConfig, UpdateMode, is_milestone, short};

    fn configured() -> UpdateConfig {
        UpdateConfig {
            mode: UpdateMode::Binary,
            auto_update: true,
            repo_dir: Some("/repo".into()),
            binary_path: Some("/bin".into()),
        }
    }

    #[test]
    fn showing_the_settings_changes_nothing() {
        let mut config = configured();
        assert!(!ConfigEdit::default().apply(&mut config).unwrap());
        assert_eq!(config, configured());
    }

    #[test]
    fn only_what_is_given_changes() {
        let mut config = configured();
        let edit = ConfigEdit {
            mode: Some("source".into()),
            binary_path: Some("/other".into()),
            ..ConfigEdit::default()
        };
        assert!(edit.apply(&mut config).unwrap());
        let expected = UpdateConfig {
            mode: UpdateMode::Source,
            binary_path: Some("/other".into()),
            ..configured()
        };
        assert_eq!(config, expected);
    }

    #[test]
    fn clearing_wins_over_setting() {
        let mut config = configured();
        let edit = ConfigEdit {
            repo_dir: Some("/other".into()),
            clear_repo_dir: true,
            clear_binary_path: true,
            ..ConfigEdit::default()
        };
        assert!(edit.apply(&mut config).unwrap());
        assert_eq!(config.repo_dir, None);
        assert_eq!(config.binary_path, None);
    }

    #[test]
    fn an_unknown_mode_is_refused() {
        let edit = ConfigEdit {
            mode: Some("magic".into()),
            ..ConfigEdit::default()
        };
        assert!(edit.apply(&mut configured()).is_err());
    }

    #[test]
    fn a_build_shows_its_own_crate_the_end_and_errors() {
        assert!(is_milestone("   Compiling veyveytool v0.9.0 (/repo)"));
        assert!(is_milestone(
            "warning: overlay DLL not bundled (in-game drawing unavailable)"
        ));
        assert!(is_milestone("    Finished `release` profile"));
        assert!(is_milestone("error[E0308]: mismatched types"));
        assert!(!is_milestone("   Compiling veyveytool-core v0.1.0"));
        assert!(!is_milestone("   Compiling serde v1.0.0"));
    }

    #[test]
    fn short_commits_stay_as_they_are() {
        assert_eq!(short("0123456789"), "0123456");
        assert_eq!(short("abc"), "abc");
    }
}
