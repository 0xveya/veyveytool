use crate::{Hit, Step};
use anyhow::{Result, bail};

/// What a hotkey can do to the run that's counted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Quick {
    Step(Step),
    Undo,
    /// Leave the game's hits and splits alone, or count them again.
    Pause,
    /// Start or stop the time by hand.
    Timer(TimerAction),
    /// Count in another run.
    Run(To),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerAction {
    Toggle,
    Start,
    Pause,
}

impl TimerAction {
    pub fn running(self, was_running: bool) -> bool {
        match self {
            Self::Toggle => !was_running,
            Self::Start => true,
            Self::Pause => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum To {
    Next,
    Previous,
    /// By its name or key.
    Named(String),
}

impl Quick {
    /// Every form a hotkey can be bound to, and what to call it.
    pub const ALL: [(&str, &str); 15] = [
        ("add", "Add a hit"),
        ("remove", "Remove a hit"),
        ("add-on-the-way", "Add a hit on the way"),
        ("remove-on-the-way", "Remove a hit on the way"),
        ("next", "Next split"),
        ("previous", "Previous split"),
        ("undo", "Undo the last hit or split"),
        ("reset", "Start another attempt"),
        ("save-best", "Save the attempt as the best"),
        ("pause", "Pause the counting, to practice"),
        ("timer", "Start or stop the time"),
        ("start-timer", "Start the timer"),
        ("pause-timer", "Pause the timer"),
        ("next-run", "Next run"),
        ("previous-run", "Previous run"),
    ];

    /// One of [`ALL`](Self::ALL), or `run` with the name of one.
    pub fn parse(text: &str) -> Result<Self> {
        if let Some(name) = text.trim().strip_prefix("run ") {
            return Ok(Self::Run(To::Named(name.trim().to_owned())));
        }
        Ok(Self::Step(
            match text.trim().to_ascii_lowercase().as_str() {
                "add" => Step::Hit(Hit::Any, 1),
                "remove" => Step::Hit(Hit::Any, -1),
                "add-on-the-way" => Step::Hit(Hit::OnTheWay, 1),
                "remove-on-the-way" => Step::Hit(Hit::OnTheWay, -1),
                "next" | "split" => Step::Next,
                "previous" | "prev" => Step::Previous,
                "undo" => return Ok(Self::Undo),
                "pause" => return Ok(Self::Pause),
                "timer" => return Ok(Self::Timer(TimerAction::Toggle)),
                "start-timer" => return Ok(Self::Timer(TimerAction::Start)),
                "pause-timer" => return Ok(Self::Timer(TimerAction::Pause)),
                "reset" => Step::Reset,
                "save-best" => Step::SaveBest,
                "next-run" => return Ok(Self::Run(To::Next)),
                "previous-run" => return Ok(Self::Run(To::Previous)),
                _ => bail!(
                    "Supply {}|run NAME, not {text:?}",
                    Self::ALL.map(|(name, _)| name).join("|")
                ),
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separate_timer_keys_never_toggle() {
        for (name, expected) in [("start-timer", true), ("pause-timer", false)] {
            let Quick::Timer(action) = Quick::parse(name).unwrap() else {
                panic!()
            };
            for running in [true, false] {
                assert_eq!(action.running(running), expected);
            }
        }
    }
}
