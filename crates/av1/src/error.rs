//! Error types for the 8-bit single-threaded AV1 decoder.
use std::error::Error;
use std::fmt::{self, Display, Formatter};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rav1dError {
    NoEntity,
    TryAgain,
    OutOfMemory,
    InvalidArgument,
    OutOfRange,
    UnsupportedBitstream,
    UnsupportedBitDepth,
}

impl Display for Rav1dError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoEntity => write!(f, "entity not found"),
            Self::TryAgain => write!(f, "try again"),
            Self::OutOfMemory => write!(f, "out of memory"),
            Self::InvalidArgument => write!(f, "invalid argument"),
            Self::OutOfRange => write!(f, "out of range"),
            Self::UnsupportedBitstream => write!(f, "unsupported bitstream"),
            Self::UnsupportedBitDepth => write!(f, "only 8-bit AV1 is supported"),
        }
    }
}

impl Error for Rav1dError {}

pub type Rav1dResult<T = ()> = Result<T, Rav1dError>;
