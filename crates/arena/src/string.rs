use super::*;

/// A growable UTF-8 string whose bytes live in an [`Arena`].
pub struct ArenaString<'a> {
    bytes: ArenaVec<'a, u8>,
}

impl<'a> ArenaString<'a> {
    #[inline]
    pub fn new_in(arena: &'a Arena) -> Self {
        Self {
            bytes: ArenaVec::new_in(arena),
        }
    }

    #[inline]
    pub fn with_capacity_in(capacity: usize, arena: &'a Arena) -> Self {
        Self {
            bytes: ArenaVec::with_capacity_in(capacity, arena),
        }
    }

    #[inline]
    pub fn from_str_in(s: &str, arena: &'a Arena) -> Self {
        let mut out = Self::with_capacity_in(s.len(), arena);
        out.push_str(s);
        out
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

    #[inline]
    pub fn reserve(&mut self, additional: usize) {
        self.bytes.reserve(additional);
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        // SAFETY: all mutations preserve valid UTF-8.
        unsafe { std::str::from_utf8_unchecked(&self.bytes) }
    }

    #[inline]
    pub fn into_str(self) -> &'a str {
        let slice = self.bytes.leak();
        // SAFETY: all bytes were written as valid UTF-8, and the allocation lives in `'a`.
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

impl AsRef<str> for ArenaString<'_> {
    #[inline]
    fn as_ref(&self) -> &str {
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

impl fmt::Display for ArenaString<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for ArenaString<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl PartialEq<str> for ArenaString<'_> {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for ArenaString<'_> {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}
