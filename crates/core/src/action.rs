use anyhow::{Context, Result, bail, ensure};
use std::str::FromStr;
use veyveytool_game::command_registry::ToggleAction;
use veyveytool_games::{Command, CommandAction, OptCmd};

pub fn template_value(command: &Command) -> Option<&'static str> {
    match command {
        Command::Unit(_) | Command::Empty(_) => None,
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
        Command::Empty(_) => None,
    }
}

pub fn prepare(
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
