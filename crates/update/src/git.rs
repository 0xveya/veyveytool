//! Git helpers: non-interactive remote queries, clone syncing, error explanations,
//! and credential redaction.
use crate::fs::{ensure_writable_dir, remove_dir_force};
use anyhow::{Context, Result, anyhow, bail, ensure};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use veyveytool_programs::quiet;

pub(crate) fn git(dir: Option<&Path>, args: &[&str]) -> Result<String> {
    git_with_cwd(dir, None, args)
}

pub(crate) fn git_with_cwd(
    dir: Option<&Path>,
    cwd: Option<&Path>,
    args: &[&str],
) -> Result<String> {
    let output = run_git(dir, cwd, args)?;
    if !output.status.success() {
        return Err(failure(args, &output));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The answer of a git command that says no with exit code 1.
fn git_asks(dir: &Path, args: &[&str]) -> Result<bool> {
    let output = run_git(Some(dir), None, args)?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(failure(args, &output)),
    }
}

/// Whether `commit` is `descendant` or came before it. Not so for a commit the
/// repository doesn't have.
pub(crate) fn is_ancestor(dir: &Path, commit: &str, descendant: &str) -> Result<bool> {
    Ok(git_asks(dir, &["cat-file", "-e", commit])?
        && git_asks(
            dir,
            &["merge-base", "--is-ancestor", "--", commit, descendant],
        )?)
}

fn failure(args: &[&str], output: &Output) -> anyhow::Error {
    let stderr = redact(String::from_utf8_lossy(&output.stderr).trim());
    let command = redact(&args.join(" "));
    match explain(&stderr) {
        Some(help) => anyhow!("{help}\n(git {command}: {stderr})"),
        None => anyhow!("git {command}: {stderr}"),
    }
}

fn run_git(dir: Option<&Path>, cwd: Option<&Path>, args: &[&str]) -> Result<Output> {
    let mut command = quiet("git");
    if let Some(dir) = dir {
        command.arg("-C").arg(dir);
    }
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    // Never block on a password prompt: fail with git's message instead.
    command.args(args).stdin(Stdio::null());
    non_interactive(&mut command, dir.or(cwd));
    match command.output() {
        Ok(output) => Ok(output),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            bail!("git isn't installed (or not on PATH). Install git, then check again")
        }
        Err(error) => Err(error).context("Run git"),
    }
}

/// Never block on a password or host-key prompt. The user's own SSH setup
/// (`GIT_SSH_COMMAND`, `GIT_SSH`, `core.sshCommand`) is kept; only plain `ssh`
/// gets batch-mode options added. `dir` is where `command` works, as a
/// repository may have a setup of its own.
pub(crate) fn non_interactive(command: &mut Command, dir: Option<&Path>) {
    command.env("GIT_TERMINAL_PROMPT", "0");
    let configured = ["GIT_SSH_COMMAND", "GIT_SSH"]
        .iter()
        .any(|name| std::env::var_os(name).is_some())
        || quiet("git")
            .arg("-C")
            .arg(dir.unwrap_or(Path::new(".")))
            .args(["config", "--get", "core.sshCommand"])
            .stdin(Stdio::null())
            .output()
            .is_ok_and(|o| o.status.success() && !o.stdout.is_empty());
    if !configured {
        command.env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o ConnectTimeout=10",
        );
    }
}

/// A plain explanation and fix for the git and build failures people actually
/// hit when updating from a private repository.
pub fn explain(stderr: &str) -> Option<&'static str> {
    let s = stderr.to_ascii_lowercase();
    Some(if s.contains("permission denied (publickey)") {
        "The repository is private and GitHub refused your SSH key. Add a key with access to it \
         (check with `ssh -T git@github.com`), or load it into your ssh-agent, then check again"
    } else if s.contains("host key verification failed") {
        "github.com isn't in your known_hosts yet. Run `ssh -T git@github.com` once in a terminal \
         and accept the key, then check again"
    } else if s.contains("repository not found")
        || s.contains("could not read from remote repository")
    {
        "The repository wasn't found or your account has no access to it. For a private repository \
         your SSH key (or credential helper) must belong to an account that can read it"
    } else if s.contains("could not resolve host")
        || s.contains("network is unreachable")
        || s.contains("connection timed out")
        || s.contains("operation timed out")
        || s.contains("connection refused")
    {
        "Can't reach the git server. Check your network connection, then check again"
    } else if s.contains("terminal prompts disabled") || s.contains("could not read username") {
        "The remote asked for a username/password, which can't be typed here. Use an SSH remote \
         with a key, or set up a git credential helper that stores your token"
    } else if s.contains("agent refused operation") || s.contains("sign_and_send_pubkey") {
        "Your ssh-agent refused to use the key (locked or needs confirmation). Unlock it, then check again"
    } else if s.contains("link.exe")
        && (s.contains("not found") || s.contains("could not be found"))
    {
        "Rust's MSVC toolchain needs the Visual Studio Build Tools with the \"Desktop development \
         with C++\" workload (or switch to the GNU toolchain). Install them, then update again"
    } else if s.contains("linker `cc` not found") || s.contains("linker 'cc' not found") {
        "No C compiler/linker was found. Install gcc or clang (on Arch: base-devel), then update again"
    } else if s.contains("no space left on device")
        || s.contains("not enough space on the disk")
        || s.contains("os error 112")
        || s.contains("os error 28")
    {
        "The disk is full. A build needs a few GB in the temporary folder; free some space, then \
         update again"
    } else if s.contains("being used by another process") || s.contains("os error 32") {
        "A file is in use by another program (often an antivirus scan or another veyveytool). \
         Wait a moment or close it, then update again"
    } else if s.contains("access is denied") || s.contains("os error 5)") {
        "Windows denied access to a file. If veyveytool is installed in a protected folder \
         (Program Files), move it to a folder you own, or check your antivirus, then update again"
    } else if s.contains("dubious ownership") {
        "Git refused the update folder because it is owned by another Windows account (for \
         example, an earlier run as Administrator). Delete the update folder or set \
         VEYVEYTOOL_UPDATE_DIR to a writable folder, then update again"
    } else if s.contains("no default toolchain") || s.contains("rustup could not choose a version")
    {
        "rustup has no default Rust toolchain. Run `rustup default stable`, then update again"
    } else {
        return None;
    })
}

/// True when `stderr` indicates a remote/network/auth failure that recloning
/// locally will never fix. Local permission/corruption errors return `false` so
/// `sync_clone` can recover by recreating the cache clone.
fn is_remote_error(stderr: &str) -> bool {
    let s = stderr.to_ascii_lowercase();
    s.contains("permission denied (publickey)")
        || s.contains("host key verification failed")
        || s.contains("repository not found")
        || s.contains("could not read from remote repository")
        || s.contains("could not resolve host")
        || s.contains("network is unreachable")
        || s.contains("connection timed out")
        || s.contains("operation timed out")
        || s.contains("connection refused")
        || s.contains("terminal prompts disabled")
        || s.contains("could not read username")
        || s.contains("agent refused operation")
        || s.contains("sign_and_send_pubkey")
}

/// Head commit of `branch` on `remote`.
pub fn remote_head(remote: &str, branch: &str) -> Result<String> {
    ensure!(
        !remote.starts_with('-'),
        "Refusing the git remote {remote:?}"
    );
    ensure!(
        !branch.starts_with('-') && !branch.contains(".."),
        "Refusing the branch {branch:?}"
    );
    let tmp = std::env::temp_dir();
    let out = git_with_cwd(
        None,
        Some(&tmp),
        &["ls-remote", "--", remote, &format!("refs/heads/{branch}")],
    )
    .with_context(|| format!("Ask {} for {branch}", sanitize_remote(remote)))?;
    let commit = out
        .split_whitespace()
        .next()
        .with_context(|| format!("{} has no branch {branch}", sanitize_remote(remote)))?;
    Ok(commit.to_owned())
}

/// Clones or fetches `remote` into `dir` and returns the fetched branch head.
/// When `allow_reclone` is `false` (e.g. a user-configured repo checkout),
/// `dir` is never deleted on error.
pub(crate) fn sync_clone(
    dir: &Path,
    remote: &str,
    branch: &str,
    allow_reclone: bool,
) -> Result<String> {
    if dir.join(".git").is_dir() {
        // By address: `origin` belongs to whoever made the checkout.
        let updated = git(Some(dir), &["fetch", "--quiet", "--", remote, branch]);
        if let Err(error) = updated {
            let msg = format!("{error:#}");
            // Network and remote-auth problems are reported as they are; any
            // local corruption, read-only packfile, or permission snag gets
            // recloned once into a clean folder (only for managed clones).
            if !allow_reclone || is_remote_error(&msg) {
                return Err(error);
            }
            remove_dir_force(dir)
                .with_context(|| format!("Remove the damaged update clone {}", dir.display()))?;
            return sync_clone(dir, remote, branch, false);
        }
    } else {
        if dir.exists() {
            if !allow_reclone {
                let is_empty = std::fs::read_dir(dir)
                    .map(|mut d| d.next().is_none())
                    .unwrap_or(false);
                ensure!(
                    is_empty,
                    "Configured repo folder {} is not empty and has no .git directory",
                    dir.display()
                );
            } else {
                remove_dir_force(dir)
                    .with_context(|| format!("Clean incomplete update folder {}", dir.display()))?;
            }
        }
        let parent = dir.parent().context("Update directory has no parent")?;
        ensure_writable_dir(parent)?;
        let dir_text = dir.to_str().context("Update directory path is not UTF-8")?;
        git_with_cwd(
            None,
            Some(parent),
            &[
                "clone", "--quiet", "--branch", branch, "--", remote, dir_text,
            ],
        )?;
    }
    git(Some(dir), &["rev-parse", "FETCH_HEAD"])
        .or_else(|_| git(Some(dir), &["rev-parse", &format!("origin/{branch}")]))
}

/// [`sanitize_remote`] for every address in a text, like an error message.
pub fn redact(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let scheme = rest[..at]
            .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '+')
            .map_or(0, |i| {
                i + rest[i..].chars().next().map_or(1, char::len_utf8)
            });
        let end = rest[at..]
            .find(|c: char| c.is_whitespace() || "'\"<>`".contains(c))
            .map_or(rest.len(), |i| at + i);
        clean.push_str(&rest[..scheme]);
        clean.push_str(&sanitize_remote(&rest[scheme..end]));
        rest = &rest[end..];
    }
    clean + rest
}

/// Strip credentials (`https://user:pass@host/...`, and whatever follows a `?`,
/// like the signature of a download link) from an address before showing it or
/// putting it into a shareable diagnostics report.
pub fn sanitize_remote(remote: &str) -> String {
    let (remote, query) = match remote.split_once('?') {
        Some((address, _)) if address.contains("://") => (address, "?***"),
        _ => (remote, ""),
    };
    if let Some(scheme_end) = remote.find("://") {
        let after_scheme = &remote[scheme_end + 3..];
        let authority_end = after_scheme.find('/').unwrap_or(after_scheme.len());
        let authority = &after_scheme[..authority_end];
        if let Some(at) = authority.rfind('@') {
            return format!(
                "{}***@{}{query}",
                &remote[..scheme_end + 3],
                &after_scheme[at + 1..]
            );
        }
    }
    format!("{remote}{query}")
}
