//! `veyveytool update`: check for and install updates without the window,
//! configure source/binary update paths, and the build's provenance (shared with
//! Settings → Updates).
use anyhow::Result;
use clap::Subcommand;
use std::path::PathBuf;
use veyveytool_update::{Provenance, Status, Step, UpdateMode};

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
    /// Show this build and check for updates (source repo or configured binary).
    Check,
    /// Build or swap the newest update and replace this binary
    /// (the old one stays as `<name>.old`).
    Install,
    /// Create and remove temporary test folders to verify update permissions,
    /// git, cargo, and remote/binary access without installing.
    Test,
    /// Show or edit updater settings (`update.toml`): mode, incremental repo
    /// directory, and binary source path/URL.
    Config {
        /// Update mode: `source` or `binary`.
        #[arg(long)]
        mode: Option<String>,
        /// Repo directory for source updates (keeps `target/` for incremental builds).
        #[arg(long)]
        repo_dir: Option<PathBuf>,
        /// Reset repo directory back to the automatic managed cache folder.
        #[arg(long)]
        clear_repo_dir: bool,
        /// Binary file, folder, or HTTP(S) URL for binary updates.
        #[arg(long)]
        binary_path: Option<String>,
        /// Clear the configured binary source path/URL.
        #[arg(long)]
        clear_binary_path: bool,
    },
}

pub fn run(action: Action) -> Result<()> {
    let mut config = veyveytool_update::load_config();
    if let Action::Config {
        mode,
        repo_dir,
        clear_repo_dir,
        binary_path,
        clear_binary_path,
    } = action
    {
        let mut changed = false;
        if let Some(m) = mode {
            config.mode = UpdateMode::parse(&m)?;
            changed = true;
        }
        if clear_repo_dir {
            config.repo_dir = None;
            changed = true;
        } else if let Some(dir) = repo_dir {
            config.repo_dir = Some(dir);
            changed = true;
        }
        if clear_binary_path {
            config.binary_path = None;
            changed = true;
        } else if let Some(bin) = binary_path {
            config.binary_path = Some(bin);
            changed = true;
        }
        if changed {
            veyveytool_update::save_config(&config)?;
        }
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
        return Ok(());
    }

    let provenance = provenance();
    println!(
        "installed {} ({}){} · mode: {}",
        env!("CARGO_PKG_VERSION"),
        provenance.short(),
        if provenance.dirty {
            " with local changes"
        } else {
            ""
        },
        config.mode.as_str()
    );
    let executable = std::env::current_exe().ok();
    if matches!(action, Action::Test) {
        let report =
            veyveytool_update::self_test_with_config(&provenance, &config, executable.as_deref());
        for check in &report.checks {
            println!(
                "[{}] {}: {}",
                if check.ok { "OK" } else { "FAIL" },
                check.name,
                check.detail
            );
        }
        if !report.ok {
            eprintln!(
                "\n--- copy-paste diagnostics ---\n{}--- end diagnostics ---",
                report.diagnostics
            );
            anyhow::bail!("Update self-test failed");
        }
        return Ok(());
    }
    if let Some(reason) = veyveytool_update::unsupported_for(&provenance, &config) {
        anyhow::bail!("{reason}");
    }
    let status = match veyveytool_update::check_with_config(
        &provenance,
        &config,
        executable.as_deref(),
        true,
    ) {
        Ok(status) => status,
        Err(error) => {
            let msg = format!("{error:#}");
            eprintln!(
                "\n--- copy-paste diagnostics ---\n{}--- end diagnostics ---",
                veyveytool_update::diagnostics_with_config(
                    &provenance,
                    &config,
                    "Checking",
                    executable.as_deref(),
                    &msg
                )
            );
            return Err(error);
        }
    };
    let commit = match &status {
        Status::UpToDate => {
            println!("up to date");
            return Ok(());
        }
        Status::Diverged { remote_commit } => {
            println!(
                "this build isn't on {} (remote is at {}); nothing to install",
                provenance.branch,
                remote_commit.get(..7).unwrap_or(remote_commit)
            );
            return Ok(());
        }
        Status::Available {
            commit,
            changes,
            version,
            ..
        } => {
            if config.mode == UpdateMode::Binary {
                println!(
                    "binary update ready: {}",
                    version.as_deref().unwrap_or(commit)
                );
            } else {
                println!(
                    "{} new commits up to {}{}:",
                    changes.len(),
                    commit.get(..7).unwrap_or(commit),
                    version
                        .as_deref()
                        .map(|v| format!(" (version {v})"))
                        .unwrap_or_default()
                );
                for change in changes {
                    println!(
                        "  {} {}",
                        change.commit.get(..7).unwrap_or(&change.commit),
                        change.subject
                    );
                }
            }
            commit.clone()
        }
    };
    if matches!(action, Action::Check) {
        return Ok(());
    }
    let executable = executable.ok_or_else(|| anyhow::anyhow!("Can't find the running binary"))?;
    let mut last_step = "Fetching";
    let installed = match veyveytool_update::update_if_changed(
        &provenance,
        &config,
        &commit,
        &executable,
        &mut |step| {
            last_step = match &step {
                Step::Fetching => "Fetching",
                Step::FetchingDependencies => "FetchingDependencies",
                Step::Building { .. } => "Building",
                Step::Installing => "Installing",
            };
            match step {
                Step::Fetching => println!("fetching…"),
                Step::FetchingDependencies => {
                    println!("fetching dependencies (git CLI for gubtool-fork)…")
                }
                Step::Building { line, .. } => {
                    if line.trim_start().starts_with("Compiling veyveytool ")
                        || line.contains("Finished")
                        || line.contains("error")
                    {
                        println!("  {}", line.trim());
                    }
                }
                Step::Installing => println!("installing…"),
            }
        },
    ) {
        Ok(Some(installed)) => installed,
        Ok(None) => {
            println!("up to date");
            return Ok(());
        }
        Err(error) => {
            let msg = format!("{error:#}");
            eprintln!(
                "\n--- copy-paste diagnostics ---\n{}--- end diagnostics ---",
                veyveytool_update::diagnostics_with_config(
                    &provenance,
                    &config,
                    last_step,
                    Some(&executable),
                    &msg
                )
            );
            return Err(error);
        }
    };
    println!(
        "installed {} at {}",
        commit.get(..7).unwrap_or(&commit),
        installed.display()
    );
    Ok(())
}
