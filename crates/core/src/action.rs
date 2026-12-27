use crate::{
    connection::read_value,
    step::{Step, takes_number},
};
use anyhow::{Context, Result, bail, ensure};
use std::str::FromStr;
use veyveytool_game::command_registry::ToggleAction;
use veyveytool_games::{Command, CommandAction, OptCmd};

pub fn template_value(command: &Command) -> Option<&'static str> {
    match command {
        Command::Unit(_) => None,
        Command::Toggle(_) => Some("toggle"),
        _ => Some("VALUE"),
    }
}

pub fn argument(command: &Command) -> Option<&'static str> {
    match command {
        Command::Unit(_) => Some(""),
        Command::Toggle(_) => Some("on|off|toggle"),
        Command::Value(_) | Command::Stat(_) => Some("VALUE"),
        Command::Option(_) => Some("VALUE|off"),
    }
}

/// Checks the value and returns what runs the command with it. Numbers can also
/// be a [`Step`] from the value it has by then.
pub fn prepare(
    command: &'static Command,
    value: Option<String>,
) -> Result<impl FnOnce() -> Result<()>> {
    let step = match value.as_deref() {
        Some(value) if takes_number(command) => Step::parse(value)?,
        _ => None,
    };
    for number in step.into_iter().flat_map(Step::numbers) {
        drop(prepare_value(command, Some(number))?);
    }
    let as_it_is = (step.is_none())
        .then(|| prepare_value(command, value))
        .transpose()?;
    Ok(move || {
        if let Some(as_it_is) = as_it_is {
            return as_it_is();
        }
        let step = step.context("No operation to execute")?;
        let now = read_value(command).context("What it is set to now can't be read")?;
        prepare_value(command, Some(step.from(&now)?))?()
    })
}

fn prepare_value(
    command: &'static Command,
    value: Option<String>,
) -> Result<impl FnOnce() -> Result<()>> {
    use veyveytool_games::ValCmd;
    ensure!(argument(command).is_some(), "This entry has no action");
    ensure!(
        !matches!(command, Command::Unit(_)) || value.is_none(),
        "This command takes no argument"
    );
    let optional = if let Command::Option(OptCmd::F32(_)) = command {
        let input = value.as_deref().context("Supply a value or 'off'")?;
        Some(if input == "off" {
            None
        } else {
            Some(finite(input)?)
        })
    } else {
        match command {
            Command::Value(ValCmd::I32(_)) => validate::<i32>(&value)?,
            Command::Value(ValCmd::U8(_)) => validate::<u8>(&value)?,
            Command::Value(ValCmd::U32(_)) | Command::Stat(_) => validate::<u32>(&value)?,
            Command::Value(ValCmd::U64(_)) => validate::<u64>(&value)?,
            Command::Value(ValCmd::ActArray(_)) => {
                validate::<veyveytool_game::act_array::ActArray>(&value)?
            }
            Command::Value(ValCmd::Phase(_)) => {
                let name = value.as_deref().context("Supply the name of a phase")?;
                ensure!(!name.trim().is_empty(), "Supply the name of a phase");
            }
            Command::Value(ValCmd::F32(_)) => {
                finite(value.as_deref().context("Supply a value")?)?;
            }
            _ => {}
        }
        None
    };
    let action = optional
        .is_none()
        .then(|| CommandAction::get(command, value))
        .transpose()?;
    Ok(move || match (command, optional, action) {
        (Command::Option(OptCmd::F32(command)), Some(value), _) => command.set(value),
        (
            _,
            _,
            Some(CommandAction::Toggle {
                command,
                action: ToggleAction::Toggle,
            }),
        ) => command.set(!command.is()?),
        (_, _, Some(action)) => action.execute(),
        _ => bail!("No operation to execute"),
    })
}

fn validate<T>(value: &Option<String>) -> Result<()>
where
    T: FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    value.as_deref().context("Supply a value")?.parse::<T>()?;
    Ok(())
}

fn finite(input: &str) -> Result<f32> {
    let value: f32 = input.parse()?;
    ensure!(value.is_finite(), "Enter a finite number");
    Ok(value)
}
