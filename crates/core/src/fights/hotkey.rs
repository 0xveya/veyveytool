//! Recording as a command, for hotkeys, the command line and `veyveytool agent`.
use super::{Action, Status};
use anyhow::{Result, bail};
use veyveytool_fights::record::Mode;
use veyveytool_games::Game;

pub const COMMAND: &str = "record";
/// Argument forms accepted by [`COMMAND`], for `command list`.
pub const ARGUMENT: &str = "toggle|on|off|switch|attempt|practice|retry";

/// The game whose fights can be recorded.
pub const GAME: Game = Game::EldenRing;

/// The forms to offer when binding a hotkey: value and description.
pub static HOTKEYS: [(&str, &str); 2] = [
    ("toggle", "Start or stop recording boss fights"),
    ("switch", "Switch between recording attempts and practice"),
];

/// What `value` asks for while recording goes as in `status`. `None` for no
/// value, which only asks how it is going.
pub fn parse(value: Option<&str>, status: &Status) -> Result<Option<Action>> {
    Ok(Some(match value.map(str::trim) {
        None | Some("") => return Ok(None),
        Some("toggle") => Action::Record(!status.is_on()),
        Some("on") => Action::Record(true),
        Some("off") => Action::Record(false),
        Some("switch") => Action::Mode(match status.mode {
            Mode::Attempt => Mode::Practice,
            Mode::Practice => Mode::Attempt,
        }),
        Some("attempt") => Action::Mode(Mode::Attempt),
        Some("practice") => Action::Mode(Mode::Practice),
        Some("retry") => Action::Retry,
        Some(other) => bail!("record {other}: use {}", ARGUMENT.replace('|', ", ")),
    }))
}

/// How recording goes, in a few words for someone who only sees the game, and
/// whether it is a problem.
pub fn announcement(status: &Status) -> (String, bool) {
    if let Some(problem) = status.problem() {
        return (problem.clone(), true);
    }
    let on = if status.is_on() { "on" } else { "off" };
    let mode = match status.mode {
        Mode::Attempt => "attempts",
        Mode::Practice => "practice",
    };
    (format!("Recording {on} · {mode}"), false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fights::State;

    #[test]
    fn toggles_go_by_how_recording_goes() {
        let off = Status::default();
        let on = Status {
            state: State::NoGame,
            mode: Mode::Practice,
            ..Status::default()
        };
        let of = |value, status| parse(Some(value), status).unwrap().unwrap();
        assert_eq!(of("toggle", &off), Action::Record(true));
        // Waiting for the game counts as on.
        assert_eq!(of("toggle", &on), Action::Record(false));
        assert_eq!(of("switch", &off), Action::Mode(Mode::Practice));
        assert_eq!(of("switch", &on), Action::Mode(Mode::Attempt));
        for (value, _) in HOTKEYS {
            assert!(parse(Some(value), &off).is_ok(), "{value} can be bound");
        }
        assert!(parse(Some("pause"), &off).is_err());
    }
}
