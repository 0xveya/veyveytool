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
    let mut command = quiet_command("git");
    if let Some(dir) = dir {
        command.arg("-C").arg(dir);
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
    } else if s.contains("no default toolchain") || s.contains("rustup could not choose a version")
    {
        "rustup has no default Rust toolchain. Run `rustup default stable`, then update again"
    } else {
        return None;
    })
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

/// The clone updates are checked against and built in.
pub fn cache_dir() -> Result<PathBuf> {
    Ok(dirs::data_dir()
        .context("Find the data directory")?
        .join("veyveytool")
        .join("update-source"))
}

/// Clones or fetches `remote` into `dir` and returns the fetched branch head.
fn sync_clone(dir: &Path, remote: &str, branch: &str) -> Result<String> {
    if dir.join(".git").is_dir() {
        let updated = git(Some(dir), &["remote", "set-url", "--", "origin", remote])
            .and_then(|_| git(Some(dir), &["fetch", "--quiet", "origin", branch]));
        if let Err(error) = updated {
            // Network and access problems are reported as they are; anything
            // else means the update's own clone is damaged (an interrupted
            // fetch, a half-deleted folder): clone it again once.
            if explain(&format!("{error:#}")).is_some() {
                return Err(error);
            }
            std::fs::remove_dir_all(dir)
                .with_context(|| format!("Remove the damaged update clone {}", dir.display()))?;
            return sync_clone(dir, remote, branch);
        }
    } else {
        if let Some(parent) = dir.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let dir_text = dir.to_str().context("Update directory path is not UTF-8")?;
        git(
            None,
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
    fn new(commit: &str) -> Result<Self> {
        let temp = std::env::temp_dir();
        // Builds an earlier update left after a crash or power loss (only one
        // update runs at a time: the caller holds the update lock).
        if let Ok(entries) = std::fs::read_dir(&temp) {
            for entry in entries.flatten() {
                if entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("vt-update-")
                {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        }
        // Short, so deep build paths stay under Windows' path limits.
        let path = temp.join(format!("vt-update-{}", commit.get(..8).unwrap_or(commit)));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)
            .with_context(|| format!("Create the build folder {}", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for TempTarget {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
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
    let _ = std::fs::remove_dir_all(dir.join("target"));
    preflight(&dir)?;
    fetch_dependencies(&dir, progress)?;
    // Compile in a temporary folder that is deleted afterwards, success or not.
    let target = TempTarget::new(commit)?;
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

/// Make sure a working cargo is there before the long download and build.
fn preflight(dir: &Path) -> Result<()> {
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
        assert!(explain("something else").is_none());
    }
}
