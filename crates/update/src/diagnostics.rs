//! Shareable troubleshooting diagnostics and non-destructive updater self-test.
use crate::binary::probe_binary_source;
use crate::config::{UpdateConfig, UpdateMode};
use crate::fs::{
    TempTarget, cache_dir, cache_dir_candidates, ensure_writable_dir, probe_dir_writable,
    quiet_command, remove_dir_force, retry_io, sync_file,
};
use crate::git::{git, remote_head, sanitize_remote};
use crate::{Provenance, SelfTestCheck, SelfTestReport, unsupported};
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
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
    let mut checks = Vec::new();

    match config.mode {
        UpdateMode::Binary => {
            match config.normalized_binary_path() {
                Some(src) => match probe_binary_source(&src) {
                    Ok(detail) => checks.push(SelfTestCheck {
                        name: "Binary source".into(),
                        ok: true,
                        detail,
                    }),
                    Err(err) => checks.push(SelfTestCheck {
                        name: "Binary source".into(),
                        ok: false,
                        detail: format!("{err:#}"),
                    }),
                },
                None => checks.push(SelfTestCheck {
                    name: "Binary source".into(),
                    ok: false,
                    detail: "No binary file, folder, or URL configured".into(),
                }),
            }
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
        }
        UpdateMode::Source => {
            let mut cache_parent: Option<PathBuf> = None;

            if let Some(repo_dir) = config.normalized_repo_dir() {
                // 1. Configured repo folder (non-destructive: never deletes the checkout).
                let repo_check = if repo_dir.exists() {
                    probe_dir_writable(&repo_dir).and_then(|()| {
                        let note = if repo_dir.join(".git").is_dir() {
                            let dirty = git(Some(&repo_dir), &["status", "--porcelain"])
                                .map(|s| !s.trim().is_empty())
                                .unwrap_or(false);
                            if dirty {
                                anyhow::bail!(
                                    "{} has uncommitted changes (commit/stash or pick a dedicated folder)",
                                    repo_dir.display()
                                );
                            }
                            "git checkout clean & writable"
                        } else {
                            "writable"
                        };
                        Ok(format!("{} ({note})", repo_dir.display()))
                    })
                } else if let Some(parent) = repo_dir.parent() {
                    test_dir_lifecycle(parent, "repo").map(|_| {
                        format!(
                            "{} (parent writable, will clone on update)",
                            repo_dir.display()
                        )
                    })
                } else {
                    Err(anyhow::anyhow!(
                        "{} has no parent directory",
                        repo_dir.display()
                    ))
                };
                match repo_check {
                    Ok(detail) => checks.push(SelfTestCheck {
                        name: "Configured repo folder".into(),
                        ok: true,
                        detail,
                    }),
                    Err(err) => checks.push(SelfTestCheck {
                        name: "Configured repo folder".into(),
                        ok: false,
                        detail: format!("{err:#}"),
                    }),
                }

                // 2. Incremental build target folder (`<repo_dir>/target`).
                let target = repo_dir.join("target");
                let target_check = if target.exists() {
                    test_dir_lifecycle(&target, "inc-target")
                        .map(|_| format!("{} (incremental cache writable)", target.display()))
                } else if repo_dir.exists() {
                    test_dir_lifecycle(&repo_dir, "inc-target").map(|_| {
                        format!("{} (will persist for incremental builds)", target.display())
                    })
                } else {
                    match repo_dir.parent().map(ensure_writable_dir) {
                        Some(Ok(())) => Ok(format!(
                            "{} (will persist for incremental builds)",
                            target.display()
                        )),
                        Some(Err(err)) => Err(err),
                        None => Err(anyhow::anyhow!(
                            "No parent directory for {}",
                            target.display()
                        )),
                    }
                };
                match target_check {
                    Ok(detail) => checks.push(SelfTestCheck {
                        name: "Incremental build folder".into(),
                        ok: true,
                        detail,
                    }),
                    Err(err) => checks.push(SelfTestCheck {
                        name: "Incremental build folder".into(),
                        ok: false,
                        detail: format!("{err:#}"),
                    }),
                }
            } else {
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
