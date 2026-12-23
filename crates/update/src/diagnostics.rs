//! Shareable troubleshooting diagnostics and non-destructive updater self-test.
use crate::binary::probe_binary_source;
use crate::build::incremental_target;
use crate::config::{UpdateConfig, UpdateMode};
use crate::fs::{
    TempTarget, cache_dir, cache_dir_candidates, probe_dir_writable, quiet_command,
    remove_dir_force, retry_io, sync_file,
};
use crate::git::{git, remote_head, sanitize_remote};
use crate::{Provenance, SelfTestCheck, SelfTestReport, release, unsupported};
use anyhow::{Context, Result, ensure};
use std::path::Path;
use std::process::Stdio;

pub(crate) fn tool_version(program: &str, args: &[&str]) -> String {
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

pub(crate) fn dir_status(path: &Path) -> String {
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
    diagnostics_with_config(
        provenance,
        &UpdateConfig::default(),
        step,
        executable,
        error,
    )
}

/// [`diagnostics`] with the active [`UpdateConfig`] included.
pub fn diagnostics_with_config(
    provenance: &Provenance,
    config: &UpdateConfig,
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
    let _ = writeln!(out, "mode: {}", config.mode.as_str());
    let _ = writeln!(out, "auto_update: {}", config.auto_update);
    if let Some(repo) = config.normalized_repo_dir() {
        let _ = writeln!(
            out,
            "configured repo_dir: {} [{}] (incremental builds)",
            repo.display(),
            dir_status(&repo)
        );
    }
    if let Some(bin) = config.normalized_binary_path() {
        let _ = writeln!(out, "configured binary_path: {}", sanitize_remote(&bin));
    }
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

/// Exercise a directory with create/write/read-only-file/remove (like a git
/// clone and cleanup on Windows), leaving nothing behind.
pub(crate) fn test_dir_lifecycle(parent: &Path, label: &str) -> Result<String> {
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
pub(crate) fn test_install_swap(install_dir: &Path) -> Result<String> {
    let pid = std::process::id();
    let staged = install_dir.join(format!(".vt-selftest-{pid}.new"));
    let active = install_dir.join(format!(".vt-selftest-{pid}.bin"));
    let backup = install_dir.join(format!(".vt-selftest-{pid}.old"));
    let _ = std::fs::remove_file(&staged);
    let _ = std::fs::remove_file(&active);
    let _ = std::fs::remove_file(&backup);

    let run = || -> Result<()> {
        std::fs::write(&active, b"old").context("write active probe")?;
        std::fs::write(&staged, b"new").context("write staged probe")?;
        sync_file(&staged).context("flush staged probe")?;
        retry_io(|| std::fs::rename(&active, &backup)).context("rename active to backup")?;
        retry_io(|| std::fs::rename(&staged, &active)).context("rename staged to active")?;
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

/// Non-destructive end-to-end updater test with default config.
pub fn self_test(provenance: &Provenance, executable: Option<&Path>) -> SelfTestReport {
    self_test_with_config(provenance, &UpdateConfig::default(), executable)
}

/// Non-destructive end-to-end updater test respecting [`UpdateConfig`]:
/// - In `Source` mode: tests the configured repo dir (or auto cache dir),
///   incremental `<repo>/target` (or temp build dir), install swap permissions,
///   `git`, `cargo`, and remote reachability.
/// - In `Binary` mode: verifies the configured binary source is readable or
///   reachable and tests install swap permissions.
pub fn self_test_with_config(
    provenance: &Provenance,
    config: &UpdateConfig,
    executable: Option<&Path>,
) -> SelfTestReport {
    let mut checks = match config.mode {
        UpdateMode::Binary => vec![check("Binary source", binary_source(config))],
        UpdateMode::Source => source_folder_checks(config, executable),
        UpdateMode::Release => vec![check("Releases", release::probe(provenance))],
    };
    // Never touches the real executable.
    if let Some(exe) = executable {
        checks.push(check("Install folder permissions", install_folder(exe)));
    }
    if config.mode == UpdateMode::Source {
        checks.push(tool_check("Git", "git"));
        checks.push(tool_check("Cargo", "cargo"));
        checks.push(check("Remote access", remote_access(provenance)));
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
    let diagnostics = diagnostics_with_config(
        provenance,
        config,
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

fn check(name: &str, result: Result<String>) -> SelfTestCheck {
    let (ok, detail) = match result {
        Ok(detail) => (true, detail),
        Err(err) => (false, format!("{err:#}")),
    };
    SelfTestCheck {
        name: name.into(),
        ok,
        detail,
    }
}

fn binary_source(config: &UpdateConfig) -> Result<String> {
    let source = config
        .normalized_binary_path()
        .context("No binary file, folder, or URL configured")?;
    probe_binary_source(&source)
}

fn install_folder(executable: &Path) -> Result<String> {
    let dir = executable
        .parent()
        .with_context(|| format!("{} has no parent folder", executable.display()))?;
    test_install_swap(dir)
}

/// Where a source build checks out and compiles: the configured folder, or
/// the cache and a temporary folder.
fn source_folder_checks(config: &UpdateConfig, executable: Option<&Path>) -> Vec<SelfTestCheck> {
    if let Some(repo) = config.normalized_repo_dir() {
        return vec![
            check("Configured repo folder", repo_folder(&repo)),
            check(
                "Incremental build folder",
                incremental_folder(&repo, executable),
            ),
        ];
    }
    let cache_parent = cache_dir().and_then(|dir| {
        let parent = dir.parent().map(Path::to_path_buf);
        parent.with_context(|| format!("{} has no parent directory", dir.display()))
    });
    let temp_parent = cache_parent.as_ref().ok().cloned();
    let checkout = cache_parent.and_then(|parent| test_dir_lifecycle(&parent, "cache"));
    vec![
        check("Update checkout folder", checkout),
        check(
            "Temp build folder",
            temp_build_folder(temp_parent.as_deref()),
        ),
    ]
}

/// Never deletes or changes the checkout.
fn repo_folder(repo: &Path) -> Result<String> {
    if !repo.exists() {
        let parent = repo
            .parent()
            .with_context(|| format!("{} has no parent directory", repo.display()))?;
        test_dir_lifecycle(parent, "repo")?;
        return Ok(format!(
            "{} (parent writable, will clone on update)",
            repo.display()
        ));
    }
    probe_dir_writable(repo)?;
    let note = if repo.join(".git").is_dir() {
        let dirty = git(Some(repo), &["status", "--porcelain"])
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        ensure!(
            !dirty,
            "{} has uncommitted changes (commit/stash or pick a dedicated folder)",
            repo.display()
        );
        "git checkout clean & writable"
    } else {
        "writable"
    };
    Ok(format!("{} ({note})", repo.display()))
}

/// Probe the same cache as the build without creating it during a test.
fn incremental_folder(repo: &Path, executable: Option<&Path>) -> Result<String> {
    let target = incremental_target(repo, executable)?;
    let parent = target
        .ancestors()
        .find(|p| p.exists())
        .with_context(|| format!("No existing parent for {}", target.display()))?;
    test_dir_lifecycle(parent, "inc-target")?;
    Ok(format!("{} (incremental cache writable)", target.display()))
}

fn temp_build_folder(cache_parent: Option<&Path>) -> Result<String> {
    let target = TempTarget::new("selftest", cache_parent)?;
    let path = target.0.clone();
    let used = test_dir_lifecycle(&path, "build");
    drop(target);
    used?;
    ensure!(
        !path.exists(),
        "{} was not removed on cleanup",
        path.display()
    );
    Ok(format!("{} (created and removed OK)", path.display()))
}

fn tool_check(name: &str, program: &str) -> SelfTestCheck {
    let version = tool_version(program, &["--version"]);
    SelfTestCheck {
        name: name.into(),
        ok: version
            .strip_prefix(program)
            .is_some_and(|rest| rest.starts_with(' ')),
        detail: version,
    }
}

/// Skipped, not failed, for a build that cannot update from git.
fn remote_access(provenance: &Provenance) -> Result<String> {
    if let Some(reason) = unsupported(provenance) {
        return Ok(format!("skipped ({reason})"));
    }
    let commit = remote_head(&provenance.remote, &provenance.branch)?;
    Ok(format!(
        "{} ({})",
        sanitize_remote(&provenance.remote),
        commit.get(..7).unwrap_or(&commit)
    ))
}
