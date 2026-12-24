use std::{error::Error, fmt::Display};

/// The options that couldn't be applied. The game is attached all the same.
#[derive(Debug, Clone)]
pub struct ApplyAttachError {
    pub options: Vec<&'static str>,
}

impl Error for ApplyAttachError {}

impl Display for ApplyAttachError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Attached, but these attach options failed: {}. errors.log says why",
            self.options.join(", ")
        )
    }
}
