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

/// The first options for curl: none of the user's own, which could follow
/// redirects or write logs, and no way from `https://` to something weaker.
pub(crate) fn curl_basics(url: &str) -> &'static [&'static str] {
    if url.starts_with("https://") {
        &["--disable", "--proto", "=https", "--proto-redir", "=https"]
    } else {
        &[
            "--disable",
            "--proto",
            "=http,https",
            "--proto-redir",
            "=http,https",
        ]
    }
}

/// An empty file in `folder` to download to, removed when dropped.
pub(crate) fn download_file(folder: &Path) -> Result<tempfile::TempPath> {
    let (prefix, suffix) = crate::DOWNLOAD;
    let mut builder = tempfile::Builder::new();
    let file = builder.prefix(prefix).suffix(suffix).tempfile_in(folder);
    let file = file.with_context(|| format!("Can't write to {}", folder.display()))?;
    Ok(file.into_temp_path())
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

/// Lets one update or setup of this user at a time swap a binary.
pub(crate) fn install_lock() -> Result<std::fs::File> {
    let folder = dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("veyveytool");
    std::fs::create_dir_all(&folder).with_context(|| format!("Create {}", folder.display()))?;
    let file = std::fs::File::create(folder.join("install.lock"))?;
    file.lock().context("Wait for another update to finish")?;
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
/// falls back through the cache and data directories if an earlier location
/// isn't writable by the current user. `VEYVEYTOOL_UPDATE_DIR` goes before them;
/// the clone gets a folder of its own in it, so nothing else there is touched.
pub(crate) fn cache_dir_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(custom) = std::env::var_os("VEYVEYTOOL_UPDATE_DIR")
        && !custom.is_empty()
    {
        candidates.push(PathBuf::from(custom).join("veyveytool-update-source"));
    }
    for base in [dirs::data_local_dir(), dirs::cache_dir(), dirs::data_dir()]
        .into_iter()
        .flatten()
    {
        candidates.push(base.join("veyveytool").join("update-source"));
    }
    // Elsewhere it's shared by all users, who could prepare that folder.
    if cfg!(windows) {
        candidates.push(std::env::temp_dir().join("veyveytool-update-source"));
    }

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
/// either absent, writable, or replaceable by a writable sibling. Deletes
/// nothing.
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
        // Administrator run on Windows): use a fresh sibling inside the writable
        // parent.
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
            "{}: existing folder is not writable",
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

/// Prefix of the build folders.
const BUILD: &str = "vt-update-";

/// Marks a build folder; whoever builds in it holds the lock on this file.
const IN_USE: &str = ".in-use";

/// A build folder only this user can enter, removed when dropped (also on
/// failure), so an update leaves nothing behind but the installed binary.
pub(crate) struct TempTarget {
    /// `None` once removed.
    in_use: Option<std::fs::File>,
    folder: tempfile::TempDir,
}

impl TempTarget {
    /// Windows' temporary folder belongs to the user and has a short path,
    /// which deep builds need. Elsewhere all users share it, so builds go to
    /// the user's cache.
    pub(crate) fn new(cache_parent: Option<&Path>) -> Result<Self> {
        let temp = cfg!(windows).then(std::env::temp_dir);
        let own = [
            cache_parent.map(|parent| parent.join("build-tmp")),
            dirs::cache_dir().map(|dir| dir.join("veyveytool").join("build-tmp")),
            dirs::data_local_dir().map(|dir| dir.join("veyveytool").join("build-tmp")),
        ];
        Self::in_first(temp.into_iter().chain(own.into_iter().flatten()))
    }

    pub(crate) fn in_first(roots: impl Iterator<Item = PathBuf>) -> Result<Self> {
        let mut errors = Vec::new();
        for root in roots {
            match ensure_writable_dir(&root).and_then(|()| Self::create(&root)) {
                Ok(target) => return Ok(target),
                Err(err) => errors.push(format!("{}: {err:#}", root.display())),
            }
        }
        bail!(
            "Couldn't find a writable temporary build folder ({})",
            errors.join("; ")
        )
    }

    fn create(root: &Path) -> Result<Self> {
        remove_abandoned(root);
        let folder = tempfile::Builder::new().prefix(BUILD).tempdir_in(root)?;
        let in_use = std::fs::File::create(folder.path().join(IN_USE))?;
        in_use.lock().context("Lock the build folder")?;
        Ok(Self {
            in_use: Some(in_use),
            folder,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        self.folder.path()
    }
}

impl Drop for TempTarget {
    fn drop(&mut self) {
        // Windows doesn't delete an open file.
        self.in_use = None;
        let _ = remove_dir_force(self.folder.path());
    }
}

/// Removes the folders of builds that a crash or power loss ended: nobody
/// holds their lock.
fn remove_abandoned(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry.file_name().to_string_lossy().starts_with(BUILD);
        let marker = std::fs::File::open(entry.path().join(IN_USE));
        if ours && marker.is_ok_and(|marker| marker.try_lock().is_ok()) {
            let _ = remove_dir_force(&entry.path());
        }
    }
}
