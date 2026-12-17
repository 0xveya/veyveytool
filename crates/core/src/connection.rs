use anyhow::{Context, Result};
use veyveytool_games::{
    Command, Game, OptCmd, ValCmd, attached, bloodborne, darksouls1, darksouls2, darksouls3,
    eldenring,
};

pub fn scan() -> Vec<Process> {
    attached::refresh_processes();
    attached::game_processes()
        .iter()
        .map(|process| Process {
            pid: process.pid.as_u32(),
            game: process.game_version.game(),
            label: format!("{} · PID {}", process.game_version, process.pid),
        })
        .collect()
}

pub async fn connect(game: Game, pid: u32) -> Result<String, String> {
    let result = async {
        {
            attached::refresh_processes();
            let processes = attached::game_processes();
            let process = processes
                .iter()
                .find(|process| process.pid.as_u32() == pid && process.game_version.game() == game)
                .context("The selected process is no longer available")?;
            process.attach()?;
        }

        match game {
            Game::DarkSouls1 => {
                darksouls1::reset();
                darksouls1::attach().await?;
            }
            Game::DarkSouls2 => {
                darksouls2::reset();
                darksouls2::attach().await?;
            }
            Game::DarkSouls3 => {
                darksouls3::reset();
                darksouls3::attach().await?;
            }
            Game::Bloodborne => {
                bloodborne::reset();
                bloodborne::attach().await?;
            }
            Game::EldenRing => {
                eldenring::reset();
                eldenring::attach().await?;
            }
        }
        attached::detach_if_invalid();
        Ok::<_, anyhow::Error>(format!("{} · PID {}", attached::game_version()?, pid))
    }
    .await;
    if result.is_err() {
        attached::detach();
    }
    result.map_err(|error| error.to_string())
}

pub fn execute(command: &'static Command, input: &str, clear: bool) -> Result<()> {
    let value = match command {
        Command::Unit(_) => None,
        Command::Toggle(_) => Some("toggle".into()),
        Command::Option(_) if clear => Some("off".into()),
        _ => Some(input.trim().into()),
    };
    crate::action::prepare(command, value)?()
}

pub fn input_label(command: &Command) -> &'static str {
    match command {
        Command::Value(ValCmd::ActArray(_)) => "Space-separated acts",
        _ => "Value",
    }
}

pub fn read_value(command: &Command) -> Option<String> {
    match command {
        Command::Toggle(command) => command
            .is()
            .ok()
            .map(|on| if on { "On" } else { "Off" }.into()),
        Command::Stat(command) => command.get().ok().map(|v| v.to_string()),
        Command::Option(OptCmd::F32(command)) => Some(
            command
                .get()
                .map_or_else(|| "Off".into(), |value| value.to_string()),
        ),
        Command::Value(command) => match command {
            ValCmd::I32(command) if command.can_get() => command.get().ok()?.to_string(),
            ValCmd::F32(command) if command.can_get() => command.get().ok()?.to_string(),
            ValCmd::U8(command) if command.can_get() => command.get().ok()?.to_string(),
            ValCmd::U32(command) if command.can_get() => command.get().ok()?.to_string(),
            ValCmd::U64(command) if command.can_get() => command.get().ok()?.to_string(),
            ValCmd::ActArray(command) if command.can_get() => command.get().ok()?.to_string(),
            _ => return None,
        }
        .into(),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct Process {
    pub pid: u32,
    pub game: Game,
    pub label: String,
}
