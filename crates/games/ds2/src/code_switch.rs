//! Switches for both releases, whose code differs.
pub(crate) use veyveytool_game::code_switch::ensure_known;
use {
    anyhow::Result,
    veyveytool_game::code_switch,
    veyveytool_memory::{address::Address, attached::is_32, sys::sys_error::SysResult},
};

/// The game's own bytes and the ones that change it.
pub(crate) type Bytes = (&'static [u8], &'static [u8]);

pub(crate) struct CodeSwitch {
    pub vanilla: Bytes,
    pub scholar: Bytes,
}

impl CodeSwitch {
    fn here(&self) -> code_switch::CodeSwitch {
        let (original, changed) = if is_32() { self.vanilla } else { self.scholar };
        code_switch::CodeSwitch { original, changed }
    }

    pub fn is(&self, site: impl Address) -> SysResult<bool> {
        self.here().is(site)
    }

    pub fn set(&self, site: impl Address, state: bool) -> Result<()> {
        self.here().set(site, state)
    }
}
