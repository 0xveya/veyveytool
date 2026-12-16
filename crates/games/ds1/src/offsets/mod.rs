//! Module RVAs from SilkySouls (Shilkey), see ../resources/LICENSE.SilkySouls.
use veyveytool_memory::{
    address::Pointer,
    attached,
    game_version::{DarkSouls1Version, Game},
    sys::sys_error::{SysError, SysResult},
};

veyveytool_game_macros::addresses!("src/offsets/versions.tsv");

impl Offset {
    pub fn get(self) -> SysResult<Pointer> {
        crate::mem::ensure_game()?;
        let version = attached::version::<DarkSouls1Version>().ok_or(SysError::NotAttached)?;
        let rva = self.rva(version);
        if rva == 0 {
            return Err(SysError::UnsupportedFeature {
                feature: "DSR boss home pose",
            });
        }
        Ok(Pointer::new(
            attached::module_base() + rva,
            Some(Game::DarkSouls1),
        ))
    }
}

pub(crate) fn old_layout() -> bool {
    matches!(
        attached::version::<DarkSouls1Version>(),
        Some(
            DarkSouls1Version::Version1_0_1_0
                | DarkSouls1Version::Version1_0_1_1
                | DarkSouls1Version::Version1_0_1_2
        )
    )
}

pub(crate) fn low(offset: u64) -> u64 {
    offset - if old_layout() { 0x20 } else { 0 }
}
pub(crate) fn high(offset: u64) -> u64 {
    offset - if old_layout() { 0x10 } else { 0 }
}
pub(crate) fn game_man_shift() -> u64 {
    if matches!(
        attached::version::<DarkSouls1Version>(),
        Some(DarkSouls1Version::Version1_0_1_0 | DarkSouls1Version::Version1_0_1_1)
    ) {
        0x10
    } else {
        0
    }
}
