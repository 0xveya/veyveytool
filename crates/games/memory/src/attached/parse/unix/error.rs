use {
    crate::{pe::error::ParsePeError, sys::Pid},
    std::fmt::Display,
};

#[derive(Debug, Clone)]
pub enum ParseError {
    ScanMaps {
        pid: Pid,
        error_kind: Option<std::io::ErrorKind>,
    },
    ExeNotFound {
        pid: Pid,
        error_kind: Option<std::io::ErrorKind>,
    },
    ParsePe {
        error: ParsePeError,
    },
    MatchExecutableSize {
        size: u64,
    },
    MatchProductVersion {
        product_version: (u16, u16, u16),
    },
    ParseCusa {
        error_kind: Option<std::io::ErrorKind>,
    },
}

impl std::error::Error for ParseError {}

impl Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ScanMaps { pid, error_kind } => {
                if let Some(error_kind) = error_kind {
                    write!(f, "Could not read /proc/{pid}/maps: {error_kind}")
                } else {
                    write!(f, ".exe not found in /proc/{pid}/maps")
                }
            }
            Self::ExeNotFound { pid, error_kind } => {
                if let Some(error_kind) = error_kind {
                    write!(f, "Could not read /proc/{pid}/environ: {error_kind}")
                } else {
                    write!(
                        f,
                        "Environment variable PWD not found in /proc/{pid}/environ"
                    )
                }
            }
            Self::ParsePe { error } => write!(f, "{error}"),
            Self::MatchExecutableSize { size } => write!(
                f,
                "Could not match Dark Souls Remastered executable size ({size} bytes)"
            ),
            Self::MatchProductVersion {
                product_version: (major, minor, patch),
            } => {
                write!(
                    f,
                    "Could not match product version ({major}, {minor}, {patch})"
                )
            }
            Self::ParseCusa { error_kind } => {
                let s = match error_kind {
                    Some(e) => format!("Could not open cmdline: {e}"),
                    None => "No valid CUSA id in cmdline".to_string(),
                };
                write!(f, "{s}")
            }
        }
    }
}

impl From<ParsePeError> for ParseError {
    fn from(value: ParsePeError) -> Self {
        Self::ParsePe { error: value }
    }
}
