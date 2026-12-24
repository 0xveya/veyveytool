use std::{fmt::Display, fs, path::PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum AppDataError {
    Env(std::env::VarError),
    Io(std::io::ErrorKind),
    Serialize(toml::ser::Error),
    Deserialize(toml::de::Error),
}

/// Where attach options, the event log and `errors.log` live:
/// `$XDG_STATE_HOME/veyveytool` (default `~/.local/state/veyveytool`) or
/// `%APPDATA%\veyveytool`. A folder left by older builds under the `gubtool`
/// name is moved over once within the same state directory.
pub fn app_data_dir() -> Result<PathBuf, AppDataError> {
    #[cfg(windows)]
    let base = PathBuf::from(std::env::var("APPDATA")?);

    #[cfg(unix)]
    let base = match std::env::var_os("XDG_STATE_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(std::env::var("HOME")?)
            .join(".local")
            .join("state"),
    };

    state_dir(&base)
}

// IPC can create the new directory before the first settings read. Migrate
// within this state root only, and never replace files from a newer build.
fn state_dir(base: &std::path::Path) -> Result<PathBuf, AppDataError> {
    let dir = base.join("veyveytool");
    let old = base.join("gubtool");
    fs::create_dir_all(&dir)?;
    if old.is_dir() {
        for name in ["attach_options.toml", "errors.log", "event_logs"] {
            let source = old.join(name);
            let dest = dir.join(name);
            if source.try_exists()?
                && !dest.try_exists()?
                && let Err(err) = fs::rename(&source, &dest)
                && !dest.try_exists()?
            {
                return Err(err.into());
            }
        }
        // Keep any conflicting files in the old directory.
        let _ = fs::remove_dir(old);
    }
    Ok(dir)
}

const MAX_LINES: usize = 500;

pub fn log_error(err: &impl Display) -> Result<(), AppDataError> {
    let msg = err.to_string();
    let log_path = app_data_dir()?.join("errors.log");

    let contents = if log_path.exists() {
        fs::read_to_string(&log_path)?
    } else {
        String::new()
    };

    let mut lines: Vec<&str> = contents.lines().collect();

    if lines.last() == Some(&msg.as_str()) {
        return Ok(());
    }

    lines.push(&msg);

    let lines = if lines.len() > MAX_LINES {
        &lines[lines.len() - MAX_LINES..]
    } else {
        &lines[..]
    };

    fs::write(&log_path, lines.join("\n") + "\n")?;
    Ok(())
}

/// Note in `errors.log` that `what` failed, for work nobody waits for.
pub fn log_failed<E: Display>(what: &str, result: Result<(), E>) {
    if let Err(error) = result {
        // Without a log there is nowhere left to say it.
        let _ = log_error(&format!("{what}: {error}"));
    }
}

impl From<std::env::VarError> for AppDataError {
    fn from(err: std::env::VarError) -> Self {
        Self::Env(err)
    }
}

impl From<std::io::Error> for AppDataError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.kind())
    }
}

impl From<toml::ser::Error> for AppDataError {
    fn from(err: toml::ser::Error) -> Self {
        Self::Serialize(err)
    }
}

impl From<toml::de::Error> for AppDataError {
    fn from(err: toml::de::Error) -> Self {
        Self::Deserialize(err)
    }
}

impl std::error::Error for AppDataError {}

impl Display for AppDataError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Env(err) => write!(f, "Env error: {}", err),
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::Serialize(err) => write!(f, "Serialize error: {err}"),
            Self::Deserialize(err) => write!(f, "Deserialize error: {err}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migrates_settings_even_when_ipc_started_first() {
        let base = std::env::temp_dir().join(format!("veyveytool-migrate-{}", std::process::id()));
        fs::create_dir(&base).unwrap();
        let old = base.join("gubtool");
        let new = base.join("veyveytool");
        fs::create_dir(&old).unwrap();
        fs::create_dir_all(new.join("residents")).unwrap();
        fs::write(old.join("attach_options.toml"), "original").unwrap();
        fs::write(old.join("errors.log"), "old").unwrap();
        fs::write(new.join("errors.log"), "new").unwrap();
        assert_eq!(state_dir(&base).unwrap(), new);
        assert_eq!(
            fs::read_to_string(new.join("attach_options.toml")).unwrap(),
            "original"
        );
        assert_eq!(fs::read_to_string(new.join("errors.log")).unwrap(), "new");
        assert_eq!(fs::read_to_string(old.join("errors.log")).unwrap(), "old");
        fs::remove_dir_all(base).unwrap();
    }
}
