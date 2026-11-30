use crate::action::{argument, prepare};
use anyhow::{Context, Result, ensure};
use gubtool_bindings::{Game, attached, commands};

pub fn list(game: Game) {
    let mut entries = commands(game).entries().iter().collect::<Vec<_>>();
    entries.sort_unstable_by_key(|entry| entry.name);
    for entry in entries {
        if let Some(argument) = argument(entry.command) {
            println!("{:<36} {:<16} {}", entry.name, argument, entry.command);
        }
    }
}

pub fn run(game: Game, pid: Option<u32>, name: &str, value: Option<String>) -> Result<()> {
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
    match game {
        Game::DarkSouls1 => runtime.block_on(gubtool_bindings::darksouls1::attach())?,
        Game::DarkSouls2 => gubtool_bindings::darksouls2::init(),
        Game::DarkSouls3 => gubtool_bindings::darksouls3::init(),
        Game::Bloodborne => gubtool_bindings::bloodborne::init(),
        Game::EldenRing => gubtool_bindings::eldenring::init(),
    }
    operation()
}
