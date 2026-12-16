//! Update checks and source updates.
//!
//! A build knows its [`Provenance`]: the commit it was built from, the git
//! remote and branch it tracks, and its source checkout. [`check`] asks the
//! remote for the branch head with `git` itself, so private repositories work
//! through whatever credentials the user's git already has (SSH keys, a
//! credential helper), and lists the commits in between from a cache clone.
//! [`update`] builds a commit in that separate clone (never in the user's own
//! checkout), then swaps the running executable for the new one, keeping the
//! old one as a backup; a failed build leaves the installed binary untouched.
//!
//! Everything here blocks (network, builds): call it off the UI thread.
use anyhow::{Context, Result, bail, ensure};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A command that never opens a console window on Windows. The app is a GUI
/// program there, so every console child (git, mise, cargo and what they
/// start) would otherwise flash its own window while updating.
fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// `CREATE_NO_WINDOW` from the Win32 process creation flags.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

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
    /// The checkout it was built in (for display; updates never touch it).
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

/// Why updates can't work for this build, if they can't.
pub fn unsupported(provenance: &Provenance) -> Option<String> {
    if provenance.kind == "release" {
        return Some(
            "Updating release binaries isn't available yet: no releases are published. \
             Build from a clone of the repository to get source updates"
                .into(),
        );
    }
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

fn git(dir: Option<&Path>, args: &[&str]) -> Result<String> {
    git_with_cwd(dir, None, args)
}

fn git_with_cwd(dir: Option<&Path>, cwd: Option<&Path>, args: &[&str]) -> Result<String> {
    let mut command = quiet_command("git");
    if let Some(dir) = dir {
        // The update clone is managed by veyveytool; avoid Windows "dubious
        // ownership" failures when a user switches between elevated and normal runs.
        command.args(["-c", "safe.directory=*"]);
        command.arg("-C").arg(dir);
    }
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    // Never block on a password prompt: fail with git's message instead.
    command.args(args).stdin(Stdio::null());
    non_interactive(&mut command);
    let output = match command.output() {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            bail!("git isn't installed (or not on PATH). Install git, then check again")
        }
        Err(error) => return Err(error).context("Run git"),
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        match explain(stderr) {
            Some(help) => bail!("{help}\n(git {}: {stderr})", args.join(" ")),
            None => bail!("git {}: {stderr}", args.join(" ")),
        }
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// A plain explanation and fix for the git failures people actually hit when
/// updating from a private repository.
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

/// How to get Rust on this platform, for "cargo not found".
fn rust_install_hint() -> &'static str {
    if cfg!(windows) {
        "Install Rust from https://rustup.rs (it also asks for the Visual Studio Build Tools), \
         then update again"
    } else {
        "Install Rust with rustup (https://rustup.rs) or your package manager, or install mise, \
         then update again"
    }
}

/// Retry a file operation that Windows may briefly refuse while another
/// program (an antivirus scan of the fresh binary, a closing instance) holds
/// the file.
fn retry_io<T>(mut op: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let mut wait = std::time::Duration::from_millis(100);
    for _ in 0..6 {
        match op() {
            Err(error)
                if error.kind() == std::io::ErrorKind::PermissionDenied
                    || error.raw_os_error() == Some(32) =>
            {
                std::thread::sleep(wait);
                wait *= 2;
            }
            other => return other,
        }
    }
    op()
}

/// Never block on a password or host-key prompt. The user's own SSH setup
/// (`GIT_SSH_COMMAND`, `GIT_SSH`, `core.sshCommand`) is kept; only plain `ssh`
/// gets batch-mode options added.
fn non_interactive(command: &mut Command) {
    command.env("GIT_TERMINAL_PROMPT", "0");
    let configured = std::env::var_os("GIT_SSH").is_some()
        || quiet_command("git")
            .args(["config", "--get", "core.sshCommand"])
            .stdin(Stdio::null())
            .output()
            .is_ok_and(|o| o.status.success() && !o.stdout.is_empty());
    if !configured {
        let base = std::env::var("GIT_SSH_COMMAND").unwrap_or_else(|_| "ssh".into());
        command.env(
            "GIT_SSH_COMMAND",
            format!("{base} -o BatchMode=yes -o ConnectTimeout=10"),
        );
    }
}

/// Serializes use of the shared update clone across processes (fetch, checkout
/// and build must see one commit).
fn lock(dir: &Path) -> Result<std::fs::File> {
    let parent = dir.parent().context("Update directory has no parent")?;
    std::fs::create_dir_all(parent)?;
    let file = std::fs::File::create(parent.join("update.lock"))?;
    file.lock().context("Lock the update checkout")?;
    Ok(file)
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
    let out = git(
        None,
        &["ls-remote", "--", remote, &format!("refs/heads/{branch}")],
    )
    .with_context(|| format!("Ask {remote} for {branch}"))?;
    let commit = out
        .split_whitespace()
        .next()
        .with_context(|| format!("{remote} has no branch {branch}"))?;
    Ok(commit.to_owned())
}

/// Remove a directory tree even when Windows marks files inside it read-only
/// (Git marks `.git/objects/pack/*.pack` and `*.idx` read-only on Windows,
/// which makes `std::fs::remove_dir_all` fail with `Access is denied`).
fn remove_dir_force(dir: &Path) -> std::io::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    clear_readonly_recursive(dir);
    retry_io(|| std::fs::remove_dir_all(dir))
}

fn clear_readonly_recursive(path: &Path) {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                perms.set_mode(perms.mode() | 0o200);
            }
            #[cfg(not(unix))]
            {
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
            }
            let _ = std::fs::set_permissions(path, perms);
        }
        if meta.file_type().is_dir()
            && let Ok(entries) = std::fs::read_dir(path)
        {
            for entry in entries.flatten() {
                clear_readonly_recursive(&entry.path());
            }
        }
    }
}

/// Verify `dir` exists (creating it if needed) and that the current user can
/// actually create, write, and delete files inside it.
fn ensure_writable_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("Create folder {}", dir.display()))?;
    probe_dir_writable(dir)
}

/// Verify the current process can create and delete a file inside `dir`.
fn probe_dir_writable(dir: &Path) -> Result<()> {
    let probe = dir.join(format!(".vt-write-probe-{}", std::process::id()));
    let _ = std::fs::remove_file(&probe);
    std::fs::write(&probe, b"ok")
        .with_context(|| format!("Folder is not writable: {}", dir.display()))?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

/// Candidate locations for the update source clone, preferred first.
///
/// On Windows, `data_local_dir()` (`%LOCALAPPDATA%`) is preferred over
/// `data_dir()` (`%APPDATA%`, which may be roaming/redirected/protected), and
/// falls back through cache/data/temp directories if an earlier location isn't
/// writable by the current user.
fn cache_dir_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(custom) = std::env::var_os("VEYVEYTOOL_UPDATE_DIR")
        && !custom.is_empty()
    {
        candidates.push(PathBuf::from(custom));
    }
    for base in [dirs::data_local_dir(), dirs::cache_dir(), dirs::data_dir()]
        .into_iter()
        .flatten()
    {
        candidates.push(base.join("veyveytool").join("update-source"));
    }
    candidates.push(std::env::temp_dir().join("veyveytool-update-source"));

    // Keep only absolute, deduplicated paths so a restricted CWD (like
    // `C:\Windows\System32`) can never receive a relative clone.
    let mut unique = Vec::new();
    for path in candidates {
        let abs = if path.is_absolute() {
            path
        } else if let Ok(cwd) = std::env::current_dir() {
            cwd.join(path)
        } else {
            continue;
        };
        if !unique.contains(&abs) {
            unique.push(abs);
        }
    }
    unique
}

/// Pick the first candidate whose parent is writable and whose clone folder is
/// either absent, writable, removable, or replaceable by a writable sibling.
fn choose_cache_dir_from(candidates: &[PathBuf]) -> Result<PathBuf> {
    let mut errors = Vec::new();
    for candidate in candidates {
        let Some(parent) = candidate.parent() else {
            continue;
        };
        if let Err(err) = ensure_writable_dir(parent) {
            errors.push(format!("{}: {err:#}", candidate.display()));
            continue;
        }
        if !candidate.exists() {
            return Ok(candidate.clone());
        }
        let git_dir = candidate.join(".git");
        let dir_writable = probe_dir_writable(candidate).is_ok()
            && (!git_dir.exists() || probe_dir_writable(&git_dir).is_ok());
        if dir_writable {
            return Ok(candidate.clone());
        }
        // Existing clone is not writable (for example, created during an earlier
        // Administrator run on Windows): try clearing it, or use a fresh sibling
        // inside the writable parent.
        if remove_dir_force(candidate).is_ok() {
            return Ok(candidate.clone());
        }
        let sibling = parent.join(format!(
            "{}-user",
            candidate
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("update-source")
        ));
        if !sibling.exists() || probe_dir_writable(&sibling).is_ok() {
            return Ok(sibling);
        }
        errors.push(format!(
            "{}: existing folder is not writable or removable",
            candidate.display()
        ));
    }
    bail!(
        "Couldn't find a writable folder for the update checkout ({}). \
         Set VEYVEYTOOL_UPDATE_DIR to a folder you own, then update again",
        errors.join("; ")
    )
}

/// The clone updates are checked against and built in.
pub fn cache_dir() -> Result<PathBuf> {
    choose_cache_dir_from(&cache_dir_candidates())
}

/// Clones or fetches `remote` into `dir` and returns the fetched branch head.
fn sync_clone(dir: &Path, remote: &str, branch: &str) -> Result<String> {
    sync_clone_inner(dir, remote, branch, true)
}

fn sync_clone_inner(dir: &Path, remote: &str, branch: &str, allow_reclone: bool) -> Result<String> {
    if dir.join(".git").is_dir() {
        let updated = git(Some(dir), &["remote", "set-url", "--", "origin", remote])
            .and_then(|_| git(Some(dir), &["fetch", "--quiet", "origin", branch]));
        if let Err(error) = updated {
            let msg = format!("{error:#}");
            // Network and remote-auth problems are reported as they are; any
            // local corruption, read-only packfile, or permission snag gets
            // recloned once into a clean folder.
            if !allow_reclone || is_remote_error(&msg) {
                return Err(error);
            }
            remove_dir_force(dir)
                .with_context(|| format!("Remove the damaged update clone {}", dir.display()))?;
            return sync_clone_inner(dir, remote, branch, false);
        }
    } else {
        if dir.exists() {
            remove_dir_force(dir)
                .with_context(|| format!("Clean incomplete update folder {}", dir.display()))?;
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

/// Compares the build with the remote branch. `history` also fetches the cache
/// clone to list the commits in between (slower; skip it for a quick probe).
pub fn check(provenance: &Provenance, history: bool) -> Result<Status> {
    check_with(provenance, history, &cache_dir()?)
}

fn check_with(provenance: &Provenance, history: bool, dir: &Path) -> Result<Status> {
    if let Some(reason) = unsupported(provenance) {
        bail!("{reason}");
    }
    let head = remote_head(&provenance.remote, &provenance.branch)?;
    if head == provenance.commit {
        return Ok(Status::UpToDate);
    }
    if !history {
        return Ok(Status::Available {
            commit: head,
            changes: Vec::new(),
            version: None,
            changelog: None,
        });
    }
    let _lock = lock(dir)?;
    let fetched = sync_clone(dir, &provenance.remote, &provenance.branch)?;
    let known = git(
        Some(dir),
        &[
            "merge-base",
            "--is-ancestor",
            "--",
            &provenance.commit,
            &fetched,
        ],
    )
    .is_ok();
    if !known {
        return Ok(Status::Diverged {
            remote_commit: fetched,
        });
    }
    let log = git(
        Some(dir),
        &[
            "log",
            "--format=%H%x09%cs%x09%s",
            "--end-of-options",
            &format!("{}..{fetched}", provenance.commit),
        ],
    )?;
    let changes = log
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            Some(Change {
                commit: parts.next()?.to_owned(),
                date: parts.next()?.to_owned(),
                subject: parts.next()?.to_owned(),
            })
        })
        .collect();
    let version = git(Some(dir), &["show", &format!("{fetched}:Cargo.toml")])
        .ok()
        .and_then(|manifest| package_version(&manifest));
    let changelog = git(Some(dir), &["show", &format!("{fetched}:CHANGELOG.md")])
        .ok()
        .and_then(|text| changes_since(&text, &provenance.version));
    Ok(Status::Available {
        commit: fetched,
        changes,
        version,
        changelog,
    })
}

/// The `## ` sections of a changelog above the one for `installed` (or the
/// newest section when `installed` isn't listed).
pub fn changes_since(changelog: &str, installed: &str) -> Option<String> {
    let start = changelog.find("\n## ")? + 1;
    let body = &changelog[start..];
    let installed_heading = format!("## {installed} ");
    let end = body
        .match_indices("\n## ")
        .map(|(i, _)| i + 1)
        .find(|&i| {
            body[i..].starts_with(&installed_heading)
                || body[i..].trim_end() == format!("## {installed}")
        })
        .or_else(|| body.match_indices("\n## ").map(|(i, _)| i + 1).next())
        .unwrap_or(body.len());
    let text = body[..end].trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// `version` of the `[package]` table in a Cargo manifest.
pub fn package_version(manifest: &str) -> Option<String> {
    let mut in_package = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
        } else if in_package
            && let Some(rest) = line.strip_prefix("version")
            && let Some(value) = rest.trim_start().strip_prefix('=')
        {
            return Some(value.trim().trim_matches('"').to_owned());
        }
    }
    None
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

/// A temporary build directory, removed when dropped (also on failure), so
/// an update leaves nothing behind but the installed binary.
struct TempTarget(PathBuf);

impl TempTarget {
    fn new(commit: &str, cache_parent: Option<&Path>) -> Result<Self> {
        let mut roots = vec![std::env::temp_dir()];
        if let Some(parent) = cache_parent {
            roots.push(parent.join("build-tmp"));
        }
        if let Some(cache) = dirs::cache_dir() {
            roots.push(cache.join("veyveytool").join("build-tmp"));
        }
        if let Some(local) = dirs::data_local_dir() {
            roots.push(local.join("veyveytool").join("build-tmp"));
        }
        let mut temp = None;
        let mut errors = Vec::new();
        for root in roots {
            match ensure_writable_dir(&root) {
                Ok(()) => {
                    temp = Some(root);
                    break;
                }
                Err(err) => errors.push(format!("{}: {err:#}", root.display())),
            }
        }
        let temp = temp.with_context(|| {
            format!(
                "Couldn't find a writable temporary build folder ({})",
                errors.join("; ")
            )
        })?;
        // Builds an earlier update left after a crash or power loss (only one
        // update runs at a time: the caller holds the update lock).
        if let Ok(entries) = std::fs::read_dir(&temp) {
            for entry in entries.flatten() {
                if entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("vt-update-")
                {
                    let _ = remove_dir_force(&entry.path());
                }
            }
        }
        // Short, so deep build paths stay under Windows' path limits.
        let short = commit.get(..8).unwrap_or(commit);
        let mut path = temp.join(format!("vt-update-{short}"));
        if path.exists() && remove_dir_force(&path).is_err() {
            path = temp.join(format!("vt-update-{short}-{}", std::process::id()));
        }
        ensure_writable_dir(&path)
            .with_context(|| format!("Create the build folder {}", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for TempTarget {
    fn drop(&mut self) {
        let _ = remove_dir_force(&self.0);
    }
}

/// Roughly how many crates a build compiles: the packages in `Cargo.lock`.
fn crate_count(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("Cargo.lock"))
        .map(|lock| lock.matches("[[package]]").count())
        .unwrap_or(0)
}

/// Builds `commit` in the cache clone and replaces `executable` with the result.
/// The previous binary stays next to it as `<name>.old`. Returns the new
/// binary's path (equal to `executable`).
pub fn update(
    provenance: &Provenance,
    commit: &str,
    executable: &Path,
    progress: &mut dyn FnMut(Step),
) -> Result<PathBuf> {
    if let Some(reason) = unsupported(provenance) {
        bail!("{reason}");
    }
    ensure!(
        commit.len() >= 7 && commit.chars().all(|c| c.is_ascii_hexdigit()),
        "Not a commit id: {commit}"
    );
    progress(Step::Fetching);
    let dir = cache_dir()?;
    let _lock = lock(&dir)?;
    let fetched = sync_clone(&dir, &provenance.remote, &provenance.branch)?;
    // Only commits on the branch, newer than this build, are installed.
    git(
        Some(&dir),
        &["merge-base", "--is-ancestor", "--", commit, &fetched],
    )
    .with_context(|| format!("{commit} is not on {}", provenance.branch))?;
    git(
        Some(&dir),
        &[
            "merge-base",
            "--is-ancestor",
            "--",
            &provenance.commit,
            commit,
        ],
    )
    .with_context(|| format!("{commit} is not newer than this build"))?;
    git(Some(&dir), &["checkout", "--quiet", "--detach", commit])?;
    // Earlier versions kept build output in the update clone; it is not reused.
    let _ = remove_dir_force(&dir.join("target"));
    preflight(&dir, executable)?;
    fetch_dependencies(&dir, progress)?;
    // Compile in a temporary folder that is deleted afterwards, success or not.
    let target = TempTarget::new(commit, dir.parent())?;
    let built = build(&dir, &target.0, progress)?;
    progress(Step::Installing);
    install(&built, executable)?;
    drop(target);
    Ok(executable.to_owned())
}

/// Whether to run cargo through mise: the checkout uses it, mise is
/// installed, and `mise x -- cargo` actually works (a broken or partial mise
/// setup falls back to the system cargo instead of failing the update).
fn use_mise(dir: &Path) -> bool {
    if !dir.join("mise.toml").is_file() {
        return false;
    }
    // Trust the update clone's config like the user's own checkout.
    let trusted = quiet_command("mise")
        .args(["trust", "-q"])
        .current_dir(dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    trusted
        && quiet_command("mise")
            .args(["x", "--", "cargo", "--version"])
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
}

/// Make sure a working cargo is there and the install folder is writable
/// before the long download and build.
fn preflight(dir: &Path, executable: &Path) -> Result<()> {
    if let Some(install_dir) = executable.parent() {
        probe_dir_writable(install_dir).with_context(|| {
            format!(
                "Can't replace {} because {} isn't writable. Move veyveytool to a folder you own (not Program Files), then update again",
                executable.display(),
                install_dir.display()
            )
        })?;
    }
    let mut version = cargo(dir);
    version
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    match version.output() {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            match explain(&stderr) {
                Some(help) => bail!("cargo doesn't work: {help}"),
                None => bail!(
                    "cargo doesn't work ({}). {}",
                    stderr.trim(),
                    rust_install_hint()
                ),
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            bail!(
                "Rust (cargo) isn't installed or not on PATH. {}",
                rust_install_hint()
            )
        }
        Err(error) => Err(error).context("Run cargo"),
    }
}

/// `cargo`, through mise when the checkout uses it and mise works.
fn cargo(dir: &Path) -> Command {
    static MISE: std::sync::Mutex<Option<(PathBuf, bool)>> = std::sync::Mutex::new(None);
    let mise = {
        let mut cached = MISE.lock().unwrap_or_else(|e| e.into_inner());
        match &*cached {
            Some((cached_dir, mise)) if cached_dir == dir => *mise,
            _ => {
                let mise = use_mise(dir);
                *cached = Some((dir.to_owned(), mise));
                mise
            }
        }
    };
    let mut command = if mise {
        let mut c = quiet_command("mise");
        c.args(["x", "--", "cargo"]);
        c
    } else {
        quiet_command("cargo")
    };
    // Private git dependencies (gubtool-fork) are fetched by the git CLI, with
    // the user's SSH keys and credential helpers, never by cargo's built-in git.
    command
        .current_dir(dir)
        .env("CARGO_NET_GIT_FETCH_WITH_CLI", "true")
        .stdin(Stdio::null());
    non_interactive(&mut command);
    command
}

/// `cargo fetch --locked`: downloads crates and the private git dependencies
/// first, so access problems are explained before a long build starts.
fn fetch_dependencies(dir: &Path, progress: &mut dyn FnMut(Step)) -> Result<()> {
    progress(Step::FetchingDependencies);
    let output = cargo(dir)
        .args(["fetch", "--locked"])
        .output()
        .context("Run cargo (install Rust with rustup or mise)")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: Vec<&str> = stderr
            .lines()
            .rev()
            .take(12)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        match explain(&stderr) {
            Some(help) => bail!(
                "Fetching dependencies failed (gubtool-fork is a private git dependency): {help}\n{}",
                tail.join("\n")
            ),
            None => bail!("Fetching dependencies failed:\n{}", tail.join("\n")),
        }
    }
    Ok(())
}

/// `cargo build --release --locked`, through mise when the checkout uses it.
fn build(dir: &Path, target: &Path, progress: &mut dyn FnMut(Step)) -> Result<PathBuf> {
    let mut command = cargo(dir);
    // The output directory is ours, so a stray CARGO_TARGET_DIR can't make us
    // install an older artifact; private git dependencies use the user's git.
    let total = crate_count(dir);
    let mut compiled = 0;
    command
        .args(["build", "--release", "--locked"])
        .env("CARGO_TARGET_DIR", target)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    // Whatever was built before must not pass for this build's output.
    let name = if cfg!(windows) {
        "veyveytool.exe"
    } else {
        "veyveytool"
    };
    let built = target.join("release").join(name);
    let _ = std::fs::remove_file(&built);
    let mut child = command
        .spawn()
        .context("Run cargo (install Rust with rustup or mise)")?;
    let stderr = child.stderr.take().context("cargo output")?;
    let mut tail: std::collections::VecDeque<String> = std::collections::VecDeque::new();
    use std::io::BufRead;
    for line in std::io::BufReader::new(stderr).lines() {
        let line = line?;
        let trimmed = line.trim_start();
        if trimmed.starts_with("Compiling ") || trimmed.starts_with("Fresh ") {
            compiled += 1;
        }
        progress(Step::Building {
            line: line.clone(),
            compiled,
            total: total.max(compiled),
        });
        if tail.len() == 20 {
            tail.pop_front();
        }
        tail.push_back(line);
    }
    let status = child.wait()?;
    if !status.success() {
        let tail = tail.into_iter().collect::<Vec<_>>().join("\n");
        match explain(&tail) {
            Some(help) => {
                bail!("The build failed; the installed version is unchanged. {help}\n{tail}")
            }
            None => bail!("The build failed; the installed version is unchanged:\n{tail}"),
        }
    }
    ensure!(built.is_file(), "The build produced no {}", built.display());
    Ok(built)
}

/// Copies `built` next to `executable`, then swaps it in, keeping `<name>.old`.
pub fn install(built: &Path, executable: &Path) -> Result<()> {
    let backup = executable.with_extension("old");
    ensure!(
        executable
            .extension()
            .is_none_or(|e| e != "old" && e != "new")
            && backup != executable,
        "{} is a backup or staging file (another instance updated it?); restart veyveytool first",
        executable.display()
    );
    let staged = executable.with_extension("new");
    let _ = std::fs::remove_file(&staged);
    retry_io(|| std::fs::copy(built, &staged))
        .with_context(|| format!("Copy the new build to {}", staged.display()))?;
    retry_io(|| std::fs::File::open(&staged)?.sync_all())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
    }
    let mut backup = backup;
    if executable.exists() {
        // A running executable can be renamed (Unix and Windows), not
        // overwritten on Windows. An older backup that is still running
        // (Windows won't delete it) gets left alone under its name.
        if backup.exists() && std::fs::remove_file(&backup).is_err() {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            backup = executable.with_extension(format!("old-{stamp}"));
        }
        retry_io(|| std::fs::rename(executable, &backup))
            .with_context(|| format!("Move the current binary to {}", backup.display()))?;
    }
    if let Err(error) = retry_io(|| std::fs::rename(&staged, executable)) {
        // Put the old one back so the install keeps working.
        let _ = std::fs::rename(&backup, executable);
        let _ = std::fs::remove_file(&staged);
        return Err(error).with_context(|| format!("Install {}", executable.display()));
    }
    Ok(())
}

/// Strip embedded credentials (`https://user:pass@host/...`) from a git remote
/// URL before putting it into a shareable diagnostics report.
pub fn sanitize_remote(remote: &str) -> String {
    if let Some(scheme_end) = remote.find("://") {
        let after_scheme = &remote[scheme_end + 3..];
        let authority_end = after_scheme.find('/').unwrap_or(after_scheme.len());
        let authority = &after_scheme[..authority_end];
        if let Some(at) = authority.rfind('@') {
            return format!(
                "{}***@{}",
                &remote[..scheme_end + 3],
                &after_scheme[at + 1..]
            );
        }
    }
    remote.to_owned()
}

fn tool_version(program: &str, args: &[&str]) -> String {
    match quiet_command(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
    {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            stdout
                .lines()
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("ok")
                .to_owned()
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let first = stderr.lines().next().unwrap_or("").trim();
            format!("exit {:?} ({first})", out.status.code())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => "not found".into(),
        Err(err) => format!("error ({err})"),
    }
}

fn dir_status(path: &Path) -> String {
    let exists = path.exists();
    let has_git = path.join(".git").is_dir();
    let target = if exists {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    let writable = if target.exists() {
        match probe_dir_writable(target) {
            Ok(()) => "writable".into(),
            Err(err) => format!("NOT writable ({err:#})"),
        }
    } else {
        "missing".into()
    };
    format!("exists={exists}, git={has_git}, {writable}")
}

/// Build a copy-pasteable troubleshooting report for a failed update check or
/// install. Safe to share: strips credentials from remote URLs and never dumps
/// secret environment variables.
pub fn diagnostics(
    provenance: &Provenance,
    step: &str,
    executable: Option<&Path>,
    error: &str,
) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let _ = writeln!(out, "veyveytool update diagnostics");
    let _ = writeln!(
        out,
        "version: {} (commit {}, kind={}, dirty={})",
        provenance.version,
        provenance.short(),
        provenance.kind,
        provenance.dirty
    );
    let _ = writeln!(
        out,
        "platform: {} / {}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let _ = writeln!(
        out,
        "remote: {} (branch: {})",
        sanitize_remote(&provenance.remote),
        provenance.branch
    );
    if let Some(exe) = executable {
        let dir_note = match exe.parent() {
            Some(parent) => match probe_dir_writable(parent) {
                Ok(()) => "dir writable".to_owned(),
                Err(err) => format!("dir NOT writable ({err:#})"),
            },
            None => "no parent dir".to_owned(),
        };
        let _ = writeln!(out, "executable: {} ({dir_note})", exe.display());
    }
    match std::env::current_dir() {
        Ok(cwd) => {
            let _ = writeln!(out, "cwd: {}", cwd.display());
        }
        Err(err) => {
            let _ = writeln!(out, "cwd: error ({err})");
        }
    }
    let _ = writeln!(out, "cache candidates:");
    for candidate in cache_dir_candidates() {
        let _ = writeln!(
            out,
            "  - {} [{}]",
            candidate.display(),
            dir_status(&candidate)
        );
    }
    let temp = std::env::temp_dir();
    let _ = writeln!(out, "temp dir: {} [{}]", temp.display(), dir_status(&temp));
    let _ = write!(out, "env:");
    for name in [
        "LOCALAPPDATA",
        "APPDATA",
        "TEMP",
        "TMP",
        "CARGO_TARGET_DIR",
        "VEYVEYTOOL_UPDATE_DIR",
    ] {
        let state = match std::env::var_os(name) {
            Some(v) if !v.is_empty() => "set",
            Some(_) => "empty",
            None => "unset",
        };
        let _ = write!(out, " {name}={state}");
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "tools:");
    let _ = writeln!(out, "  git: {}", tool_version("git", &["--version"]));
    let _ = writeln!(out, "  cargo: {}", tool_version("cargo", &["--version"]));
    let _ = writeln!(out, "  rustc: {}", tool_version("rustc", &["--version"]));
    let _ = writeln!(out, "  mise: {}", tool_version("mise", &["--version"]));
    let _ = writeln!(out, "failed step: {step}");
    let _ = writeln!(out, "error:");
    let _ = writeln!(out, "{error}");
    out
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

/// Exercise a directory with create/write/read-only-file/remove (like a git
/// clone and cleanup on Windows), leaving nothing behind.
fn test_dir_lifecycle(parent: &Path, label: &str) -> Result<String> {
    let dir = parent.join(format!(".vt-selftest-{label}-{}", std::process::id()));
    let _ = remove_dir_force(&dir);
    let nested = dir.join(".git").join("objects").join("pack");
    std::fs::create_dir_all(&nested)
        .with_context(|| format!("Create test folder {}", nested.display()))?;
    let ro_file = nested.join("probe.idx");
    std::fs::write(&ro_file, b"selftest")
        .with_context(|| format!("Write test file {}", ro_file.display()))?;
    let mut perms = std::fs::metadata(&ro_file)?.permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&ro_file, perms)
        .with_context(|| format!("Set read-only on {}", ro_file.display()))?;
    remove_dir_force(&dir).with_context(|| format!("Remove test folder {}", dir.display()))?;
    ensure!(
        !dir.exists(),
        "Test folder still exists after removal: {}",
        dir.display()
    );
    Ok(format!(
        "{} (create, read-only cleanup OK)",
        parent.display()
    ))
}

/// Exercise atomic staging + rename + backup cleanup in `install_dir` without
/// touching the real running binary.
fn test_install_swap(install_dir: &Path) -> Result<String> {
    let pid = std::process::id();
    let staged = install_dir.join(format!(".vt-selftest-{pid}.new"));
    let active = install_dir.join(format!(".vt-selftest-{pid}.bin"));
    let backup = install_dir.join(format!(".vt-selftest-{pid}.old"));
    let _ = std::fs::remove_file(&staged);
    let _ = std::fs::remove_file(&active);
    let _ = std::fs::remove_file(&backup);

    let run = || -> Result<()> {
        std::fs::write(&active, b"old")?;
        std::fs::write(&staged, b"new")?;
        retry_io(|| std::fs::File::open(&staged)?.sync_all())?;
        retry_io(|| std::fs::rename(&active, &backup))?;
        retry_io(|| std::fs::rename(&staged, &active))?;
        ensure!(
            std::fs::read(&active)? == b"new",
            "swapped content mismatch"
        );
        ensure!(std::fs::read(&backup)? == b"old", "backup content mismatch");
        Ok(())
    };
    let result = run();
    let _ = std::fs::remove_file(&staged);
    let _ = std::fs::remove_file(&active);
    let _ = std::fs::remove_file(&backup);
    result.with_context(|| format!("Swap test in {}", install_dir.display()))?;
    Ok(format!(
        "{} (stage, rename, cleanup OK)",
        install_dir.display()
    ))
}

/// Non-destructive end-to-end updater test: exercises creating and removing
/// directories (including read-only `.git`-style files) in the update cache and
/// temp build folder, tests binary swap permissions in the install folder, and
/// checks `git`, `cargo`, and remote reachability. Leaves no temporary files
/// behind.
pub fn self_test(provenance: &Provenance, executable: Option<&Path>) -> SelfTestReport {
    let mut checks = Vec::new();
    let mut cache_parent: Option<PathBuf> = None;

    // 1. Update cache checkout folder (create, read-only file, remove).
    match cache_dir() {
        Ok(dir) => {
            if let Some(parent) = dir.parent() {
                cache_parent = Some(parent.to_path_buf());
                match test_dir_lifecycle(parent, "cache") {
                    Ok(detail) => checks.push(SelfTestCheck {
                        name: "Update checkout folder".into(),
                        ok: true,
                        detail,
                    }),
                    Err(err) => checks.push(SelfTestCheck {
                        name: "Update checkout folder".into(),
                        ok: false,
                        detail: format!("{err:#}"),
                    }),
                }
            } else {
                checks.push(SelfTestCheck {
                    name: "Update checkout folder".into(),
                    ok: false,
                    detail: format!("{} has no parent directory", dir.display()),
                });
            }
        }
        Err(err) => checks.push(SelfTestCheck {
            name: "Update checkout folder".into(),
            ok: false,
            detail: format!("{err:#}"),
        }),
    }

    // 2. Temporary build target folder (TempTarget create + remove).
    match TempTarget::new("selftest", cache_parent.as_deref()) {
        Ok(target) => {
            let path = target.0.clone();
            let detail = test_dir_lifecycle(&path, "build");
            drop(target);
            match detail {
                Ok(_) if !path.exists() => checks.push(SelfTestCheck {
                    name: "Temp build folder".into(),
                    ok: true,
                    detail: format!("{} (created and removed OK)", path.display()),
                }),
                Ok(_) => checks.push(SelfTestCheck {
                    name: "Temp build folder".into(),
                    ok: false,
                    detail: format!("{} was not removed on cleanup", path.display()),
                }),
                Err(err) => checks.push(SelfTestCheck {
                    name: "Temp build folder".into(),
                    ok: false,
                    detail: format!("{err:#}"),
                }),
            }
        }
        Err(err) => checks.push(SelfTestCheck {
            name: "Temp build folder".into(),
            ok: false,
            detail: format!("{err:#}"),
        }),
    }

    // 3. Install folder swap permissions (never touches the real executable).
    if let Some(exe) = executable {
        match exe.parent() {
            Some(dir) => match test_install_swap(dir) {
                Ok(detail) => checks.push(SelfTestCheck {
                    name: "Install folder permissions".into(),
                    ok: true,
                    detail,
                }),
                Err(err) => checks.push(SelfTestCheck {
                    name: "Install folder permissions".into(),
                    ok: false,
                    detail: format!("{err:#}"),
                }),
            },
            None => checks.push(SelfTestCheck {
                name: "Install folder permissions".into(),
                ok: false,
                detail: format!("{} has no parent folder", exe.display()),
            }),
        }
    }

    // 4. Git and Cargo tools.
    let git_ver = tool_version("git", &["--version"]);
    let git_ok = git_ver.starts_with("git ");
    checks.push(SelfTestCheck {
        name: "Git".into(),
        ok: git_ok,
        detail: git_ver,
    });

    let cargo_ver = tool_version("cargo", &["--version"]);
    let cargo_ok = cargo_ver.starts_with("cargo ");
    checks.push(SelfTestCheck {
        name: "Cargo".into(),
        ok: cargo_ok,
        detail: cargo_ver,
    });

    // 5. Remote access (only when provenance has a supported git remote).
    if let Some(reason) = unsupported(provenance) {
        checks.push(SelfTestCheck {
            name: "Remote access".into(),
            ok: true,
            detail: format!("skipped ({reason})"),
        });
    } else {
        match remote_head(&provenance.remote, &provenance.branch) {
            Ok(commit) => checks.push(SelfTestCheck {
                name: "Remote access".into(),
                ok: true,
                detail: format!(
                    "{} ({})",
                    sanitize_remote(&provenance.remote),
                    commit.get(..7).unwrap_or(&commit)
                ),
            }),
            Err(err) => checks.push(SelfTestCheck {
                name: "Remote access".into(),
                ok: false,
                detail: format!("{err:#}"),
            }),
        }
    }

    let ok = checks.iter().all(|c| c.ok);
    let summary = checks
        .iter()
        .map(|c| {
            format!(
                "[{}] {}: {}",
                if c.ok { "OK" } else { "FAIL" },
                c.name,
                c.detail
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let diagnostics = diagnostics(
        provenance,
        if ok {
            "SelfTest (passed)"
        } else {
            "SelfTest (failed)"
        },
        executable,
        &summary,
    );
    SelfTestReport {
        ok,
        checks,
        diagnostics,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_build_and_os_failures() {
        for (text, needle) in [
            ("error: linker `link.exe` not found", "Build Tools"),
            ("error: linker `cc` not found", "C compiler"),
            ("No space left on device (os error 28)", "disk is full"),
            (
                "The process cannot access the file because it is being used by another process. (os error 32)",
                "in use",
            ),
            ("Access is denied. (os error 5)", "denied access"),
            (
                "error: rustup could not choose a version of cargo to run",
                "rustup default stable",
            ),
        ] {
            let help = explain(text).unwrap_or_else(|| panic!("no help for {text:?}"));
            assert!(help.contains(needle), "{text:?} -> {help}");
        }
        assert!(explain("error[E0308]: mismatched types").is_none());
    }

    #[test]
    fn install_replaces_the_previous_backup() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("veyveytool");
        let built = dir.path().join("built");
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(&built, b"new").unwrap();
        install(&built, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::read(exe.with_extension("old")).unwrap(), b"old");
        // Again: the previous backup is replaced, no staging file is left.
        std::fs::write(&built, b"newer").unwrap();
        install(&built, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"newer");
        assert_eq!(std::fs::read(exe.with_extension("old")).unwrap(), b"new");
        assert!(!exe.with_extension("new").exists());
    }

    fn run(dir: &Path, args: &[&str]) {
        let status = quiet_command("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    #[test]
    fn check_lists_new_commits_from_a_remote() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let remote = temp.path().join("remote");
        std::fs::create_dir(&remote)?;
        run(&remote, &["init", "-q", "-b", "master"]);
        run(&remote, &["commit", "-q", "--allow-empty", "-m", "first"]);
        let first = git(Some(&remote), &["rev-parse", "HEAD"])?;
        run(&remote, &["commit", "-q", "--allow-empty", "-m", "second"]);
        run(&remote, &["commit", "-q", "--allow-empty", "-m", "third"]);
        let head = git(Some(&remote), &["rev-parse", "HEAD"])?;
        let provenance = Provenance {
            kind: "source".into(),
            version: "0.1.0".into(),
            commit: first.clone(),
            dirty: false,
            remote: remote.to_string_lossy().into_owned(),
            branch: "master".into(),
            source: PathBuf::new(),
        };
        // Quick probe: just the head.
        assert_eq!(
            check(&provenance, false)?,
            Status::Available {
                commit: head.clone(),
                changes: Vec::new(),
                version: None,
                changelog: None,
            }
        );
        let up_to_date = Provenance {
            commit: head.clone(),
            ..provenance.clone()
        };
        assert_eq!(check(&up_to_date, false)?, Status::UpToDate);
        // With history: the commits after the installed one, newest first.
        let cache = temp.path().join("cache");
        match check_with(&provenance, true, &cache)? {
            Status::Available {
                commit, changes, ..
            } => {
                assert_eq!(commit, head);
                let subjects: Vec<_> = changes.iter().map(|c| c.subject.as_str()).collect();
                assert_eq!(subjects, ["third", "second"]);
            }
            other => panic!("{other:?}"),
        }
        // A commit the remote doesn't have (local work) is reported, not guessed.
        let local = Provenance {
            commit: "0123456789abcdef0123456789abcdef01234567".into(),
            ..provenance.clone()
        };
        assert!(matches!(
            check_with(&local, true, &cache)?,
            Status::Diverged { .. }
        ));
        assert!(unsupported(&Provenance::default()).is_some());
        // Option-looking remotes and Cargo's git cache are refused, never run.
        for remote in [
            "--upload-pack=touch /tmp/pwned",
            "file:///home/u/.cargo/git/db/x",
        ] {
            let bad = Provenance {
                remote: remote.into(),
                ..provenance.clone()
            };
            assert!(unsupported(&bad).is_some(), "{remote}");
            assert!(check(&bad, false).is_err());
        }
        assert!(remote_head("--upload-pack=x", "master").is_err());
        let release = Provenance {
            kind: "release".into(),
            ..provenance.clone()
        };
        assert!(
            unsupported(&release)
                .unwrap()
                .contains("no releases are published")
        );
        assert!(remote_head(&provenance.remote, "missing").is_err());
        Ok(())
    }

    #[test]
    fn install_swaps_and_keeps_a_backup() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let exe = temp.path().join("veyveytool");
        let built = temp.path().join("built");
        std::fs::write(&exe, b"old")?;
        std::fs::write(&built, b"new")?;
        install(&built, &exe)?;
        assert_eq!(std::fs::read(&exe)?, b"new");
        assert_eq!(std::fs::read(exe.with_extension("old"))?, b"old");
        // Never "install" over a backup (what current_exe() names after another
        // instance updated the binary).
        assert!(install(&built, &exe.with_extension("old")).is_err());
        assert_eq!(std::fs::read(exe.with_extension("old"))?, b"old");
        Ok(())
    }

    #[test]
    fn changelog_sections_newer_than_the_installed_version() {
        let log = "# Changelog\n\nintro\n\n## 0.1.3 — c\n- three\n\n## 0.1.2 — b\n- two\n\n## 0.1.1 — a\n- one\n";
        assert_eq!(
            changes_since(log, "0.1.1").unwrap(),
            "## 0.1.3 — c\n- three\n\n## 0.1.2 — b\n- two"
        );
        assert_eq!(
            changes_since(log, "0.0.9").unwrap(),
            "## 0.1.3 — c\n- three"
        );
    }

    #[test]
    fn package_version_reads_the_package_table() {
        let manifest = "[workspace]\nversion = \"9\"\n[package]\nname = \"veyveytool\"\nversion = \"0.1.2\"\n[dependencies]\nx = { version = \"1\" }";
        assert_eq!(package_version(manifest).as_deref(), Some("0.1.2"));
        assert_eq!(package_version("[dependencies]\nversion = \"1\""), None);
    }

    #[test]
    fn git_failures_get_plain_explanations() {
        assert!(
            explain("git@github.com: Permission denied (publickey).")
                .unwrap()
                .contains("SSH key")
        );
        assert!(
            explain("Host key verification failed.")
                .unwrap()
                .contains("known_hosts")
        );
        assert!(
            explain("ERROR: Repository not found.")
                .unwrap()
                .contains("no access")
        );
        assert!(
            explain("ssh: Could not resolve hostname github.com")
                .unwrap()
                .contains("network")
        );
        assert!(
            explain(
                "fatal: could not read Username for 'https://github.com': terminal prompts disabled"
            )
            .unwrap()
            .contains("credential helper")
        );
        assert!(
            explain("fatal: detected dubious ownership in repository at 'C:/foo'")
                .unwrap()
                .contains("another Windows account")
        );
        assert!(explain("something else").is_none());
    }

    #[test]
    fn remove_dir_force_clears_readonly_git_packfiles() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let repo = temp.path().join("update-source");
        let pack = repo.join(".git").join("objects").join("pack");
        std::fs::create_dir_all(&pack)?;
        let idx = pack.join("pack-1234.idx");
        std::fs::write(&idx, b"packdata")?;
        let mut perms = std::fs::metadata(&idx)?.permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&idx, perms)?;

        remove_dir_force(&repo)?;
        assert!(!repo.exists());
        Ok(())
    }

    #[test]
    fn sanitize_remote_strips_embedded_credentials() {
        assert_eq!(
            sanitize_remote("https://user:ghp_secret@github.com/0xveya/veyveytool.git"),
            "https://***@github.com/0xveya/veyveytool.git"
        );
        assert_eq!(
            sanitize_remote("https://ghp_token@github.com/0xveya/veyveytool.git"),
            "https://***@github.com/0xveya/veyveytool.git"
        );
        assert_eq!(
            sanitize_remote("git@github.com:0xveya/veyveytool.git"),
            "git@github.com:0xveya/veyveytool.git"
        );
        assert_eq!(
            sanitize_remote("https://github.com/0xveya/veyveytool.git"),
            "https://github.com/0xveya/veyveytool.git"
        );
    }

    #[test]
    fn choose_cache_dir_skips_unwritable_parent_and_falls_back() -> Result<()> {
        let temp = tempfile::tempdir()?;
        // Use a regular file as a fake parent so create_dir_all / probe fails
        // reliably even when tests run as root.
        let blocked_parent = temp.path().join("not-a-dir");
        std::fs::write(&blocked_parent, b"blocker")?;
        let bad = blocked_parent.join("update-source");
        let good = temp.path().join("good").join("update-source");
        let chosen = choose_cache_dir_from(&[bad, good.clone()])?;
        assert_eq!(chosen, good);
        Ok(())
    }

    #[test]
    fn diagnostics_report_includes_context_and_redacts_tokens() {
        let p = Provenance {
            kind: "source".into(),
            version: "0.2.29".into(),
            commit: "abcdef1234567890".into(),
            dirty: false,
            remote: "https://ghp_supersecret@github.com/0xveya/veyveytool.git".into(),
            branch: "master".into(),
            source: PathBuf::new(),
        };
        let report = diagnostics(&p, "Fetching", None, "Access is denied (os error 5)");
        assert!(report.contains("0.2.29"));
        assert!(report.contains("abcdef1"));
        assert!(report.contains("failed step: Fetching"));
        assert!(report.contains("Access is denied (os error 5)"));
        assert!(report.contains("https://***@github.com/0xveya/veyveytool.git"));
        assert!(!report.contains("ghp_supersecret"));
    }

    #[test]
    fn self_test_creates_and_removes_dirs_cleanly() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let exe = temp.path().join("veyveytool");
        std::fs::write(&exe, b"real-binary")?;
        let dir_msg = test_dir_lifecycle(temp.path(), "unit")?;
        assert!(dir_msg.contains("read-only cleanup OK"));
        let swap_msg = test_install_swap(temp.path())?;
        assert!(swap_msg.contains("cleanup OK"));
        // Real binary untouched and no stray `.vt-selftest-*` files left behind.
        assert_eq!(std::fs::read(&exe)?, b"real-binary");
        let leftovers: Vec<_> = std::fs::read_dir(temp.path())?
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains("selftest"))
            .collect();
        assert!(leftovers.is_empty(), "leftovers: {leftovers:?}");
        Ok(())
    }
}
