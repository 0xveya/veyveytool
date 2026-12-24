use super::*;

/// A growable UTF-8 string whose bytes live in an [`Arena`].
pub struct ArenaString<'a> {
    bytes: ArenaVec<'a, u8>,
}

impl<'a> ArenaString<'a> {
    pub(super) fn new(mut bytes: ArenaVec<'a, u8>) -> Self {
        bytes.clear();
        Self { bytes }
    }

    #[inline]
    pub fn push_str(&mut self, s: &str) {
        self.bytes.extend_from_slice(s.as_bytes());
    }

    #[inline]
    pub fn push(&mut self, ch: char) {
        let mut buf = [0u8; 4];
        self.push_str(ch.encode_utf8(&mut buf));
    }

    #[inline]
    pub fn clear(&mut self) {
        self.bytes.clear();
    }

    /// Cuts the string off at `len`, which must be between two characters.
    #[inline]
    pub fn truncate(&mut self, len: usize) {
        assert!(self.is_char_boundary(len));
        self.bytes.truncate(len);
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        // SAFETY: only whole strings are added and `truncate` keeps characters whole.
        unsafe { std::str::from_utf8_unchecked(&self.bytes) }
    }

    #[inline]
    pub fn into_str(self) -> &'a str {
        let slice = self.bytes.leak();
        // SAFETY: as in `as_str`, and the allocation lives in `'a`.
        unsafe { std::str::from_utf8_unchecked(slice) }
    }
}

impl Deref for ArenaString<'_> {
    type Target = str;
    #[inline]
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Write for ArenaString<'_> {
    #[inline]
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_str(s);
        Ok(())
    }

    #[inline]
    fn write_char(&mut self, c: char) -> fmt::Result {
        self.push(c);
        Ok(())
    }
}
