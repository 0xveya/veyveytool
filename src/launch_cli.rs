//! `veyveytool launch <GAME>`: start, stop, restart, or list installed games
//! from the command line, handing off to an open veyveytool window when present.

use anyhow::{Context, Result, bail};
use clap::Args;
use std::time::{Duration, Instant};
use veyveytool_core::game::{attached, try_skip_logos_early};
use veyveytool_core::{
    connection, ipc,
    launch::{
        self, DiscoveryCache, IpcLaunch, LaunchGame, build_plan, read_failure_log, spawn_plan,
        stop_process, validate_plan,
    },
};

#[derive(Args)]
pub struct Launch {
    /// Game to launch (`dsr`, `ds2`, `ds3`, `er`, `sekiro`, `nightreign`, `ac6`),
    /// or `list` to show installed games and detected tools.
    pub game: Option<String>,
    /// List installed games, Steam/Proton status and host wrappers.
    #[arg(long)]
    pub list: bool,
    /// Start without missing optional tools or Proton (keeps saved choices).
    #[arg(long)]
    pub ignore_missing: bool,
    /// Do not wait to attach or patch title logos after starting.
    #[arg(long)]
    pub no_attach: bool,
    /// Stop the running game cleanly.
    #[arg(long, conflicts_with = "restart")]
    pub stop: bool,
    /// Stop and start the game again.
    #[arg(long, conflicts_with = "stop")]
    pub restart: bool,
    /// Print the resolved command and environment without launching.
    #[arg(long)]
    pub dry_run: bool,
}

pub fn run(args: Launch) -> Result<()> {
    if args.list
        || args
            .game
            .as_deref()
            .is_some_and(|g| g.eq_ignore_ascii_case("list"))
    {
        return print_list();
    }
    let game_str = args
        .game
        .as_deref()
        .context("Specify a game (e.g. `veyveytool launch er`) or `--list`")?;
    let game = LaunchGame::parse(game_str).with_context(|| {
        format!("Unknown game {game_str:?}; try dsr, ds2, ds3, er, sekiro, nightreign, or ac6")
    })?;

    if args.dry_run {
        return print_dry_run(game, args.ignore_missing);
    }

    // If a veyveytool GUI window is open, ask it to run the launch so it tracks
    // state and auto-attaches in the app.
    if let Some(handled) = try_forward_to_app(game, &args)? {
        println!("{handled}");
        return Ok(());
    }

    if args.stop {
        return stop_standalone(game);
    }
    if args.restart {
        let _ = stop_standalone(game);
        std::thread::sleep(Duration::from_millis(350));
    }

    launch_standalone(game, args.ignore_missing, !args.no_attach)
}

fn print_list() -> Result<()> {
    let cache = DiscoveryCache::probe();
    let config = launch::load()?;
    println!(
        "Steam: {}",
        if cache.steam_running {
            "running"
        } else if cache.steam.steam_root.is_some() {
            "installed (not running)"
        } else {
            "not found"
        }
    );
    #[cfg(target_os = "linux")]
    {
        let mut wrappers = Vec::new();
        if cache.tools.has_mangohud() {
            wrappers.push("MangoHud");
        }
        if cache.tools.has_gamemode() {
            wrappers.push("GameMode");
        }
        if cache.tools.has_gamescope() {
            wrappers.push("gamescope");
        }
        println!(
            "Wrappers: {}",
            if wrappers.is_empty() {
                "none".into()
            } else {
                wrappers.join(", ")
            }
        );
        if !cache.steam.protons.is_empty() {
            let names: Vec<_> = cache
                .steam
                .protons
                .iter()
                .map(|p| p.display_name.as_str())
                .collect();
            println!("Proton: {}", names.join(", "));
        }
    }
    println!();
    let mut any = false;
    for game in LaunchGame::ALL {
        let opts = config.for_game(game);
        let found = cache.steam.games.get(&game);
        if found.is_none() && opts.executable.is_none() {
            continue;
        }
        any = true;
        let path = opts
            .executable
            .as_ref()
            .or_else(|| found.map(|f| &f.exe_path))
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let steam_opts = found
            .and_then(|f| f.steam_launch_options.as_ref())
            .map(|o| format!(" [Steam options: {}]", o.summary()))
            .unwrap_or_default();
        println!(
            "  {:24} {:18} {}{}",
            game.label(),
            game.id(),
            path,
            steam_opts
        );
    }
    if !any {
        println!("No installed games found.");
    }
    Ok(())
}

fn print_dry_run(game: LaunchGame, ignore_missing: bool) -> Result<()> {
    let cache = DiscoveryCache::probe();
    let config = launch::load()?;
    let options = config.for_game(game);
    let issues = validate_plan(
        game,
        &options,
        &cache.steam,
        &cache.tools,
        cache.steam_running,
        false,
    );
    for issue in &issues {
        eprintln!("warning: {}", issue.message);
    }
    let plan = build_plan(game, &options, &cache.steam, &cache.tools, ignore_missing)?;
    println!("cwd: {}", plan.cwd.display());
    for (k, v) in &plan.env {
        println!("env: {k}={v}");
    }
    println!("cmd: {} {}", plan.program.display(), plan.args.join(" "));
    Ok(())
}

fn try_forward_to_app(game: LaunchGame, args: &Launch) -> Result<Option<String>> {
    let command = if args.stop {
        ipc::Command {
            game: game.id().into(),
            pid: None,
            name: "@stop-game".into(),
            value: Some(game.id().into()),
        }
    } else {
        let payload = IpcLaunch {
            game,
            ignore_missing: args.ignore_missing,
            auto_attach_override: args.no_attach.then_some(false),
            restart: args.restart,
            mod_override: None,
        };
        ipc::Command {
            game: game.id().into(),
            pid: None,
            name: "@launch".into(),
            value: Some(serde_json::to_string(&payload)?),
        }
    };
    let Some(output) = ipc::forward_any_resident(command)? else {
        return Ok(None);
    };
    let parsed: serde_json::Value = serde_json::from_str(&output).unwrap_or_default();
    if let Some(issues) = parsed
        .get("pending_issues")
        .and_then(serde_json::Value::as_array)
        && !issues.is_empty()
    {
        for issue in issues {
            if let Some(text) = issue.as_str() {
                eprintln!("warning: {text}");
            }
        }
        bail!("Re-run with --ignore-missing to start without the missing option(s)");
    }
    let msg = parsed
        .get("message")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("Done")
        .to_owned();
    Ok(Some(msg))
}

fn stop_standalone(game: LaunchGame) -> Result<()> {
    let pid = launch::game_process(game)
        .map(|p| p.pid.as_u32())
        .with_context(|| format!("{} is not running", game.label()))?;
    stop_process(Some(pid), None);
    println!("Stopped {}", game.label());
    Ok(())
}

fn launch_standalone(game: LaunchGame, ignore_missing: bool, apply_logo_skip: bool) -> Result<()> {
    let cache = DiscoveryCache::probe();
    let config = launch::load()?;
    let options = config.for_game(game);
    let already_running = game
        .practice_game()
        .is_some_and(|pg| connection::scan().iter().any(|process| process.game == pg));

    let issues = validate_plan(
        game,
        &options,
        &cache.steam,
        &cache.tools,
        cache.steam_running,
        already_running,
    );
    let fatal: Vec<_> = issues.iter().filter(|i| !i.can_continue_without).collect();
    if !fatal.is_empty() {
        let msg = fatal
            .iter()
            .map(|i| i.message.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        bail!("{msg}");
    }
    if !issues.is_empty() && !ignore_missing {
        for issue in &issues {
            eprintln!("warning: {}", issue.message);
        }
        bail!("Re-run with --ignore-missing to start without the missing option(s)");
    }

    let plan = build_plan(game, &options, &cache.steam, &cache.tools, ignore_missing)?;
    let mut running = spawn_plan(&plan)?;
    println!("Started {}", game.label());

    if apply_logo_skip
        && options.can_attach(game)
        && options.skip_logos
        && game.supports_logo_skip()
        && let Some(pg) = game.practice_game()
    {
        let deadline = Instant::now() + Duration::from_secs(45);
        while Instant::now() < deadline {
            if let Ok(Some(status)) = running.child.try_wait() {
                let tail = read_failure_log(
                    &running.log_path,
                    running.proton_log_path.as_deref(),
                    Some(running.started_at),
                    24,
                );
                if let Some(tail) = tail {
                    eprintln!("{tail}");
                }
                bail!("{} exited before starting ({status})", game.label());
            }
            if let Some(proc) = launch::game_process(game)
                && proc.attach().is_ok()
            {
                let patch_deadline = Instant::now() + Duration::from_secs(4);
                while !try_skip_logos_early(pg) && Instant::now() < patch_deadline {
                    std::thread::sleep(Duration::from_millis(25));
                }
                attached::detach();
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(())
}
