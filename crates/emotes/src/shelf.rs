//! The pictures in use, as files named after their ids.
use anyhow::{Context, Result, ensure};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};
use veyveytool_avif::{Avif, MAX_BYTES};
use veyveytool_icons::PictureId;

#[derive(Clone, Debug)]
pub struct Shelf {
    folder: PathBuf,
}

/// The file, or an error if it's bigger than any picture may be.
fn read(path: &Path) -> Result<Vec<u8>> {
    let file = std::fs::File::open(path).with_context(|| format!("Open {}", path.display()))?;
    let mut picture = Vec::new();
    let limit = MAX_BYTES as u64 + 1;
    (file.take(limit).read_to_end(&mut picture))
        .with_context(|| format!("Read {}", path.display()))?;
    ensure!(picture.len() <= MAX_BYTES, "The picture is too big");
    Ok(picture)
}

impl Shelf {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    fn file(&self, id: &PictureId) -> PathBuf {
        self.folder.join(format!("{}.avif", id.as_str()))
    }

    pub fn has(&self, id: &PictureId) -> bool {
        self.file(id).is_file()
    }

    pub fn read(&self, id: &PictureId) -> Result<Avif> {
        Avif::read(read(&self.file(id))?)
    }

    /// Keeps a picture if all of it can be shown, whole or not at all.
    pub fn keep(&self, id: &PictureId, picture: &[u8]) -> Result<()> {
        Avif::read(picture)?.check()?;
        std::fs::create_dir_all(&self.folder)
            .with_context(|| format!("Create {}", self.folder.display()))?;
        let mut file = tempfile::NamedTempFile::new_in(&self.folder)?;
        file.write_all(picture)?;
        file.as_file().sync_all()?;
        file.persist(self.file(id)).context("Keep the picture")?;
        Ok(())
    }

    /// Keeps a copy of someone's own picture.
    pub fn keep_own(&self, path: &Path) -> Result<PictureId> {
        let picture = read(path)?;
        let id = PictureId::own(&picture);
        if !self.has(&id) {
            self.keep(&id, &picture)?;
        }
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOVING: &[u8] = include_bytes!("../../avif/tests/files/moving.avif");

    fn files(shelf: &Shelf) -> usize {
        std::fs::read_dir(&shelf.folder).map_or(0, Iterator::count)
    }

    #[test]
    fn only_what_can_be_shown_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(dir.path().join("emotes"));
        let id = PictureId::emote("01F6MQ33FG000FFJ97ZB8MWV52").unwrap();
        assert!(shelf.keep(&id, b"<html>").is_err());
        assert!(shelf.keep(&id, &MOVING[..MOVING.len() - 9]).is_err());
        assert!(!shelf.has(&id));
        assert!(shelf.read(&id).is_err());
        shelf.keep(&id, MOVING).unwrap();
        assert!(shelf.has(&id));
        assert!(shelf.read(&id).unwrap().moves());
        // Nothing half-written stays behind.
        assert_eq!(files(&shelf), 1);
    }

    #[test]
    fn own_pictures_are_copied_once_and_only_avif() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(dir.path().join("emotes"));
        let own = dir.path().join("own.png");
        // What it is counts, not its name.
        std::fs::write(&own, MOVING).unwrap();
        let id = shelf.keep_own(&own).unwrap();
        assert_eq!(shelf.keep_own(&own).unwrap(), id);
        assert_eq!(files(&shelf), 1);
        std::fs::write(&own, b"\x89PNG").unwrap();
        let error = shelf.keep_own(&own).unwrap_err().to_string();
        assert_eq!(error, "It has to be an AVIF picture");
        let file = std::fs::File::create(&own).unwrap();
        file.set_len(MAX_BYTES as u64 * 1000).unwrap();
        let error = shelf.keep_own(&own).unwrap_err().to_string();
        assert_eq!(error, "The picture is too big");
        assert_eq!(files(&shelf), 1);
    }
}
