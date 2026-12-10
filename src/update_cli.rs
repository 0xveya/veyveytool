//! `veyveytool update`: check for and install updates without the window,
//! and the build's provenance (shared with Settings → Updates).
use anyhow::Result;
use clap::Subcommand;
use veyveytool_update::{Provenance, Status, Step};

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
    /// Show this build and the commits on the remote branch since it.
    Check,
    /// Build the newest commit in the update checkout and replace this binary
    /// (the old one stays as `<name>.old`).
    Install,
}

pub fn run(action: Action) -> Result<()> {
    let provenance = provenance();
    println!(
        "installed {} ({}){} from {} ({})",
        env!("CARGO_PKG_VERSION"),
        provenance.short(),
        if provenance.dirty {
            " with local changes"
        } else {
            ""
        },
        if provenance.remote.is_empty() {
            "no remote"
        } else {
            provenance.remote.as_str()
        },
        provenance.branch
    );
    if let Some(reason) = veyveytool_update::unsupported(&provenance) {
        anyhow::bail!("{reason}");
    }
    let status = veyveytool_update::check(&provenance, true)?;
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
            commit.clone()
        }
    };
    if matches!(action, Action::Check) {
        return Ok(());
    }
    let executable = std::env::current_exe()?;
    let installed =
        veyveytool_update::update(&provenance, &commit, &executable, &mut |step| match step {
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
        })?;
    println!(
        "installed {} at {}",
        commit.get(..7).unwrap_or(&commit),
        installed.display()
    );
    Ok(())
}
