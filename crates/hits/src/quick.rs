use crate::{Hit, Step};
use anyhow::{Result, bail};

/// What a hotkey can do to the run that's counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quick {
    Step(Step),
    Undo,
}

impl Quick {
    /// Every form a hotkey can be bound to, and what to call it.
    pub const ALL: [(&str, &str); 8] = [
        ("add", "Add a hit"),
        ("remove", "Remove a hit"),
        ("add-on-the-way", "Add a hit on the way"),
        ("next", "Next split"),
        ("previous", "Previous split"),
        ("undo", "Undo the last hit or split"),
        ("reset", "Start another attempt"),
        ("save-best", "Save the attempt as the best"),
    ];

    pub fn parse(text: &str) -> Result<Self> {
        Ok(Self::Step(
            match text.trim().to_ascii_lowercase().as_str() {
                "add" => Step::Hit(Hit::Any, 1),
                "remove" => Step::Hit(Hit::Any, -1),
                "add-on-the-way" => Step::Hit(Hit::OnTheWay, 1),
                "next" | "split" => Step::Next,
                "previous" | "prev" => Step::Previous,
                "undo" => return Ok(Self::Undo),
                "reset" => Step::Reset,
                "save-best" => Step::SaveBest,
                _ => bail!(
                    "Supply {}, not {text:?}",
                    Self::ALL.map(|(name, _)| name).join("|")
                ),
            },
        ))
    }
}
