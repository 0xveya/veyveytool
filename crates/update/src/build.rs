//! Source update checking, Cargo/mise builds, changelog parsing, and atomic binary swap.
use crate::binary::{PROGRAM, check_binary, update_binary};
use crate::config::{UpdateConfig, UpdateMode};
use crate::fs::{
    TempTarget, cache_dir, download_file, ensure_writable_dir, probe_dir_writable, quiet_command,
    retry_io, sync_file,
};
use crate::git::{explain, git, is_ancestor, non_interactive, remote_head, sync_clone};
use crate::lock::{self, InstallLock, lock_folder};
use crate::{Change, Provenance, Status, Step, release, unsupported};
use anyhow::{Context, Result, bail, ensure};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Compares the build with the remote branch. `history` also fetches the cache
/// clone to list the commits in between (slower; skip it for a quick probe).
pub fn check(provenance: &Provenance, history: bool) -> Result<Status> {
    check_with_config(provenance, &UpdateConfig::default(), None, history)
}

/// Check for updates using the user's [`UpdateConfig`] (source repo dir or binary mode).
pub fn check_with_config(
    provenance: &Provenance,
    config: &UpdateConfig,
    executable: Option<&Path>,
    history: bool,
) -> Result<Status> {
    match config.mode {
        UpdateMode::Binary => {
            let source = config
                .normalized_binary_path()
                .context("Set a binary file, folder, or URL in Settings → Updates")?;
            check_binary(&source, executable)
        }
        UpdateMode::Release => release::check(provenance),
        UpdateMode::Source => match config.normalized_repo_dir() {
            Some(repo) => check_with_opts(provenance, history, &repo, false),
            None => check_with_opts(provenance, history, &cache_dir()?, true),
        },
    }
}

#[cfg(test)]
pub(crate) fn check_with(provenance: &Provenance, history: bool, dir: &Path) -> Result<Status> {
    check_with_opts(provenance, history, dir, true)
}

fn check_with_opts(
    provenance: &Provenance,
    history: bool,
    dir: &Path,
    allow_reclone: bool,
) -> Result<Status> {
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
    let _lock = lock::checkout(dir)?;
    let fetched = sync_clone(dir, &provenance.remote, &provenance.branch, allow_reclone)?;
    if !is_ancestor(dir, &provenance.commit, &fetched)? {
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
    update_with_config(
        provenance,
        &UpdateConfig::default(),
        commit,
        executable,
        progress,
    )
}

/// Cargo unlinks the release binary before linking. Keep a separate, reusable
/// target when updating an app running from this checkout's release directory.
pub(crate) fn incremental_target(repo: &Path, executable: Option<&Path>) -> Result<PathBuf> {
    let target = repo.join("target");
    let Some(install) = executable.and_then(Path::parent) else {
        return Ok(target);
    };
    let release = target.join("release");
    if release.try_exists()? && release.canonicalize()? == install.canonicalize()? {
        let isolated = target.join("update");
        let output = isolated.join("release");
        ensure!(
            !output.try_exists()? || output.canonicalize()? != release.canonicalize()?,
            "Update output {} points to the running app's folder",
            output.display()
        );
        return Ok(isolated);
    }
    Ok(target)
}

/// Apply an update according to [`UpdateConfig`]:
/// - In `Source` mode with `repo_dir` set, builds in a worktree of it inside
///   `<repo_dir>/target`, which stays across updates so Cargo compiles
///   incrementally. The checkout itself isn't changed.
/// - In `Source` mode with `repo_dir` unset, builds in a clean managed cache
///   clone and removes the temporary target directory afterwards.
/// - In `Binary` mode, copies/downloads from `binary_path` and swaps it in.
/// - In `Release` mode, downloads the release whose tag is `commit`.
pub fn update_with_config(
    provenance: &Provenance,
    config: &UpdateConfig,
    commit: &str,
    executable: &Path,
    progress: &mut dyn FnMut(Step),
) -> Result<PathBuf> {
    Ok(
        update_if_changed(provenance, config, commit, executable, progress)?
            .unwrap_or_else(|| executable.to_owned()),
    )
}

/// Like [`update_with_config`], but returns `None` if a binary URL served the
/// already installed file. Only restart after a swap.
pub fn update_if_changed(
    provenance: &Provenance,
    config: &UpdateConfig,
    commit: &str,
    executable: &Path,
    progress: &mut dyn FnMut(Step),
) -> Result<Option<PathBuf>> {
    ensure!(
        !is_packaged(executable),
        "Your package manager installed this veyveytool, so update it there"
    );
    match config.mode {
        UpdateMode::Binary => {
            let source = config
                .normalized_binary_path()
                .context("Set a binary file, folder, or URL in Settings → Updates")?;
            return update_binary(&source, executable, PROGRAM, progress);
        }
        UpdateMode::Release => {
            release::update(provenance, commit, executable, progress)?;
            return Ok(Some(executable.to_owned()));
        }
        UpdateMode::Source => {}
    }
    if let Some(reason) = unsupported(provenance) {
        bail!("{reason}");
    }
    ensure!(
        commit.len() >= 7 && commit.chars().all(|c| c.is_ascii_hexdigit()),
        "Not a commit id: {commit}"
    );
    // Held for the whole build: what another update installs meanwhile would be
    // replaced by what this one started from.
    let installation = InstallLock::take(&lock_folder(), executable)?;
    progress(Step::Fetching);
    let custom_repo = config.normalized_repo_dir();
    let incremental = custom_repo.is_some();
    let dir = match custom_repo {
        Some(path) => path,
        None => cache_dir()?,
    };
    let _lock = lock::checkout(&dir)?;
    let fetched = sync_clone(&dir, &provenance.remote, &provenance.branch, !incremental)?;
    // Only commits on the branch, newer than this build, are installed.
    ensure!(
        is_ancestor(&dir, commit, &fetched)?,
        "{commit} is not on {}",
        provenance.branch
    );
    ensure!(
        is_ancestor(&dir, &provenance.commit, commit)?,
        "{commit} is not newer than this build"
    );
    let source = if incremental {
        worktree(&dir, commit)?
    } else {
        git(Some(&dir), &["checkout", "--quiet", "--detach", commit])?;
        dir.clone()
    };
    preflight(&source, executable)?;
    fetch_dependencies(&source, progress)?;
    if incremental {
        let target_dir = incremental_target(&dir, Some(executable))?;
        ensure_writable_dir(&target_dir)?;
        let built = build(&source, &target_dir, provenance, progress)?;
        progress(Step::Installing);
        install(&built, executable, &installation)?;
    } else {
        // Managed cache mode: compile in a temporary folder removed afterwards.
        let target = TempTarget::new(dir.parent())?;
        let built = build(&source, target.path(), provenance, progress)?;
        progress(Step::Installing);
        install(&built, executable, &installation)?;
        drop(target);
    }
    Ok(Some(executable.to_owned()))
}

/// Whether a package manager put the executable there.
fn is_packaged(executable: &Path) -> bool {
    let system = executable.starts_with("/usr") && !executable.starts_with("/usr/local");
    system || executable.starts_with("/nix")
}

/// `commit` checked out for building inside the `target` folder of the user's
/// own checkout, whose branch and changes stay as they are. It is kept, so the
/// next build only compiles what changed.
pub(crate) fn worktree(repo: &Path, commit: &str) -> Result<PathBuf> {
    let source = repo.join("target").join("update-source");
    if source.join(".git").is_file() {
        let update = ["checkout", "--quiet", "--force", "--detach", commit];
        git(Some(&source), &update)?;
        return Ok(source);
    }
    ensure_writable_dir(&repo.join("target"))?;
    git(Some(repo), &["worktree", "prune"])?;
    let path = source.to_str().context("The folder's path is not UTF-8")?;
    git(
        Some(repo),
        &["worktree", "add", "--quiet", "--detach", "--", path, commit],
    )?;
    Ok(source)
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
pub(crate) fn preflight(dir: &Path, executable: &Path) -> Result<()> {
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
    command.current_dir(dir).stdin(Stdio::null());
    non_interactive(&mut command, Some(dir));
    command
}

/// `cargo fetch --locked`: downloads crates
/// first, so access problems are explained before a long build starts.
pub(crate) fn fetch_dependencies(dir: &Path, progress: &mut dyn FnMut(Step)) -> Result<()> {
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
            Some(help) => bail!("Fetching dependencies failed: {help}\n{}", tail.join("\n")),
            None => bail!("Fetching dependencies failed:\n{}", tail.join("\n")),
        }
    }
    Ok(())
}

/// `cargo build --release --locked`, through mise when the checkout uses it.
pub(crate) fn build(
    dir: &Path,
    target: &Path,
    provenance: &Provenance,
    progress: &mut dyn FnMut(Step),
) -> Result<PathBuf> {
    let mut command = cargo(dir);
    // A checkout can have another `origin`, which the new build must not take
    // its updates from.
    command
        .env("VEYVEYTOOL_UPDATE_REMOTE", &provenance.remote)
        .env("VEYVEYTOOL_UPDATE_BRANCH", &provenance.branch);
    let target = std::path::absolute(target)?;
    // The output directory is ours, so a stray CARGO_TARGET_DIR can't make us
    // install an older artifact.
    let total = crate_count(dir);
    let mut compiled = 0;
    command
        .args(["build", "--release", "--locked", "--target-dir"])
        .arg(&target)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    // Whatever was built before must not pass for this build's output.
    let name = if cfg!(windows) {
        "veyveytool.exe"
    } else {
        "veyveytool"
    };
    let built = target.join("release").join(name);
    if let Err(error) = std::fs::remove_file(&built)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        return Err(error).with_context(|| format!("Remove previous build {}", built.display()));
    }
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

/// Where `executable`'s previous version goes: its name, without `.exe`, and
/// `.old`. Names like `veyveytool-0.5.3-linux-x86_64` keep all their dots.
pub(crate) fn backup_of(executable: &Path) -> PathBuf {
    let whole = if executable.extension().is_some_and(|e| e == "exe") {
        executable.with_extension("")
    } else {
        executable.to_owned()
    };
    whole.with_added_extension("old")
}

/// Copies `built` next to `executable`, then swaps it in, keeping `<name>.old`,
/// which it returns if there was a previous version. The lock is that of this
/// installation.
pub fn install(built: &Path, executable: &Path, _: &InstallLock) -> Result<Option<PathBuf>> {
    let mut backup = backup_of(executable);
    ensure!(
        executable.extension().is_none_or(|e| e != "old"),
        "{} is a backup (another instance updated it?); restart veyveytool first",
        executable.display()
    );
    let folder = executable.parent().context("The binary has no folder")?;
    let staged = download_file(folder)?;
    retry_io(|| std::fs::copy(built, &staged))
        .with_context(|| format!("Copy the new build to {}", staged.display()))?;
    sync_file(&staged).with_context(|| format!("Flush staged build {}", staged.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
    }
    let replaces = executable.symlink_metadata().is_ok();
    if replaces {
        // A running executable can be renamed (Unix and Windows), not
        // overwritten on Windows. An older backup that is still running
        // (Windows won't delete it) gets left alone under its name.
        if backup.exists() && std::fs::remove_file(&backup).is_err() {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            backup.set_extension(format!("old-{stamp}"));
        }
        retry_io(|| std::fs::rename(executable, &backup))
            .with_context(|| format!("Move the current binary to {}", backup.display()))?;
    }
    if let Err(error) = retry_io(|| std::fs::rename(&staged, executable)) {
        let failed = format!("Install {}", executable.display());
        // Put the old one back so the install keeps working.
        if replaces && std::fs::rename(&backup, executable).is_err() {
            let kept = format!("{failed}. The previous version is now {}", backup.display());
            return Err(error).context(kept);
        }
        return Err(error).context(failed);
    }
    Ok(replaces.then_some(backup))
}
