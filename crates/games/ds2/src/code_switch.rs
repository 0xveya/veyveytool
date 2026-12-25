//! Switches that change a few bytes of the game's code, and only when the
//! bytes there are the ones they know.
use {
    anyhow::{Result, ensure},
    veyveytool_memory::{
        address::{Address, Pointer},
        attached::is_32,
        sys::{read, sys_error::SysResult, write_bytes},
    },
};

/// The game's own bytes and the ones that change it.
pub(crate) type Bytes = (&'static [u8], &'static [u8]);

pub(crate) struct CodeSwitch {
    pub vanilla: Bytes,
    pub scholar: Bytes,
}

impl CodeSwitch {
    const fn bytes(&self, vanilla: bool) -> Bytes {
        if vanilla { self.vanilla } else { self.scholar }
    }

    pub fn is(&self, site: impl Address) -> SysResult<bool> {
        has(site.ptr(), self.bytes(is_32()).1)
    }

    pub fn set(&self, site: impl Address, state: bool) -> Result<()> {
        let (original, changed) = self.bytes(is_32());
        let site = site.ptr();
        ensure_known(site, &[original, changed])?;
        Ok(write_bytes(site, if state { changed } else { original })?)
    }
}

fn has(site: Pointer, bytes: &[u8]) -> SysResult<bool> {
    Ok(&read::<[u8; 16]>(site)?[..bytes.len()] == bytes)
}

/// An error when none of `known` is at `site`.
pub(crate) fn ensure_known(site: impl Address, known: &[&[u8]]) -> Result<()> {
    let now = read::<[u8; 16]>(site)?;
    ensure!(
        known.iter().any(|bytes| now.starts_with(bytes)),
        "This version of the game doesn't have it"
    );
    Ok(())
}
