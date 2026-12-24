//! [`fontdb`](scanning), with the system's fonts taken from fontconfig on Linux.
//!
//! fontdb opens and parses every installed font. The app does that before its
//! window opens: with a few thousand fonts it took almost five seconds after a
//! restart, and as long again to compare weights for the first line of text.
//! fontconfig keeps the same facts in a cache.
//!
//! Everything else is fontdb's own.
#[cfg(target_os = "linux")]
mod installed;

pub use scanning::*;
use std::ops::{Deref, DerefMut};
#[cfg(target_os = "linux")]
use std::{collections::HashSet, sync::Arc};

/// A font's file, shared by its faces.
#[cfg(target_os = "linux")]
type SharedData = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// fontdb's database, except that nothing opens the system's fonts to list or
/// compare them.
#[derive(Clone, Debug, Default)]
pub struct Database {
    fonts: scanning::Database,
    /// The system's fonts that come in one weight.
    #[cfg(target_os = "linux")]
    fixed: HashSet<ID>,
    /// Whether fonts are read through shared mappings, as cosmic-text does.
    /// See [`with_face_data`](Self::with_face_data).
    #[cfg(target_os = "linux")]
    shares: bool,
}

impl Database {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(feature = "fs")]
    pub fn load_system_fonts(&mut self) {
        #[cfg(target_os = "linux")]
        if let Some(faces) = installed::faces() {
            for (face, is_variable) in faces {
                let id = self.fonts.push_face_info(face);
                if !is_variable {
                    self.fixed.insert(id);
                }
            }
            return;
        }
        self.fonts.load_system_fonts();
    }
}

#[cfg(all(target_os = "linux", feature = "memmap"))]
impl Database {
    /// Calls `look` with the file of a face and its place in there.
    ///
    /// cosmic-text shares the files of the fonts it uses first. It then calls
    /// this for every face of another weight than the text's, only to find out
    /// whether the font is variable. For fonts known not to be, the answer is
    /// `None` without opening them.
    pub fn with_face_data<P, T>(&self, id: ID, look: P) -> Option<T>
    where
        P: FnOnce(&[u8], u32) -> T,
    {
        let is_file = |face: &FaceInfo| matches!(face.source, Source::File(_));
        if self.shares && self.fixed.contains(&id) && self.face(id).is_some_and(is_file) {
            return None;
        }
        self.fonts.with_face_data(id, look)
    }

    /// Maps the file of a face for as long as the database lives.
    ///
    /// # Safety
    /// Nothing may change the file meanwhile.
    pub unsafe fn make_shared_face_data(&mut self, id: ID) -> Option<(SharedData, u32)> {
        self.shares = true;
        // SAFETY: the caller keeps the same promise.
        unsafe { self.fonts.make_shared_face_data(id) }
    }
}

impl Deref for Database {
    type Target = scanning::Database;

    fn deref(&self) -> &Self::Target {
        &self.fonts
    }
}

impl DerefMut for Database {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.fonts
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn only_variable_fonts_are_opened_to_compare_weights() {
        let mut database = Database::new();
        database.load_system_fonts();
        let Some(&fixed) = database.fixed.iter().next() else {
            return;
        };
        let read = |database: &Database, id| database.with_face_data(id, |data, _| data.len());
        assert!(read(&database, fixed).is_some(), "SVG text reads files");

        let used = database.faces().map(|face| face.id).find(|id| *id != fixed);
        let Some(used) = used else { return };
        // SAFETY: nothing changes installed fonts during the test.
        assert!(unsafe { database.make_shared_face_data(used) }.is_some());
        assert!(read(&database, used).is_some(), "the font in use");
        let same_file =
            matches!(database.face(fixed), Some(face) if !matches!(face.source, Source::File(_)));
        assert_eq!(read(&database, fixed).is_some(), same_file);
        for face in database
            .faces()
            .filter(|face| !database.fixed.contains(&face.id))
        {
            assert!(read(&database, face.id).is_some(), "variable: {face:?}");
        }
    }
}
