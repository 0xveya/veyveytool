//! Update checks and updates from releases, source or a chosen binary.
//!
//! A build knows its [`Provenance`]: the commit it was built from, the git
//! remote and branch it tracks, and its source checkout. [`check`] asks the
//! remote for the branch head with `git` itself, so private repositories work
//! through whatever credentials the user's git already has (SSH keys, a
//! credential helper), and lists the commits in between from a cache clone.
//! [`update`] builds a commit in that separate clone (never in the user's own
//! checkout unless configured), then swaps the running executable for the new
//! one, keeping the old one as a backup; a failed build leaves the installed
//! binary untouched.
//!
//! Everything here blocks (network, builds): call it off the UI thread.

mod binary;
mod build;
mod config;
mod diagnostics;
mod fs;
mod git;
mod lock;
mod process;
mod release;
#[cfg(test)]
mod tests;

pub use build::{
    changes_since, check, check_with_config, install, package_version, update, update_if_changed,
    update_with_config,
};
pub use config::{UpdateConfig, UpdateMode, config_path, load_config, save_config};
pub use diagnostics::{diagnostics, diagnostics_with_config, self_test, self_test_with_config};
pub use fs::cache_dir;
pub use git::{explain, redact, remote_head, sanitize_remote};
pub use lock::{InstallLock, lock_folder};
pub use process::output_within;
pub use release::{Downloaded, GitHub};

use std::path::PathBuf;

/// Prefix and suffix of the files downloads and new binaries go to before they
/// replace the installed one.
pub const DOWNLOAD: (&str, &str) = (".vt-download-", ".tmp");

/// Where setup lists the app among Windows' installed apps, in the registry of
/// the current user.
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\veyveytool";

/// Where this build came from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Provenance {
    /// How it was installed: `source` (built from a git checkout) or `release`
    /// (a published binary).
    pub kind: String,
    /// The app version (`CARGO_PKG_VERSION`).
    pub version: String,
    pub commit: String,
    /// Built with uncommitted changes.
    pub dirty: bool,
    pub remote: String,
    pub branch: String,
    /// The checkout it was built in (for display; updates never touch it unless
    /// explicitly configured).
    pub source: PathBuf,
}

impl Provenance {
    pub fn short(&self) -> &str {
        self.commit.get(..7).unwrap_or(&self.commit)
    }
}

/// One commit in the changelog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub commit: String,
    /// Commit date, `YYYY-MM-DD`.
    pub date: String,
    pub subject: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    UpToDate,
    /// `changes` are newest first; empty when the history couldn't be listed.
    Available {
        commit: String,
        changes: Vec<Change>,
        /// The app version at that commit (`package.version`), when known.
        version: Option<String>,
        /// CHANGELOG.md sections newer than the installed version (Markdown).
        changelog: Option<String>,
    },
    /// The installed commit isn't on the remote branch (local or unpushed work).
    Diverged {
        remote_commit: String,
    },
}

/// Progress messages from [`update`].
#[derive(Clone, Debug)]
pub enum Step {
    Fetching,
    /// `cargo fetch` of crates and git dependencies.
    FetchingDependencies,
    /// A line of build output; `compiled` crates of about `total` are done.
    Building {
        line: String,
        compiled: usize,
        total: usize,
    },
    Installing,
}

/// One check performed by [`self_test`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelfTestCheck {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

/// Result of [`self_test`]: per-step outcomes plus a copy-pasteable diagnostics report.
#[derive(Clone, Debug)]
pub struct SelfTestReport {
    pub ok: bool,
    pub checks: Vec<SelfTestCheck>,
    pub diagnostics: String,
}

/// Why updates can't work for this build with the active [`UpdateConfig`], if they can't.
pub fn unsupported_for(provenance: &Provenance, config: &UpdateConfig) -> Option<String> {
    match config.mode {
        UpdateMode::Binary => {
            if config.normalized_binary_path().is_none() {
                Some("Set a binary file, folder, or URL to use Binary updates".into())
            } else {
                None
            }
        }
        UpdateMode::Source => unsupported(provenance),
        UpdateMode::Release => release::unsupported(provenance).map(str::to_owned),
    }
}

/// Why source updates can't work for this build, if they can't.
pub fn unsupported(provenance: &Provenance) -> Option<String> {
    if provenance.commit.is_empty() {
        return Some(
            "This build doesn't know its git commit (built outside a git checkout)".into(),
        );
    }
    if provenance.remote.is_empty() {
        return Some("This build's checkout has no git remote to update from".into());
    }
    if provenance.remote.starts_with('-') {
        return Some(format!("Refusing the git remote {:?}", provenance.remote));
    }
    if provenance.remote.starts_with("file://") || provenance.remote.contains("/.cargo/git/") {
        return Some(
            "This build came from Cargo's git cache; build it from a clone of the repository to get updates".into(),
        );
    }
    None
}
