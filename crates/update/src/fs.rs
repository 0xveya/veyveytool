//! Filesystem helpers, writable-folder probing, locking, and temporary build targets.
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;

/// A command that never opens a console window on Windows. The app is a GUI
/// program there, so every console child (git, mise, cargo and what they
/// start) would otherwise flash its own window while updating.
pub(crate) fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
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

/// Retry a file operation that Windows may briefly refuse while another
/// program (an antivirus scan of the fresh binary, a closing instance) holds
/// the file.
pub(crate) fn retry_io<T>(mut op: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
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

/// Flush a file's contents to disk. Opens with write access because Windows'
/// `FlushFileBuffers` (called by `File::sync_all`) fails with
/// `ERROR_ACCESS_DENIED` (os error 5) on a read-only `File::open` handle.
pub(crate) fn sync_file(path: &Path) -> std::io::Result<()> {
    retry_io(|| {
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)?
            .sync_all()
    })
}

/// Serializes use of the shared update clone across processes (fetch, checkout
/// and build must see one commit).
pub(crate) fn lock(dir: &Path) -> Result<std::fs::File> {
    let parent = dir.parent().context("Update directory has no parent")?;
    std::fs::create_dir_all(parent)?;
    let file = std::fs::File::create(parent.join("update.lock"))?;
    file.lock().context("Lock the update checkout")?;
    Ok(file)
}

/// Remove a directory tree even when Windows marks files inside it read-only
/// (Git marks `.git/objects/pack/*.pack` and `*.idx` read-only on Windows,
/// which makes `std::fs::remove_dir_all` fail with `Access is denied`).
pub(crate) fn remove_dir_force(dir: &Path) -> std::io::Result<()> {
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
pub(crate) fn ensure_writable_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("Create folder {}", dir.display()))?;
    probe_dir_writable(dir)
}

/// Verify the current process can create and delete a file inside `dir`.
pub(crate) fn probe_dir_writable(dir: &Path) -> Result<()> {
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
pub(crate) fn cache_dir_candidates() -> Vec<PathBuf> {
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
pub(crate) fn choose_cache_dir_from(candidates: &[PathBuf]) -> Result<PathBuf> {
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

/// A temporary build directory, removed when dropped (also on failure), so
/// an update leaves nothing behind but the installed binary.
pub(crate) struct TempTarget(pub(crate) PathBuf);

impl TempTarget {
    pub(crate) fn new(commit: &str, cache_parent: Option<&Path>) -> Result<Self> {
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
