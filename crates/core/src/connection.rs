use anyhow::{Context, Result};
use veyveytool_game::config::attach::attach_config_error::ApplyAttachError;
use veyveytool_games::{Command, Game, OptCmd, ValCmd, attached};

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

/// Whether a process that [`scan`] found is still there.
pub(crate) fn is_running(pid: u32) -> bool {
    attached::game_processes()
        .iter()
        .any(|process| process.pid.as_u32() == pid && process.exists())
}

/// Attaches, and says what of the attach options failed.
pub async fn connect(game: Game, pid: u32) -> Result<(String, Option<ApplyAttachError>), String> {
    connect_with_options(game, pid, veyveytool_games::AttachOptions::default()).await
}

/// Attaches with launch-time [`AttachOptions`](veyveytool_games::AttachOptions),
/// patching intro logos early before the normal boot wait when requested.
pub async fn connect_with_options(
    game: Game,
    pid: u32,
    options: veyveytool_games::AttachOptions,
) -> Result<(String, Option<ApplyAttachError>), String> {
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

        let failed = match veyveytool_games::attach_with_options(game, options).await {
            Ok(()) => None,
            Err(error) => Some(error.downcast::<ApplyAttachError>()?),
        };
        attached::detach_if_invalid();
        let label = format!("{} · PID {}", attached::game_version()?, pid);
        Ok::<_, anyhow::Error>((label, failed))
    }
    .await;
    if result.is_err() {
        attached::detach();
    }
    result.map_err(|error| format!("{game}: {error}"))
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
        Command::Value(ValCmd::Phase(_)) => "Name of the phase",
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
            ValCmd::Phase(command) if command.can_get() => command.get().ok()?.to_string(),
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
