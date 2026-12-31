//! Who is in a save file, read from the file itself.
//!
//! Only Elden Ring's can be read as they are; the other games encrypt theirs.
use std::{
    cell::RefCell,
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Character {
    pub name: String,
    pub level: u32,
    /// In seconds.
    pub play_time: u32,
}

/// Everyone in a save.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Characters {
    pub all: Vec<Character>,
    /// Which of them was played last.
    last: Option<usize>,
}

/// Elden Ring: where the title screen's data is in the file, and in there the
/// slot that was played last, a flag for each slot and what "Load Game" shows
/// of each. Compared in over 300 saves of one player.
const MENU: u64 = 0x190_03a0;
const LAST: usize = 0x1344;
const USED: usize = 0x1964;
const SLOTS: usize = 10;
const FIRST: usize = USED + SLOTS;
const EACH: usize = 0x24c;
const NAME: usize = 32;
const LEVEL: usize = 34;
const PLAY_TIME: usize = 38;
const MOST_LEVELS: u32 = 713;

impl Characters {
    /// `None` if the game's saves can't be read, or this isn't one.
    pub fn read(game: &str, file: &Path) -> Option<Self> {
        if game != "elden-ring" {
            return None;
        }
        let mut file = File::open(file).ok()?;
        let mut magic = [0; 4];
        file.read_exact(&mut magic).ok()?;
        if &magic != b"BND4" {
            return None;
        }
        let mut menu = vec![0; FIRST + SLOTS * EACH];
        file.seek(SeekFrom::Start(MENU)).ok()?;
        file.read_exact(&mut menu).ok()?;
        Self::parse(&menu)
    }

    fn parse(menu: &[u8]) -> Option<Self> {
        let last = usize::from(*menu.get(LAST)?);
        let mut found = Self::default();
        for slot in 0..SLOTS {
            match menu.get(USED + slot)? {
                0 => continue,
                1 => {}
                // The layout is another one.
                _ => return None,
            }
            let about = menu.get(FIRST + slot * EACH..)?.get(..EACH)?;
            let number = |at: usize| {
                let bytes = about[at..at + 4].try_into().expect("four bytes");
                u32::from_le_bytes(bytes)
            };
            let units: Vec<u16> = (about[..NAME].as_chunks::<2>().0.iter())
                .map(|unit| u16::from_le_bytes(*unit))
                .take_while(|unit| *unit != 0)
                .collect();
            let level = number(LEVEL);
            if level > MOST_LEVELS {
                return None;
            }
            if slot == last {
                found.last = Some(found.all.len());
            }
            found.all.push(Character {
                name: String::from_utf16(&units).ok()?,
                level,
                play_time: number(PLAY_TIME),
            });
        }
        Some(found)
    }

    pub fn last(&self) -> Option<&Character> {
        self.all.get(self.last?)
    }

    pub fn named(&self, name: &str) -> Option<&Character> {
        // Several can have one name; then it's the one that was played.
        (self.last().filter(|last| last.name == name))
            .or_else(|| self.all.iter().find(|one| one.name == name))
    }
}

type Known = (Option<SystemTime>, u64, Option<Arc<Characters>>);

/// What was read, until a file changes.
#[derive(Default)]
pub(crate) struct Cache(RefCell<HashMap<PathBuf, Known>>);

impl Cache {
    pub fn read(&self, game: &str, file: &Path) -> Option<Arc<Characters>> {
        let about = file.metadata().ok()?;
        let (changed, size) = (about.modified().ok(), about.len());
        let mut cache = self.0.borrow_mut();
        if let Some((at, of, found)) = cache.get(file)
            && (*at, *of) == (changed, size)
        {
            return found.clone();
        }
        let found = Characters::read(game, file).map(Arc::new);
        cache.insert(file.to_owned(), (changed, size, found.clone()));
        found
    }
}

/// Makes a save with these characters by their slots, for tests and the demo.
/// Each has a name, a level and a play time.
#[doc(hidden)]
pub fn invent(
    file: &Path,
    characters: &[(usize, &str, u32, u32)],
    last: u8,
) -> std::io::Result<()> {
    let mut menu = vec![0; FIRST + SLOTS * EACH];
    menu[LAST] = last;
    for (slot, name, level, play_time) in characters {
        menu[USED + slot] = 1;
        let about = &mut menu[FIRST + slot * EACH..][..EACH];
        for (unit, at) in name
            .encode_utf16()
            .zip(about[..NAME].as_chunks_mut::<2>().0)
        {
            *at = unit.to_le_bytes();
        }
        about[LEVEL..][..4].copy_from_slice(&level.to_le_bytes());
        about[PLAY_TIME..][..4].copy_from_slice(&play_time.to_le_bytes());
    }
    let mut file = File::create(file)?;
    file.write_all(b"BND4")?;
    file.seek(SeekFrom::Start(MENU))?;
    file.write_all(&menu)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_character_that_was_played_is_known() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ER0000.sl2");
        let two = [(0, "Alva", 150, 3600), (4, "Ranni ♥", 9, 12)];
        invent(&file, &two, 4).unwrap();
        let read = Characters::read("elden-ring", &file).unwrap();
        assert_eq!(read.all.len(), 2);
        let last = read.last().unwrap();
        assert_eq!(
            (&*last.name, last.level, last.play_time),
            ("Ranni ♥", 9, 12)
        );
        assert_eq!(read.named("Alva").unwrap().level, 150);
        assert_eq!(read.named("Melina"), None);
        assert_eq!(Characters::read("dark-souls-3", &file), None);
    }

    #[test]
    fn other_files_have_nobody() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a");
        for bytes in [b"BND4".to_vec(), vec![0; 40_000_000]] {
            std::fs::write(&file, bytes).unwrap();
            assert_eq!(Characters::read("elden-ring", &file), None);
        }
        invent(&file, &[(1, "A", 900, 1)], 1).unwrap();
        assert_eq!(Characters::read("elden-ring", &file), None);
        assert_eq!(Characters::read("elden-ring", dir.path()), None);
        // Nobody was made yet.
        invent(&file, &[], 0).unwrap();
        let read = Characters::read("elden-ring", &file).unwrap();
        assert!(read.all.is_empty() && read.last().is_none());
    }

    #[test]
    fn a_file_that_changed_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ER0000.sl2");
        let cache = Cache::default();
        let level = |level| {
            invent(&file, &[(0, "A", level, 1)], 0).unwrap();
            // Written within one tick of the clock otherwise.
            let at = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(level.into());
            (File::options().write(true).open(&file).unwrap())
                .set_modified(at)
                .unwrap();
            let read = cache.read("elden-ring", &file).unwrap();
            read.last().unwrap().level
        };
        assert_eq!((level(3), level(4)), (3, 4));
    }
}
