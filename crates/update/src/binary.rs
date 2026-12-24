//! Binary-mode updates: check and atomically install from a local file,
//! a folder containing `veyveytool[.exe]`, or a direct HTTP(S) download URL.
use crate::build::install;
use crate::config::is_url;
use crate::fs::{
    GIVE_UP_WHEN_QUIET, curl_basics, download_file, probe_dir_writable, quiet_command, retry_io,
};
use crate::git::{redact, sanitize_remote};
use crate::lock::{InstallLock, lock_folder};
use crate::{Status, Step};
use anyhow::{Context, Result, bail, ensure};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

pub(crate) fn binary_filename() -> &'static str {
    if cfg!(windows) {
        "veyveytool.exe"
    } else {
        "veyveytool"
    }
}

/// Resolve a local binary source: either an explicit file path, or a directory
/// containing `veyveytool[.exe]`.
pub(crate) fn resolve_local_binary(raw: &str) -> Result<PathBuf> {
    let path = PathBuf::from(raw);
    if path.is_dir() {
        let primary = path.join(binary_filename());
        if primary.is_file() {
            return Ok(primary);
        }
        let fallback = path.join("veyveytool");
        if fallback.is_file() {
            return Ok(fallback);
        }
        bail!("No {} found inside {}", binary_filename(), path.display());
    }
    ensure!(
        path.is_file(),
        "Binary source does not exist or is not a file: {}",
        path.display()
    );
    Ok(path)
}

/// True when two files have identical size and byte contents.
pub(crate) fn files_identical(a: &Path, b: &Path) -> Result<bool> {
    let meta_a = std::fs::metadata(a)?;
    let meta_b = std::fs::metadata(b)?;
    if meta_a.len() != meta_b.len() {
        return Ok(false);
    }
    let mut fa = std::fs::File::open(a)?;
    let mut fb = std::fs::File::open(b)?;
    let mut buf_a = [0u8; 64 * 1024];
    let mut buf_b = [0u8; 64 * 1024];
    loop {
        let na = fa.read(&mut buf_a)?;
        if na == 0 {
            return Ok(true);
        }
        fb.read_exact(&mut buf_b[..na])?;
        if buf_a[..na] != buf_b[..na] {
            return Ok(false);
        }
    }
}

/// What a veyveytool answers to `--version`, before the number.
pub(crate) const PROGRAM: &str = "veyveytool";

/// Makes sure that `file` is all of a `program` that starts here, before it
/// replaces the one that does. `source` is where it came from.
pub(crate) fn check_starts(file: &Path, source: &str, program: &str) -> Result<()> {
    const LONGEST: Duration = Duration::from_secs(20);
    ensure!(is_program(file)?, "{source} is no program for this system");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))?;
    }
    let mut command = quiet_command(file);
    command.arg("--version");
    let (status, answer) = ask(command, source, LONGEST)?;
    ensure!(status.success(), "{source} doesn't start ({status})");
    ensure!(
        answer.split(' ').next() == Some(program),
        "{source} is another program than {program}"
    );
    Ok(())
}

/// How `command` ends and the first line it says, in no more time than
/// `longest`. Something it started may run on and keep its output open.
pub(crate) fn ask(
    mut command: Command,
    source: &str,
    longest: Duration,
) -> Result<(ExitStatus, String)> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child =
        retry_io(|| command.spawn()).with_context(|| format!("{source} doesn't start"))?;
    let started = Instant::now();
    let output = child.stdout.take().context("No output")?;
    let (send, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let read = BufReader::new(output.take(1000)).read_line(&mut line);
        // Nobody waits for it any more when it took too long.
        let _ = send.send(read.map(|_| line));
    });
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > longest {
            child.kill()?;
            child.wait()?;
            bail!("{source} doesn't tell its version");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let answer = answer
        .recv_timeout(longest.saturating_sub(started.elapsed()))
        .with_context(|| format!("{source} doesn't tell its version"))??;
    Ok((status, answer))
}

/// Whether a file starts like a program of this system does, unlike an error
/// page or an archive.
pub(crate) fn is_program(file: &Path) -> Result<bool> {
    let magic: &[u8] = if cfg!(windows) { b"MZ" } else { b"\x7fELF" };
    let mut start = Vec::new();
    let file = std::fs::File::open(file)?;
    file.take(magic.len() as u64).read_to_end(&mut start)?;
    Ok(start == magic)
}

/// Check whether a configured binary source has an installable update.
pub(crate) fn check_binary(source: &str, executable: Option<&Path>) -> Result<Status> {
    if is_url(source) {
        let out = quiet_command("curl")
            .args(curl_basics(source))
            .args([
                "-fsIL",
                "--connect-timeout",
                "10",
                "--max-time",
                "20",
                "--",
                source,
            ])
            .stdin(Stdio::null())
            .output();
        match out {
            Ok(output) if output.status.success() => {
                let headers = String::from_utf8_lossy(&output.stdout);
                let size_note = headers
                    .lines()
                    .rev()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<u64>().ok())
                            .flatten()
                    })
                    .map(|bytes| format!("{:.1} MB · ", bytes as f64 / (1024.0 * 1024.0)))
                    .unwrap_or_default();
                return Ok(Status::Available {
                    commit: "binary".into(),
                    changes: Vec::new(),
                    version: Some(format!("{size_note}{}", sanitize_remote(source))),
                    changelog: None,
                });
            }
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                bail!(
                    "Couldn't reach binary URL {}: {}",
                    sanitize_remote(source),
                    redact(stderr.trim())
                );
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                bail!("curl isn't installed (or not on PATH) to download binary URLs")
            }
            Err(err) => return Err(err).context("Run curl"),
        }
    }

    let file = resolve_local_binary(source)?;
    if let Some(exe) = executable
        && exe.is_file()
        && files_identical(&file, exe)?
    {
        return Ok(Status::UpToDate);
    }
    let bytes = std::fs::metadata(&file)?.len();
    let label = if bytes >= 1024 * 1024 {
        format!(
            "{:.1} MB · {}",
            bytes as f64 / (1024.0 * 1024.0),
            file.display()
        )
    } else {
        format!("{bytes} B · {}", file.display())
    };
    Ok(Status::Available {
        commit: "binary".into(),
        changes: Vec::new(),
        version: Some(label),
        changelog: None,
    })
}

/// Download (if URL) or copy (if local file/folder) and atomically swap into
/// `executable`, if it is a `program`, which is [`PROGRAM`] outside of tests.
pub(crate) fn update_binary(
    source: &str,
    executable: &Path,
    program: &str,
    progress: &mut dyn FnMut(Step),
) -> Result<Option<PathBuf>> {
    if let Some(install_dir) = executable.parent() {
        probe_dir_writable(install_dir).with_context(|| {
            format!(
                "Can't replace {} because {} isn't writable. Move veyveytool to a folder you own (not Program Files), then update again",
                executable.display(),
                install_dir.display()
            )
        })?;
    }

    let lock = InstallLock::take(&lock_folder(), executable)?;
    if is_url(source) {
        progress(Step::Fetching);
        let parent = executable
            .parent()
            .context("Running executable has no parent directory")?;
        let download = download_file(parent)?;
        let out = quiet_command("curl")
            .args(curl_basics(source))
            .args(["-fSL", "--connect-timeout", "15"])
            .args(GIVE_UP_WHEN_QUIET)
            .arg("--output")
            .arg(&download)
            .args(["--", source])
            .stdin(Stdio::null())
            .output();
        match out {
            Ok(output) if output.status.success() => {}
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                bail!(
                    "Download failed from {}: {}",
                    sanitize_remote(source),
                    redact(stderr.trim())
                );
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                bail!("curl isn't installed (or not on PATH) to download binary URLs")
            }
            Err(err) => return Err(err).context("Run curl"),
        }
        // A successful HTTP HEAD only confirms availability. Avoid swapping
        // and restarting again on every launch for an unchanged download.
        if files_identical(&download, executable)? {
            return Ok(None);
        }
        check_starts(&download, &sanitize_remote(source), program)?;
        progress(Step::Installing);
        install(&download, executable, &lock)?;
        return Ok(Some(executable.to_owned()));
    }

    progress(Step::Fetching);
    let file = resolve_local_binary(source)?;
    if let (Ok(src_canon), Ok(dst_canon)) = (
        std::fs::canonicalize(&file),
        std::fs::canonicalize(executable),
    ) {
        ensure!(
            src_canon != dst_canon,
            "Binary source {} is the same file as the running executable",
            file.display()
        );
    }
    // A copy, as the file may still be being written.
    let folder = executable.parent().context("The binary has no folder")?;
    let copy = download_file(folder)?;
    std::fs::copy(&file, &copy).with_context(|| format!("Copy {}", file.display()))?;
    check_starts(&copy, &file.display().to_string(), program)?;
    progress(Step::Installing);
    install(&copy, executable, &lock)?;
    Ok(Some(executable.to_owned()))
}

/// Non-destructive check of a binary source for `self_test`.
pub(crate) fn probe_binary_source(source: &str) -> Result<String> {
    if is_url(source) {
        let out = quiet_command("curl")
            .args(curl_basics(source))
            .args([
                "-fsIL",
                "--connect-timeout",
                "10",
                "--max-time",
                "15",
                "--",
                source,
            ])
            .stdin(Stdio::null())
            .output();
        match out {
            Ok(output) if output.status.success() => {
                Ok(format!("{} (reachable)", sanitize_remote(source)))
            }
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                bail!("{}: {}", sanitize_remote(source), redact(stderr.trim()))
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                bail!("curl not found on PATH")
            }
            Err(err) => Err(err).context("Run curl"),
        }
    } else {
        let file = resolve_local_binary(source)?;
        let bytes = std::fs::metadata(&file)?.len();
        Ok(format!("{} ({bytes} B, readable)", file.display()))
    }
}
