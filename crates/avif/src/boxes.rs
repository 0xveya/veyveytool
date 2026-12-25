//! The boxes an AVIF file is made of (ISO/IEC 14496-12), read without ever
//! going past their end.
use anyhow::{Context, Result};

/// What's left to read of a box.
#[derive(Clone, Copy)]
pub(crate) struct Reader<'a>(pub(crate) &'a [u8]);

impl<'a> Reader<'a> {
    pub(crate) fn take(&mut self, bytes: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(bytes).context("it's cut off")?;
        self.0 = rest;
        Ok(taken)
    }

    pub(crate) fn skip(&mut self, bytes: usize) -> Result<()> {
        self.take(bytes).map(|_| ())
    }

    /// A number of up to 8 bytes; one of none is 0.
    pub(crate) fn number(&mut self, bytes: usize) -> Result<u64> {
        let bytes = self.take(bytes)?;
        Ok((bytes.iter()).fold(0, |number, byte| number << 8 | u64::from(*byte)))
    }

    pub(crate) fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub(crate) fn u16(&mut self) -> Result<u16> {
        self.number(2).map(|number| number as u16)
    }

    pub(crate) fn u32(&mut self) -> Result<u32> {
        self.number(4).map(|number| number as u32)
    }

    pub(crate) fn kind(&mut self) -> Result<[u8; 4]> {
        Ok(self.u32()?.to_be_bytes())
    }

    /// The version and flags some boxes start with.
    pub(crate) fn version(&mut self) -> Result<(u8, u32)> {
        let both = self.u32()?;
        Ok(((both >> 24) as u8, both & 0xff_ffff))
    }

    /// The next box, with what's in it.
    fn next_box(&mut self) -> Result<([u8; 4], Reader<'a>)> {
        let size = self.u32()?;
        let kind = self.kind()?;
        let inside = match size {
            0 => self.0.len(),
            1 => usize::try_from(self.number(8)?)?
                .checked_sub(16)
                .context("a box has no room for itself")?,
            size => (size as usize)
                .checked_sub(8)
                .context("a box has no room for itself")?,
        };
        Ok((kind, Reader(self.take(inside)?)))
    }

    /// Every box in here, in order.
    pub(crate) fn boxes(mut self) -> impl Iterator<Item = Result<([u8; 4], Reader<'a>)>> {
        std::iter::from_fn(move || {
            if self.0.is_empty() {
                return None;
            }
            let next = self.next_box();
            if next.is_err() {
                self.0 = &[];
            }
            Some(next)
        })
    }

    /// The first box of this kind.
    pub(crate) fn find(self, wanted: &[u8; 4]) -> Result<Option<Reader<'a>>> {
        for next in self.boxes() {
            let (kind, inside) = next?;
            if kind == *wanted {
                return Ok(Some(inside));
            }
        }
        Ok(None)
    }

    pub(crate) fn need(self, wanted: &[u8; 4]) -> Result<Reader<'a>> {
        self.find(wanted)?
            .with_context(|| format!("it has no {}", wanted.escape_ascii()))
    }
}
