use crate::action::{argument, prepare};
use anyhow::{Context, Result, ensure};
use veyveytool_games::{Game, attached, commands};

/// Compositor dispatch is foreground-only and always uses the resident session.
pub fn shortcut(game: Game, pid: Option<u32>, name: &str, value: Option<String>) -> Result<()> {
    ensure!(
        game == Game::DarkSouls1,
        "Foreground shortcuts currently support DS1"
    );
    ensure!(
        crate::ds1_practice::Settings::load()?.global_hotkeys,
        "DS1 global hotkeys are disabled"
    );
    if !crate::ds1_hotkeys::foreground_game()? {
        return Ok(());
    }
    if let Some(own) = crate::own::get(name) {
        return own.hotkey(Some(game), value.as_deref());
    }
    ensure!(
        crate::ipc::forward(crate::ipc::Command {
            game: crate::route::game_id(game).into(),
            pid,
            name: name.into(),
            value
        })?,
        "Open veyveytool and attach to DS1 before using global shortcuts"
    );
    Ok(())
}

pub fn list(game: Game) {
    println!(
        "{:<36} {:<16} Spawn {} on new game{}",
        crate::startup_spawn::COMMAND,
        crate::startup_spawn::ARGUMENT,
        crate::startup_spawn::a_noun(game),
        if crate::startup_spawn::supported(game) {
            ""
        } else {
            " (off only: no new-game signal yet)"
        }
    );
    for own in (crate::own::ALL.into_iter()).filter(|own| own.is_for(game)) {
        println!("{:<36} {:<16} {}", own.name, own.argument, own.label);
    }
    let mut entries = commands(game).entries().iter().collect::<Vec<_>>();
    entries.sort_unstable_by_key(|entry| entry.name);
    for entry in entries {
        if let Some(argument) = argument(entry.command) {
            println!("{:<36} {:<16} {}", entry.name, argument, entry.command);
        }
    }
    if game == Game::DarkSouls1 {
        for (name, label) in SHORTCUTS.iter().copied().chain([
            ("heal-over-time-toggle", "Heal over time"),
            ("target-hp-percent", "Target HP percentage"),
            ("skin-color", "Skin color"),
            ("skin-color-randomize", "New random skin color"),
            (
                "skin-color-random-toggle",
                "New random skin color each load",
            ),
            ("skin-color-reload", "Reload area to show skin color"),
        ]) {
            if commands(game).get_command(name).is_none() {
                println!(
                    "{:<36} {:<16} {}",
                    name,
                    match name {
                        "target-hp-percent" => "0..100",
                        "skin-color" => "RRGGBB|original",
                        _ => "",
                    },
                    label
                );
            }
        }
    }
}

/// Run `name` in whichever of `games` is available: a resident workspace
/// attached to one of them first, otherwise a running process. Games that do
/// not have the command are skipped, and when none apply nothing happens.
pub fn run_any(games: &[Game], pid: Option<u32>, name: &str, value: Option<String>) -> Result<()> {
    if name == crate::startup_spawn::COMMAND {
        // A settings change for every listed game. Turning off works for all
        // of them; turning on skips games that cannot detect a new game.
        let change = crate::startup_spawn::Change::parse(value.as_deref())?;
        let off = matches!(
            change,
            crate::startup_spawn::Change::Enabled(false) | crate::startup_spawn::Change::Clear
        );
        let games: Vec<Game> = games
            .iter()
            .copied()
            .filter(|game| off || crate::startup_spawn::supported(*game))
            .collect();
        ensure!(!games.is_empty(), "None of these games has a startup spawn");
        for game in games {
            crate::startup_spawn::run_cli(game, value.as_deref())?;
        }
        return Ok(());
    }
    if let Some(own) = crate::own::get(name) {
        let games: Vec<Game> = (games.iter().copied())
            .filter(|game| own.is_for(*game))
            .collect();
        // With several games, prefer the foreground game and refuse ambiguous
        // ones rather than guessing between two running games.
        attached::refresh_processes();
        let running: Vec<Game> = attached::game_processes()
            .iter()
            .filter(|process| process.exists())
            .map(|process| process.game_version.game())
            .collect();
        let foreground = if running.len() > 1 {
            crate::own::foreground_game()
        } else {
            None
        };
        let game = match crate::own::resolve_target_game(&games, &running, foreground) {
            crate::own::TargetGame::Known(game) => Some(game),
            crate::own::TargetGame::OpenLibrary => None,
            crate::own::TargetGame::Ambiguous => {
                let text = "Multiple games are running; focus one first";
                crate::own::notify(text, true);
                eprintln!("{text}; nothing to do");
                return Ok(());
            }
            crate::own::TargetGame::NoneRunning => {
                let text = "None of the hotkey's games is running";
                crate::own::notify(text, true);
                eprintln!("{text}; nothing to do");
                return Ok(());
            }
        };
        return own.hotkey(game, value.as_deref());
    }
    let games: Vec<Game> = games
        .iter()
        .copied()
        .filter(|game| commands(*game).get_command(name).is_some())
        .collect();
    for game in &games {
        // Only "nothing was sent" moves on to the next game or a direct attach; a
        // failed or unanswered command may have run, so it is reported, not retried.
        match crate::ipc::forward_to_resident(crate::ipc::Command {
            game: crate::route::game_id(*game).into(),
            pid,
            name: name.into(),
            value: value.clone(),
        })? {
            crate::ipc::Forwarded::Done(_) => return Ok(()),
            crate::ipc::Forwarded::NoResident | crate::ipc::Forwarded::NoMatch => {}
        }
    }
    attached::refresh_processes();
    let running = attached::game_processes()
        .iter()
        .filter(|process| process.exists())
        .map(|process| process.game_version.game())
        .collect::<Vec<_>>();
    match games.iter().find(|game| running.contains(game)) {
        Some(game) => run(*game, pid, name, value),
        None => {
            eprintln!("No running game supports {name}; nothing to do");
            Ok(())
        }
    }
}

pub fn run(game: Game, pid: Option<u32>, name: &str, value: Option<String>) -> Result<()> {
    if name == crate::startup_spawn::COMMAND {
        // Only edits settings, so it works without the game, the window or
        // global hotkeys, which is also how to turn a stuck spawn off.
        return crate::startup_spawn::run_cli(game, value.as_deref());
    }
    if let Some(own) = crate::own::get(name) {
        return own.hotkey(Some(game), value.as_deref());
    }
    ensure!(
        game != Game::DarkSouls1 || crate::ds1_practice::Settings::load()?.global_hotkeys,
        "DS1 global command hotkeys are disabled in Practice settings"
    );
    if crate::ipc::forward(crate::ipc::Command {
        game: crate::route::game_id(game).into(),
        pid,
        name: name.into(),
        value: value.clone(),
    })? {
        return Ok(());
    }
    let practice = if game == Game::DarkSouls1 {
        practice_action(name, value.as_deref())?
    } else {
        None
    };
    ensure!(
        practice.is_none() && (game != Game::DarkSouls1 || !requires_resident(name)),
        "This action needs a resident workspace. Open veyveytool and attach to the game first"
    );
    let command = commands(game)
        .get_command(name)
        .filter(|command| argument(command).is_some())
        .with_context(|| {
            format!("Unknown {game} command {name:?}. Use 'command list' to see valid commands")
        })?;

    // Validate arguments before looking for a process or initializing the game.
    let operation = prepare(command, value)?;
    attached::refresh_processes();
    {
        let processes = attached::game_processes();
        let mut candidates = processes.iter().filter(|process| {
            process.game_version.game() == game
                && process.exists()
                && pid.is_none_or(|pid| process.pid.as_u32() == pid)
        });
        let process = candidates.next().with_context(|| match pid {
            Some(pid) => format!("No {game} process found with PID {pid}"),
            None => format!("No {game} process found"),
        })?;
        ensure!(
            candidates.next().is_none(),
            "Multiple {game} processes found. Supply --pid"
        );
        process.attach()?;
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let _context = runtime.enter();
    // DS1 needs its full attach (caves, practice state); the others only init.
    match game {
        Game::DarkSouls1 => runtime.block_on(veyveytool_games::darksouls1::attach())?,
        _ => (veyveytool_games::lifecycle(game).init)(),
    }
    ensure!(
        game != Game::DarkSouls1
            || name != "all-no-damage"
            || veyveytool_games::darksouls1::state::snapshot()?.ready,
        "Wait for loading/fade-in, or use a resident workspace for deferred All No Damage"
    );
    operation()?;
    #[cfg(feature = "overlay")]
    crate::practice_status::leave(game);
    Ok(())
}

/// SilkySouls' 23 global actions, using the same resident worker as the native UI.
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("save-position", "Save position 1"),
    ("save-position2", "Save position 2"),
    ("restore-position", "Restore position 1"),
    ("restore-position2", "Restore position 2"),
    ("rtsr", "RTSR health"),
    ("no-death", "No death"),
    ("one-shot", "One shot"),
    ("restore-casts", "Restore spell casts"),
    ("animation-speed-toggle", "Toggle desired animation speed"),
    ("animation-speed-increase", "Increase animation speed"),
    ("animation-speed-decrease", "Decrease animation speed"),
    ("disable-ai", "Disable enemy AI"),
    ("all-no-death", "All no death"),
    ("all-no-damage", "All no damage"),
    ("target-options-toggle", "Enable target options"),
    ("resistance-overlay-toggle", "Show all resistances"),
    ("target-no-damage", "Freeze target HP"),
    ("target-disable-ai", "Disable target AI"),
    ("target-speed-increase", "Increase target speed"),
    ("target-speed-decrease", "Decrease target speed"),
    ("quitout", "Quitout"),
    ("no-clip", "Noclip"),
    ("warp-selected", "Warp to selected destination"),
];

pub fn practice_action(
    name: &str,
    value: Option<&str>,
) -> Result<Option<crate::ds1_practice::Action>> {
    use crate::ds1_practice::{Action, Preference};
    use crate::ds1_skin::Action as Skin;
    let action = match name {
        "animation-speed-toggle" => Action::ToggleSpeed,
        "animation-speed-increase" => Action::AdjustSpeed(true),
        "animation-speed-decrease" => Action::AdjustSpeed(false),
        "target-speed-increase" => Action::AdjustTargetSpeed(true),
        "target-speed-decrease" => Action::AdjustTargetSpeed(false),
        "target-options-toggle" => Action::Toggle(Preference::TargetPolling),
        "resistance-overlay-toggle" => Action::Toggle(Preference::ResistanceOverlay),
        "heal-over-time-toggle" => Action::Toggle(Preference::HealOverTime),
        "warp-selected" => Action::WarpSelected,
        "target-hp-percent" => {
            let percent: u32 = value
                .context("Supply target HP percentage 0..100")?
                .parse()?;
            ensure!(percent <= 100, "Target HP percentage must be 0..100");
            return Ok(Some(Action::TargetHp(percent)));
        }
        "skin-color" => {
            let value = value.context("Supply a color like ff00ff, or original")?;
            return Ok(Some(Action::Skin(if value == "original" {
                Skin::Original
            } else {
                Skin::Set(crate::ds1_skin::parse(value)?)
            })));
        }
        "skin-color-randomize" => Action::Skin(Skin::Randomize),
        "skin-color-random-toggle" => Action::Skin(Skin::ToggleRandom),
        "skin-color-reload" => Action::Skin(Skin::Reload),
        _ => return Ok(None),
    };
    ensure!(value.is_none(), "This resident action takes no argument");
    Ok(Some(action))
}

fn requires_resident(name: &str) -> bool {
    matches!(
        name,
        "save-position"
            | "save-position2"
            | "restore-position"
            | "restore-position2"
            | "heal-enemies-on-hit"
    )
}
