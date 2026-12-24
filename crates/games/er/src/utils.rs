use {
    crate::{is_dlc_available, is_player_loaded},
    thiserror::Error,
    veyveytool_memory::{
        attached::version,
        game_version::{EldenRingVersion, EldenRingVersion::*},
        sys::sys_error::SysResult,
    },
};

#[derive(Error, Debug)]
#[error("DLC not found")]
pub struct DlcError;

#[derive(Error, Debug)]
#[error("Requires version 1.12 or above")]
pub struct DlcVersionError;

#[derive(Error, Debug)]
#[error("Requires version 1.17 or above")]
pub struct TarnishedPackError;

#[derive(Error, std::fmt::Debug)]
#[error("Player not loaded")]
pub struct LoadedError;

/// Switch something that takes two changes: both or none on, and off as far as
/// possible.
pub(crate) fn switch_both(
    on: bool,
    first: impl Fn(bool) -> SysResult,
    second: impl Fn(bool) -> SysResult,
) -> SysResult {
    if !on {
        let (first, second) = (first(false), second(false));
        return first.and(second);
    }
    first(true)?;
    second(true).inspect_err(|_| {
        // The first error is the one to tell about.
        let _ = first(false);
    })
}

pub fn dlc_check() -> anyhow::Result<()> {
    crate::mem::ensure_game()?;
    if is_dlc_available() {
        Ok(())
    } else {
        Err(DlcError)
    }?;
    Ok(())
}

pub fn dlc_version_check() -> Result<(), DlcVersionError> {
    if matches!(version::<EldenRingVersion>(), Some(v) if v < Version2_2_0) {
        Err(DlcVersionError)
    } else {
        Ok(())
    }
}

pub fn tarnished_pack_version_check() -> Result<(), TarnishedPackError> {
    if matches!(version::<EldenRingVersion>(), Some(v) if v < Version2_7_0) {
        Err(TarnishedPackError)
    } else {
        Ok(())
    }
}

pub fn player_loaded_check() -> anyhow::Result<()> {
    crate::mem::ensure_game()?;
    if is_player_loaded() {
        Ok(())
    } else {
        Err(LoadedError)
    }?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use {super::*, std::cell::Cell, veyveytool_memory::sys::sys_error::SysError};

    #[test]
    fn a_switch_of_two_changes_is_never_left_half_on() {
        let state = [Cell::new(false), Cell::new(false)];
        let works = |i: usize| {
            let cell = &state[i];
            move |on| {
                cell.set(on);
                Ok(())
            }
        };
        let fails = |_| Err(SysError::NullPointer { pointer_type: None });

        switch_both(true, works(0), works(1)).unwrap();
        assert!(state.iter().all(Cell::get));
        // The second is switched off although the first can't be.
        assert!(switch_both(false, fails, works(1)).is_err());
        assert!(!state[1].get());
        assert!(switch_both(true, works(0), fails).is_err());
        assert!(!state[0].get());
    }
}
