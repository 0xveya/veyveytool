//! The licences of the software and data inside the published binaries.
use std::io::{self, Write};

/// One text for the app and its setup. Builds without `VEYVEYTOOL_NOTICES`
/// only say how to make it.
pub const TEXT: &str = include_str!(concat!(env!("OUT_DIR"), "/notices.txt"));

/// Prints [`TEXT`]. A reader that stops early, like `head`, isn't an error.
pub fn print() -> io::Result<()> {
    match io::stdout().lock().write_all(TEXT.as_bytes()) {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        done => done,
    }
}
