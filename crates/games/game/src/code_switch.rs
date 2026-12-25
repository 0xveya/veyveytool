//! Switches that change a few bytes of the game's code, and only when the
//! bytes there are the ones they know.
use {
    anyhow::{Result, ensure},
    veyveytool_memory::{
        address::Address,
        sys::{read, sys_error::SysResult, write_bytes},
    },
};

/// The most bytes a switch looks at.
const MOST: usize = 0x20;

/// The game's own bytes and the ones that change it.
#[derive(Clone, Copy)]
pub struct CodeSwitch {
    pub original: &'static [u8],
    pub changed: &'static [u8],
}

impl CodeSwitch {
    pub fn is(&self, site: impl Address) -> SysResult<bool> {
        Ok(read::<[u8; MOST]>(site)?.starts_with(self.changed))
    }

    pub fn set(&self, site: impl Address, state: bool) -> Result<()> {
        let site = site.ptr();
        ensure_known(site, &[self.original, self.changed])?;
        let bytes = if state { self.changed } else { self.original };
        Ok(write_bytes(site, bytes)?)
    }
}

/// An error when none of `known` is at `site`.
pub fn ensure_known(site: impl Address, known: &[&[u8]]) -> Result<()> {
    let now = read::<[u8; MOST]>(site)?;
    ensure!(
        known.iter().any(|bytes| now.starts_with(bytes)),
        "This version of the game doesn't have it"
    );
    Ok(())
}

/// A switch in the numbers of an instruction, for games whose versions keep
/// what it works on in other places.
#[derive(Clone, Copy)]
pub struct NumberSwitch {
    /// What the instruction starts with.
    pub opcode: &'static [u8],
    /// Where the numbers are.
    pub at: &'static [usize],
    pub original: u8,
    pub changed: u8,
}

impl NumberSwitch {
    fn numbers(&self, site: impl Address) -> SysResult<Option<Vec<u8>>> {
        let code = read::<[u8; MOST]>(site)?;
        let is_known = code.starts_with(self.opcode);
        Ok(is_known.then(|| self.at.iter().map(|at| code[*at]).collect()))
    }

    pub fn is(&self, site: impl Address) -> SysResult<bool> {
        let numbers = self.numbers(site)?;
        Ok(numbers.is_some_and(|numbers| numbers.iter().all(|now| *now == self.changed)))
    }

    pub fn set(&self, site: impl Address, state: bool) -> Result<()> {
        let site = site.ptr();
        let is_known = |now: &u8| [self.original, self.changed].contains(now);
        ensure!(
            (self.numbers(site)?).is_some_and(|numbers| numbers.iter().all(is_known)),
            "This version of the game doesn't have it"
        );
        let number = if state { self.changed } else { self.original };
        for at in self.at {
            write_bytes(site + *at as u64, &[number])?;
        }
        Ok(())
    }
}
