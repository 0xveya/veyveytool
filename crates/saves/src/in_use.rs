//! Which of its save files a game writes to. There's one per Steam account,
//! and mods such as Seamless Co-op have their own beside it.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// Loading a save writes the chosen file too. That's this quick.
const LOADING: Duration = Duration::from_secs(3);

/// A save file, and when it was last written.
pub type Written = (PathBuf, SystemTime);

/// Remembers when the game itself last wrote to each of its files.
#[derive(Debug, Default)]
pub struct InUse(HashMap<PathBuf, Seen>);

#[derive(Clone, Copy, Debug)]
struct Seen {
    written: SystemTime,
    /// The same, unless that was a save being loaded.
    by_game: SystemTime,
}

impl InUse {
    /// The file the game wrote to after the `chosen` one, if there's such.
    /// `loaded` is when a save was last loaded over the chosen one.
    pub fn elsewhere(
        &mut self,
        chosen: &Path,
        files: Vec<Written>,
        loaded: Option<SystemTime>,
    ) -> Option<Written> {
        let written = chosen.metadata().and_then(|file| file.modified()).ok();
        let written = written.unwrap_or(SystemTime::UNIX_EPOCH);
        let loaded = loaded.filter(|at| is_near(*at, written));
        let used = self.by_game(chosen, written, loaded.is_some());
        let same = |file: &Path| match (file.canonicalize(), chosen.canonicalize()) {
            (Ok(file), Ok(chosen)) => file == chosen,
            _ => file == chosen,
        };
        (files.into_iter())
            .filter(|(file, _)| !same(file))
            .map(|(file, written)| {
                let at = self.by_game(&file, written, false);
                (file, at)
            })
            .filter(|(_, at)| *at > used)
            .max_by_key(|(_, at)| *at)
    }

    fn by_game(&mut self, file: &Path, written: SystemTime, is_load: bool) -> SystemTime {
        let new = Seen {
            written,
            by_game: written,
        };
        let seen = self.0.entry(file.to_owned()).or_insert(new);
        if seen.written != written {
            *seen = Seen {
                written,
                by_game: if is_load { seen.by_game } else { written },
            };
        }
        seen.by_game
    }
}

fn is_near(a: SystemTime, b: SystemTime) -> bool {
    a.duration_since(b)
        .unwrap_or_else(|earlier| earlier.duration())
        < LOADING
}

#[cfg(test)]
mod tests {
    use super::InUse;
    use std::{
        fs::File,
        path::PathBuf,
        time::{Duration, SystemTime},
    };

    #[test]
    fn the_file_the_game_wrote_last_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let start = SystemTime::now() - Duration::from_secs(1000);
        let at = |seconds| start + Duration::from_secs(seconds);
        let write = |name: &str, seconds| -> PathBuf {
            let path = dir.path().join(name);
            let file = File::create(&path).unwrap();
            file.set_modified(at(seconds)).unwrap();
            path
        };
        let chosen = write("a", 100);
        let other = write("b", 200);
        let mut game = InUse::default();
        let files = |seconds| vec![(chosen.clone(), at(100)), (other.clone(), at(seconds))];
        assert_eq!(game.elsewhere(&chosen, files(50), None), None);
        assert_eq!(
            game.elsewhere(&chosen, files(200), None),
            Some((other.clone(), at(200)))
        );
        // A save loaded over the chosen file isn't the game using it.
        write("a", 300);
        let loaded = Some(at(301));
        assert!(game.elsewhere(&chosen, files(200), loaded).is_some());
        // Nor is it after another one was chosen.
        let both = vec![(chosen.clone(), at(300)), (other.clone(), at(200))];
        assert_eq!(game.elsewhere(&other, both, loaded), None);
        // The game saving there later is.
        write("a", 400);
        assert_eq!(game.elsewhere(&chosen, files(200), loaded), None);
        // A file that's gone is never the right one.
        std::fs::remove_file(&chosen).unwrap();
        assert!(game.elsewhere(&chosen, files(200), None).is_some());
    }
}
