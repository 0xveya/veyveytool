//! Validation, command construction, spawning, stopping, and Proton/runner log
//! inspection for launching games.

use crate::{
    DiscoveredGame, GameLaunchOptions, LaunchGame, SteamDiscovery, SystemTools,
    steam_options::{parse_env_text, split_shell_words},
};
use anyhow::{Context, Result, bail};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::SystemTime,
};

/// A pre-launch problem detected before starting a game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchIssue {
    pub kind: IssueKind,
    pub message: String,
    /// Whether the player can choose to start anyway (without forgetting the
    /// saved option).
    pub can_continue_without: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueKind {
    MissingExecutable,
    MissingProton,
    MissingTool,
    SteamNotRunning,
    AlreadyRunning,
    ModCheck,
}

/// Optional executable/environment overrides layered on top of a game launch
/// plan (used for managed mod launches and standalone mod launchers).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchOverride {
    /// Replace the Windows executable run by Proton (or natively), while
    /// keeping `cwd` at the game directory unless `cwd` is also set.
    pub executable: Option<PathBuf>,
    /// Override the working directory (e.g. a standalone launcher's folder).
    pub cwd: Option<PathBuf>,
    /// Extra arguments placed before the user's custom arguments.
    pub extra_args: Vec<String>,
    /// Extra environment variables injected into the game process.
    pub extra_env: BTreeMap<String, String>,
    /// Extra host directories bind-mounted into Linux Proton containers
    /// (`STEAM_COMPAT_MOUNTS`) so mods outside `$HOME` remain readable.
    pub extra_mounts: Vec<PathBuf>,
    /// Force offline / no-EAC mode (always set for managed mod launches).
    pub force_offline: bool,
}

/// Ready-to-run command specification (built cleanly for tests and execution).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchCommand {
    pub game: LaunchGame,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub cwd: PathBuf,
    pub log_path: PathBuf,
    pub proton_log_path: Option<PathBuf>,
    /// Warnings that were bypassed with `ignore_missing`.
    pub skipped: Vec<String>,
}

/// Handle to a game process launched by veyveytool.
pub struct RunningLaunch {
    pub game: LaunchGame,
    pub child: Child,
    pub started_at: SystemTime,
    pub log_path: PathBuf,
    pub proton_log_path: Option<PathBuf>,
}

/// Directory for launch stdout/stderr and Proton logs (never clutters `$HOME`).
pub fn log_dir() -> PathBuf {
    veyveytool_folders::cache_dir()
        .or_else(veyveytool_folders::data_local_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("veyveytool")
        .join("launch-logs")
}

/// Check for problems before starting `game` with `options`.
pub fn validate_plan(
    game: LaunchGame,
    options: &GameLaunchOptions,
    steam: &SteamDiscovery,
    tools: &SystemTools,
    steam_running: bool,
    already_running: bool,
) -> Vec<LaunchIssue> {
    let mut issues = Vec::new();
    if already_running {
        issues.push(LaunchIssue {
            kind: IssueKind::AlreadyRunning,
            message: format!("{} is already running", game.label()),
            can_continue_without: false,
        });
    }
    let discovered = steam.games.get(&game);
    if let Some(custom_exe) = &options.executable {
        if !custom_exe.is_file() {
            issues.push(LaunchIssue {
                kind: IssueKind::MissingExecutable,
                message: format!("Saved executable is missing: {}", custom_exe.display()),
                can_continue_without: discovered.is_some(),
            });
        }
    } else if discovered.is_none() {
        issues.push(LaunchIssue {
            kind: IssueKind::MissingExecutable,
            message: format!(
                "{} was not found in Steam — choose its executable in Settings → Games",
                game.label()
            ),
            can_continue_without: false,
        });
    }
    if discovered.is_some() && !steam_running {
        issues.push(LaunchIssue {
            kind: IssueKind::SteamNotRunning,
            message: "Steam is not running (saves, controller, and Steam API need Steam)".into(),
            can_continue_without: true,
        });
    }

    #[cfg(target_os = "linux")]
    validate_linux_issues(game, options, steam, tools, &mut issues);
    #[cfg(not(target_os = "linux"))]
    let _ = tools;

    issues
}

#[cfg(target_os = "linux")]
fn validate_linux_issues(
    game: LaunchGame,
    options: &GameLaunchOptions,
    steam: &SteamDiscovery,
    tools: &SystemTools,
    issues: &mut Vec<LaunchIssue>,
) {
    if options.mangohud && !tools.has_mangohud() {
        issues.push(LaunchIssue {
            kind: IssueKind::MissingTool,
            message: "MangoHud is enabled but not installed".into(),
            can_continue_without: true,
        });
    }
    if options.gamemode && !tools.has_gamemode() {
        issues.push(LaunchIssue {
            kind: IssueKind::MissingTool,
            message: "GameMode (gamemoderun) is enabled but not installed".into(),
            can_continue_without: true,
        });
    }
    if options.gamescope && !tools.has_gamescope() {
        issues.push(LaunchIssue {
            kind: IssueKind::MissingTool,
            message: "gamescope is enabled but not installed".into(),
            can_continue_without: true,
        });
    }
    if let Some(chosen) = options.proton.as_deref() {
        if steam.find_proton(chosen).is_none() {
            let fallback = steam.resolve_proton(game, None);
            issues.push(LaunchIssue {
                kind: IssueKind::MissingProton,
                message: match fallback {
                    Some(fb) => format!(
                        "Selected Proton ({chosen}) is no longer installed; fallback is {}",
                        fb.display_name
                    ),
                    None => format!(
                        "Selected Proton ({chosen}) is no longer installed and no other Proton was found"
                    ),
                },
                can_continue_without: fallback.is_some(),
            });
        }
    } else if steam.resolve_proton(game, None).is_none() {
        issues.push(LaunchIssue {
            kind: IssueKind::MissingProton,
            message: "No Proton version found in Steam".into(),
            can_continue_without: false,
        });
    }
}

/// Resolve the real game executable path (honoring `offline_no_eac` and any
/// custom executable), without constructing the full runner command.
pub fn resolve_game_executable(
    game: LaunchGame,
    options: &GameLaunchOptions,
    steam: &SteamDiscovery,
    ignore_missing: bool,
) -> Result<PathBuf> {
    let discovered = steam.games.get(&game);
    let mut skipped = Vec::new();
    resolve_executable(game, options, discovered, ignore_missing, &mut skipped)
}

/// Build a `LaunchCommand` for `game` using `options`, optionally skipping
/// missing optional tools/Proton when `ignore_missing` is true (never mutating
/// `options`).
pub fn build_plan(
    game: LaunchGame,
    options: &GameLaunchOptions,
    steam: &SteamDiscovery,
    tools: &SystemTools,
    ignore_missing: bool,
) -> Result<LaunchCommand> {
    build_plan_with_override(game, options, steam, tools, ignore_missing, None)
}

/// Like [`build_plan`], with optional executable/environment overrides for
/// managed mods or standalone mod launchers.
pub fn build_plan_with_override(
    game: LaunchGame,
    options: &GameLaunchOptions,
    steam: &SteamDiscovery,
    tools: &SystemTools,
    ignore_missing: bool,
    override_cfg: Option<&LaunchOverride>,
) -> Result<LaunchCommand> {
    let mut effective_options = options.clone();
    if override_cfg.is_some_and(|o| o.force_offline) {
        effective_options.offline_no_eac = true;
    }
    let discovered = steam.games.get(&game);
    let mut skipped = Vec::new();
    let (exe_path, cwd) = if let Some(ov) = override_cfg
        && let Some(ov_exe) = &ov.executable
    {
        let default_cwd = ov
            .cwd
            .clone()
            .or_else(|| {
                resolve_executable(
                    game,
                    &effective_options,
                    discovered,
                    ignore_missing,
                    &mut skipped,
                )
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf))
            })
            .or_else(|| ov_exe.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        (ov_exe.clone(), default_cwd)
    } else {
        let exe_path = resolve_executable(
            game,
            &effective_options,
            discovered,
            ignore_missing,
            &mut skipped,
        )?;
        let cwd = override_cfg
            .and_then(|o| o.cwd.clone())
            .or_else(|| exe_path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        (exe_path, cwd)
    };

    let logs = log_dir();
    let log_path = logs.join(format!("{}.log", game.id()));

    #[cfg(target_os = "linux")]
    {
        build_linux_command(
            game,
            &effective_options,
            steam,
            discovered,
            tools,
            &exe_path,
            cwd,
            logs,
            log_path,
            ignore_missing,
            skipped,
            override_cfg,
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = tools;
        build_native_command(
            game,
            &effective_options,
            discovered,
            exe_path,
            cwd,
            log_path,
            skipped,
            override_cfg,
        )
    }
}

fn resolve_executable(
    game: LaunchGame,
    options: &GameLaunchOptions,
    discovered: Option<&DiscoveredGame>,
    ignore_missing: bool,
    skipped: &mut Vec<String>,
) -> Result<PathBuf> {
    if let Some(custom) = &options.executable {
        if custom.is_file() {
            if game.has_eac() && !options.offline_no_eac {
                bail!("Clear the custom executable to use the protected launcher");
            }
            if game.eac_exe_name().is_some_and(|name| {
                custom
                    .file_name()
                    .is_some_and(|f| f.eq_ignore_ascii_case(std::ffi::OsStr::new(name)))
            }) {
                bail!("Choose the game executable for practice, not the protected launcher");
            }
            return Ok(custom.clone());
        }
        if !ignore_missing {
            bail!("Saved executable is missing: {}", custom.display());
        }
        skipped.push(format!("missing executable {}", custom.display()));
    }
    let Some(found) = discovered else {
        bail!(
            "{} was not found in Steam — choose its executable in Settings → Games",
            game.label()
        );
    };
    if game.has_eac() && !options.offline_no_eac {
        return found
            .eac_exe_path
            .clone()
            .context("Easy Anti-Cheat launcher is missing");
    }
    Ok(found.exe_path.clone())
}

#[cfg(not(target_os = "linux"))]
#[allow(clippy::too_many_arguments)]
fn build_native_command(
    game: LaunchGame,
    options: &GameLaunchOptions,
    discovered: Option<&DiscoveredGame>,
    exe_path: PathBuf,
    cwd: PathBuf,
    log_path: PathBuf,
    skipped: Vec<String>,
    override_cfg: Option<&LaunchOverride>,
) -> Result<LaunchCommand> {
    let mut env = BTreeMap::new();
    let appid = game.steam_appid().to_string();
    env.insert("SteamAppId".into(), appid.clone());
    env.insert("SteamGameId".into(), appid);

    let mut args = Vec::new();
    if options.use_steam_launch_options
        && let Some(steam_opts) = discovered.and_then(|d| d.steam_launch_options.as_ref())
    {
        for (k, v) in &steam_opts.env {
            env.insert(k.clone(), v.clone());
        }
        args.extend(steam_opts.args.iter().cloned());
    }
    if let Some(ov) = override_cfg {
        for (k, v) in &ov.extra_env {
            env.insert(k.clone(), v.clone());
        }
        args.extend(ov.extra_args.iter().cloned());
    }
    for (k, v) in parse_env_text(&options.env) {
        env.insert(k, v);
    }
    args.extend(split_shell_words(&options.args));

    Ok(LaunchCommand {
        game,
        program: exe_path,
        args,
        env,
        cwd,
        log_path,
        proton_log_path: None,
        skipped,
    })
}

#[cfg(target_os = "linux")]
#[allow(clippy::too_many_arguments)]
fn build_linux_command(
    game: LaunchGame,
    options: &GameLaunchOptions,
    steam: &SteamDiscovery,
    discovered: Option<&DiscoveredGame>,
    tools: &SystemTools,
    exe_path: &Path,
    cwd: PathBuf,
    logs: PathBuf,
    log_path: PathBuf,
    ignore_missing: bool,
    mut skipped: Vec<String>,
    override_cfg: Option<&LaunchOverride>,
) -> Result<LaunchCommand> {
    let proton = match options.proton.as_deref() {
        Some(chosen) => match steam.find_proton(chosen) {
            Some(p) => p,
            None if ignore_missing => {
                skipped.push(format!("missing Proton {chosen}"));
                steam
                    .resolve_proton(game, None)
                    .context("No fallback Proton version found in Steam")?
            }
            None => bail!("Selected Proton ({chosen}) is no longer installed"),
        },
        None => steam
            .resolve_proton(game, None)
            .context("No Proton version found in Steam")?,
    };

    let appid = game.steam_appid().to_string();
    let steam_root = discovered
        .map(|d| d.steam_root.clone())
        .or_else(|| steam.steam_root.clone())
        .context("Steam installation folder not found")?;
    let compat_data = discovered
        .map(|d| d.compat_data.clone())
        .unwrap_or_else(|| steam_root.join("steamapps/compatdata").join(&appid));
    let install_path = discovered
        .map(|d| d.install_dir.clone())
        .unwrap_or_else(|| cwd.clone());

    let mut env = BTreeMap::new();
    env.insert(
        "STEAM_COMPAT_CLIENT_INSTALL_PATH".into(),
        steam_root.to_string_lossy().into_owned(),
    );
    env.insert(
        "STEAM_COMPAT_DATA_PATH".into(),
        compat_data.to_string_lossy().into_owned(),
    );
    env.insert(
        "STEAM_COMPAT_INSTALL_PATH".into(),
        install_path.to_string_lossy().into_owned(),
    );
    env.insert("STEAM_COMPAT_APP_ID".into(), appid.clone());
    env.insert("SteamAppId".into(), appid.clone());
    env.insert("SteamGameId".into(), appid.clone());
    if !steam.libraries.is_empty() {
        let joined: Vec<String> = steam
            .libraries
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        env.insert("STEAM_COMPAT_LIBRARY_PATHS".into(), joined.join(":"));
    }
    if let Some(shader) = discovered.and_then(|d| d.shader_cache.as_ref()) {
        env.insert(
            "STEAM_COMPAT_SHADER_PATH".into(),
            shader.to_string_lossy().into_owned(),
        );
    }

    // Capture Proton logs cleanly into veyveytool's cache dir.
    env.insert("PROTON_LOG".into(), "1".into());
    env.insert("PROTON_LOG_DIR".into(), logs.to_string_lossy().into_owned());
    let proton_log_path = Some(logs.join(format!("steam-{appid}.log")));

    if options.hdr {
        env.insert("PROTON_ENABLE_HDR".into(), "1".into());
        env.insert("DXVK_HDR".into(), "1".into());
        env.insert("ENABLE_HDR_WSI".into(), "1".into());
    }

    // Build inner-to-outer argv:
    // [gamescope ...] [gamemoderun] [mangohud] [steam wrappers] [reaper]
    // [SteamLinuxRuntime _v2-entry-point] <proton>/proton waitforexitandrun <exe> <args...>
    let mut argv: Vec<String> = Vec::new();

    if options.gamescope {
        if let Some(gs) = &tools.gamescope {
            argv.push(gs.to_string_lossy().into_owned());
            argv.extend(split_shell_words(&options.gamescope_args));
            argv.push("--".into());
        } else if ignore_missing {
            skipped.push("gamescope".into());
        } else {
            bail!("gamescope is enabled but not installed");
        }
    }

    if options.gamemode {
        if let Some(gm) = &tools.gamemode {
            argv.push(gm.to_string_lossy().into_owned());
        } else if ignore_missing {
            skipped.push("GameMode".into());
        } else {
            bail!("GameMode (gamemoderun) is enabled but not installed");
        }
    }

    if options.mangohud {
        if tools.has_mangohud() {
            env.insert("MANGOHUD".into(), "1".into());
            if let Some(mh) = &tools.mangohud {
                argv.push(mh.to_string_lossy().into_owned());
            }
        } else if ignore_missing {
            skipped.push("MangoHud".into());
        } else {
            bail!("MangoHud is enabled but not installed");
        }
    }

    let mut game_args = Vec::new();
    if options.use_steam_launch_options
        && let Some(steam_opts) = discovered.and_then(|d| d.steam_launch_options.as_ref())
    {
        for (k, v) in &steam_opts.env {
            env.insert(k.clone(), v.clone());
        }
        argv.extend(steam_opts.wrapper.iter().cloned());
        game_args.extend(steam_opts.args.iter().cloned());
    }

    if let Some(reaper) = &steam.reaper {
        argv.push(reaper.to_string_lossy().into_owned());
        argv.push("SteamLaunch".into());
        argv.push(format!("AppId={appid}"));
        argv.push("--".into());
    }

    let mut tool_paths = vec![proton.root.to_string_lossy().into_owned()];
    if let Some(runtime) = steam.runtime_for(proton) {
        tool_paths.push(runtime.root.to_string_lossy().into_owned());
        argv.push(runtime.entry_point.to_string_lossy().into_owned());
        argv.push("--verb=waitforexitandrun".into());
        argv.push("--".into());
    }
    env.insert("STEAM_COMPAT_TOOL_PATHS".into(), tool_paths.join(":"));

    argv.push(proton.proton_bin.to_string_lossy().into_owned());
    argv.push("waitforexitandrun".into());
    argv.push(exe_path.to_string_lossy().into_owned());

    if let Some(ov) = override_cfg {
        for (k, v) in &ov.extra_env {
            env.insert(k.clone(), v.clone());
        }
        if !ov.extra_mounts.is_empty() {
            let mut mounts: Vec<String> = env
                .get("STEAM_COMPAT_MOUNTS")
                .map(|s| {
                    s.split(':')
                        .filter(|p| !p.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            for dir in &ov.extra_mounts {
                let s = dir.to_string_lossy().into_owned();
                if !mounts.contains(&s) {
                    mounts.push(s);
                }
            }
            if !mounts.is_empty() {
                env.insert("STEAM_COMPAT_MOUNTS".into(), mounts.join(":"));
            }
        }
        game_args.extend(ov.extra_args.iter().cloned());
    }

    game_args.extend(split_shell_words(&options.args));
    argv.extend(game_args);

    // User's own environment variables take final precedence.
    for (k, v) in parse_env_text(&options.env) {
        if k == "WINEDLLOVERRIDES"
            && let Some(prev) = env.get(&k)
            && !prev.is_empty()
        {
            env.insert(k, format!("{prev};{v}"));
        } else {
            env.insert(k, v);
        }
    }

    let mut iter = argv.into_iter();
    let program = PathBuf::from(iter.next().context("Empty launch command")?);
    let args: Vec<String> = iter.collect();

    Ok(LaunchCommand {
        game,
        program,
        args,
        env,
        cwd,
        log_path,
        proton_log_path,
        skipped,
    })
}

/// Spawn a planned `LaunchCommand`, capturing stdout/stderr to its log file.
pub fn spawn_plan(plan: &LaunchCommand) -> Result<RunningLaunch> {
    if let Some(parent) = plan.log_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Create log directory {}", parent.display()))?;
    }
    if let Some(compat) = plan.env.get("STEAM_COMPAT_DATA_PATH") {
        fs::create_dir_all(compat).with_context(|| format!("Create Proton prefix {compat}"))?;
    }
    let started_at = SystemTime::now();
    let stdout = File::create(&plan.log_path)
        .with_context(|| format!("Create launch log {}", plan.log_path.display()))?;
    let stderr = stdout.try_clone()?;

    let mut cmd = Command::new(&plan.program);
    cmd.args(&plan.args)
        .current_dir(&plan.cwd)
        .envs(&plan.env)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let child = cmd
        .spawn()
        .with_context(|| format!("Start {}", plan.program.display()))?;

    Ok(RunningLaunch {
        game: plan.game,
        child,
        started_at,
        log_path: plan.log_path.clone(),
        proton_log_path: plan.proton_log_path.clone(),
    })
}

/// Gracefully terminate a running game (and its launch process group when
/// launched by veyveytool). Never touches Steam itself.
pub fn stop_process(game_pid: Option<u32>, launch: Option<&mut RunningLaunch>) {
    #[cfg(unix)]
    {
        use std::time::Duration;
        let mut launch = launch;
        if let Some(pid) = game_pid {
            // SAFETY: libc::kill only sends a signal to the given PID.
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGTERM);
            }
        }
        if let Some(running) = launch.as_deref() {
            let pgid = running.child.id() as libc::pid_t;
            // SAFETY: negative pid targets the process group we created with `process_group(0)`.
            unsafe {
                libc::kill(-pgid, libc::SIGTERM);
            }
        }
        // Give the game a short window to flush cleanly before escalating.
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            let game_alive = game_pid.is_some_and(pid_alive_unix);
            let child_alive = launch
                .as_deref_mut()
                .is_some_and(|r| matches!(r.child.try_wait(), Ok(None)));
            if !game_alive && !child_alive {
                return;
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        if let Some(pid) = game_pid
            && pid_alive_unix(pid)
        {
            // SAFETY: libc::kill only sends SIGKILL to the target PID.
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGKILL);
            }
        }
        if let Some(running) = launch {
            let pgid = running.child.id() as libc::pid_t;
            // SAFETY: negative pid targets the process group we created with `process_group(0)`.
            unsafe {
                libc::kill(-pgid, libc::SIGKILL);
            }
            let _ = running.child.wait();
        }
    }
    #[cfg(windows)]
    {
        if let Some(running) = launch {
            let _ = running.child.kill();
            let _ = running.child.wait();
        }
        if let Some(pid) = game_pid {
            let _ = Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/F"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

#[cfg(unix)]
fn pid_alive_unix(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

/// Read the last `max_lines` non-empty lines from Proton's log (if updated
/// since `since`) and/or the runner's stdout/stderr log.
pub fn read_failure_log(
    log_path: &Path,
    proton_log_path: Option<&Path>,
    since: Option<SystemTime>,
    max_lines: usize,
) -> Option<String> {
    let mut sections = Vec::new();
    if let Some(p_log) = proton_log_path
        && is_fresh(p_log, since)
        && let Some(tail) = tail_file(p_log, max_lines)
    {
        sections.push(tail);
    }
    if let Some(tail) = tail_file(log_path, max_lines) {
        sections.push(tail);
    }
    if sections.is_empty() {
        None
    } else {
        Some(sections.join("\n---\n"))
    }
}

fn is_fresh(path: &Path, since: Option<SystemTime>) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    let Some(since) = since else {
        return true;
    };
    meta.modified()
        .ok()
        .is_some_and(|mtime| mtime + std::time::Duration::from_secs(2) >= since)
}

fn tail_file(path: &Path, max_lines: usize) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = File::open(path).ok()?;
    let offset = file.metadata().ok()?.len().saturating_sub(65_536);
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = Vec::new();
    file.take(65_536).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let start = lines.len().saturating_sub(max_lines);
    Some(lines[start..].join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steam::{ProtonTool, SteamRuntime};

    fn fake_discovery(tmp: &Path) -> SteamDiscovery {
        let root = tmp.join("Steam");
        let exe = root.join("steamapps/common/ELDEN RING/Game/eldenring.exe");
        let eac = root.join("steamapps/common/ELDEN RING/Game/start_protected_game.exe");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, b"").unwrap();
        fs::write(&eac, b"").unwrap();

        let proton_root = root.join("compatibilitytools.d/GE-Proton");
        let proton_bin = proton_root.join("proton");
        fs::create_dir_all(&proton_root).unwrap();
        fs::write(&proton_bin, b"").unwrap();

        let rt_root = root.join("steamapps/common/SteamLinuxRuntime_4");
        let rt_bin = rt_root.join("_v2-entry-point");
        fs::create_dir_all(&rt_root).unwrap();
        fs::write(&rt_bin, b"").unwrap();

        let mut games = BTreeMap::new();
        games.insert(
            LaunchGame::EldenRing,
            DiscoveredGame {
                game: LaunchGame::EldenRing,
                steam_root: root.clone(),
                library: root.clone(),
                install_dir: root.join("steamapps/common/ELDEN RING"),
                exe_path: exe,
                eac_exe_path: Some(eac),
                compat_data: root.join("steamapps/compatdata/1245620"),
                shader_cache: None,
                steam_launch_options: None,
                steam_proton_id: Some("GE-Proton".into()),
                cover_art: None,
            },
        );
        let mut runtimes = BTreeMap::new();
        runtimes.insert(
            4183110,
            SteamRuntime {
                appid: 4183110,
                name: "Steam Linux Runtime 4.0".into(),
                root: rt_root,
                entry_point: rt_bin,
                commandline: "/_v2-entry-point --verb=%verb% --".into(),
            },
        );
        SteamDiscovery {
            steam_root: Some(root.clone()),
            libraries: vec![root],
            games,
            protons: vec![ProtonTool {
                id: "GE-Proton".into(),
                display_name: "GE-Proton".into(),
                root: proton_root,
                proton_bin,
                require_tool_appid: Some(4183110),
                is_custom: true,
            }],
            runtimes,
            default_proton_id: None,
            reaper: None,
        }
    }

    #[test]
    fn validates_missing_tools_without_forgetting_choices() {
        let tmp = tempfile::tempdir().unwrap();
        let steam = fake_discovery(tmp.path());
        let tools = SystemTools::default();
        let opts = GameLaunchOptions {
            mangohud: true,
            gamescope: true,
            proton: Some("Removed-Proton".into()),
            ..GameLaunchOptions::default_for(LaunchGame::EldenRing)
        };
        let issues = validate_plan(LaunchGame::EldenRing, &opts, &steam, &tools, true, false);
        #[cfg(target_os = "linux")]
        {
            assert!(issues.iter().any(|i| i.kind == IssueKind::MissingTool));
            assert!(issues.iter().any(|i| i.kind == IssueKind::MissingProton));
            assert!(issues.iter().all(|i| i.can_continue_without));
            let cmd = build_plan(LaunchGame::EldenRing, &opts, &steam, &tools, true).unwrap();
            assert!(cmd.skipped.iter().any(|s| s.contains("MangoHud")));
            assert!(cmd.skipped.iter().any(|s| s.contains("gamescope")));
            assert!(cmd.skipped.iter().any(|s| s.contains("Removed-Proton")));
            // Saved options struct was never mutated.
            assert!(opts.mangohud);
            assert!(opts.gamescope);
            assert_eq!(opts.proton.as_deref(), Some("Removed-Proton"));
        }
        #[cfg(not(target_os = "linux"))]
        assert!(issues.is_empty());
    }

    #[test]
    fn builds_offline_command_without_eac_by_default() {
        let tmp = tempfile::tempdir().unwrap();
        let steam = fake_discovery(tmp.path());
        let tools = SystemTools::default();
        let opts = GameLaunchOptions::default_for(LaunchGame::EldenRing);
        let cmd = build_plan(LaunchGame::EldenRing, &opts, &steam, &tools, false).unwrap();
        assert_eq!(
            cmd.env.get("SteamAppId").map(String::as_str),
            Some("1245620")
        );
        let all_tokens: String = std::iter::once(cmd.program.to_string_lossy().into_owned())
            .chain(cmd.args.iter().cloned())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(all_tokens.contains("eldenring.exe"));
        assert!(!all_tokens.contains("start_protected_game.exe"));
        let mut protected = opts;
        protected.offline_no_eac = false;
        assert!(!protected.can_attach(LaunchGame::EldenRing));
        let cmd = build_plan(LaunchGame::EldenRing, &protected, &steam, &tools, false).unwrap();
        assert!(
            cmd.program.ends_with("start_protected_game.exe")
                || cmd
                    .args
                    .iter()
                    .any(|a| a.ends_with("start_protected_game.exe"))
        );
    }

    #[test]
    fn reads_last_lines_of_failure_log() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("er.log");
        fs::write(&log, "line 1\n\nline 2\nline 3\nline 4\n").unwrap();
        let tail = read_failure_log(&log, None, None, 2).unwrap();
        assert_eq!(tail, "line 3\nline 4");
    }

    #[test]
    fn applies_launch_override_while_keeping_game_cwd_and_offline() {
        let tmp = tempfile::tempdir().unwrap();
        let steam = fake_discovery(tmp.path());
        let tools = SystemTools::default();
        let mut opts = GameLaunchOptions::default_for(LaunchGame::EldenRing);
        opts.offline_no_eac = false;

        let boot = tmp.path().join("mod-bootstrap.exe");
        let mod_dir = tmp.path().join("my-mods");
        let mut extra_env = BTreeMap::new();
        extra_env.insert("VEYVEYTOOL_MOD_CONFIG".into(), r"Z:\tmp\cfg.json".into());

        let ov = LaunchOverride {
            executable: Some(boot.clone()),
            cwd: None,
            extra_args: vec!["--flag".into()],
            extra_env,
            extra_mounts: vec![mod_dir.clone()],
            force_offline: true,
        };
        let cmd = build_plan_with_override(
            LaunchGame::EldenRing,
            &opts,
            &steam,
            &tools,
            false,
            Some(&ov),
        )
        .unwrap();
        assert!(cmd.cwd.ends_with("ELDEN RING/Game"));
        assert_eq!(
            cmd.env.get("VEYVEYTOOL_MOD_CONFIG").map(String::as_str),
            Some(r"Z:\tmp\cfg.json")
        );
        #[cfg(target_os = "linux")]
        assert!(
            cmd.env
                .get("STEAM_COMPAT_MOUNTS")
                .is_some_and(|m| m.contains(&mod_dir.to_string_lossy().into_owned()))
        );
        assert!(cmd.program == boot || cmd.args.iter().any(|a| a == &boot.to_string_lossy()));
    }
}
