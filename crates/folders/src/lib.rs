//! The user's folders for settings, data, state and caches, or those in a
//! folder of their own if [`HOME`] names one.
#![allow(
    clippy::disallowed_methods,
    reason = "this is what's used instead of them"
)]
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

/// The variable that names a folder to keep everything in. Programs that are
/// started from here get it too, so they use the same one.
pub const HOME: &str = "VEYVEYTOOL_HOME";

/// The folder everything is kept in, if it isn't in the user's own.
#[must_use]
pub fn home() -> Option<PathBuf> {
    let home = std::env::var_os(HOME).filter(|home| !home.is_empty())?;
    Some(std::path::absolute(&home).unwrap_or_else(|_| home.into()))
}

/// Which of the folders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Settings.
    Config,
    /// What the user made.
    Data,
    /// Large data that stays on this computer.
    DataLocal,
    /// Logs and what else is worth keeping, but isn't the user's work.
    State,
    /// What can be made again.
    Cache,
}

impl Kind {
    /// The user's own, whether there's a [`home`] or not.
    #[must_use]
    pub fn users(self) -> Option<PathBuf> {
        match self {
            Self::Config => dirs::config_dir(),
            Self::Data => dirs::data_dir(),
            Self::DataLocal => dirs::data_local_dir(),
            Self::State => dirs::state_dir().or_else(dirs::data_dir),
            Self::Cache => dirs::cache_dir(),
        }
    }

    /// The one in `home`.
    #[must_use]
    pub fn within(self, home: &Path) -> PathBuf {
        home.join(if cfg!(windows) {
            match self {
                Self::Config | Self::Data | Self::State => "roaming",
                Self::DataLocal | Self::Cache => "local",
            }
        } else {
            match self {
                Self::Config => "config",
                Self::Data | Self::DataLocal => "data",
                Self::State => "state",
                Self::Cache => "cache",
            }
        })
    }

    fn dir(self) -> Option<PathBuf> {
        match home() {
            Some(home) => Some(self.within(&home)),
            None => self.users(),
        }
    }
}

#[must_use]
pub fn config_dir() -> Option<PathBuf> {
    Kind::Config.dir()
}

#[must_use]
pub fn data_dir() -> Option<PathBuf> {
    Kind::Data.dir()
}

#[must_use]
pub fn data_local_dir() -> Option<PathBuf> {
    Kind::DataLocal.dir()
}

#[must_use]
pub fn state_dir() -> Option<PathBuf> {
    Kind::State.dir()
}

#[must_use]
pub fn cache_dir() -> Option<PathBuf> {
    Kind::Cache.dir()
}

/// For sockets, where the system has such a folder. Those of a [`home`] are in
/// the system's too, since the path of a socket can't be long.
#[must_use]
pub fn runtime_dir() -> Option<PathBuf> {
    let dir = dirs::runtime_dir()?;
    Some(match home() {
        Some(home) => dir.join(own_name(&home)),
        None => dir,
    })
}

fn own_name(home: &Path) -> String {
    let mut hasher = DefaultHasher::new();
    home.hash(&mut hasher);
    format!("veyveytool-{:08x}", hasher.finish() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Kind; 5] = [
        Kind::Config,
        Kind::Data,
        Kind::DataLocal,
        Kind::State,
        Kind::Cache,
    ];

    #[test]
    fn everything_of_a_home_is_in_it() {
        let home = Path::new("somewhere");
        for kind in ALL {
            assert_eq!(kind.within(home).parent(), Some(home), "{kind:?}");
        }
        // Emptying the caches must not take settings or data along.
        for kind in [Kind::Config, Kind::Data, Kind::State] {
            assert_ne!(kind.within(home), Kind::Cache.within(home), "{kind:?}");
        }
    }

    #[test]
    fn the_sockets_of_two_homes_are_apart_and_their_paths_short() {
        let (one, other) = (own_name(Path::new("/a")), own_name(Path::new("/b")));
        assert_ne!(one, other);
        assert_eq!(one, own_name(Path::new("/a")));
        assert_eq!(one.len(), other.len());
        assert!(one.len() < 24);
    }
}
