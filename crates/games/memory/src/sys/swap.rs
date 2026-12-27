//! Replacing code the game may be running.
use {
    super::{
        os,
        sys_error::{SysError, SysResult},
    },
    crate::{address::Address, attached},
    std::time::Duration,
};

/// Code to replace, all of it or none. Both have the same length.
#[derive(Clone, Copy, Debug)]
pub struct Swap<'a> {
    pub at: u64,
    pub from: &'a [u8],
    pub to: &'a [u8],
}

/// How often a thread may be found inside the code before giving up.
const TRIES: u32 = 20;

/// Replaces code while the game stands still, so that no thread runs half of
/// it. Nothing changes if one place isn't what it's expected to be, or can't
/// be written.
pub fn swap_code(swaps: &[Swap]) -> SysResult {
    if swaps.is_empty() {
        return Ok(());
    }
    let owner = attached::generation();
    crate::frame::invalidate();
    let result = attached::attached_process(|process| {
        if attached::generation() != owner {
            return Err(SysError::NotAttached);
        }
        #[cfg(any(test, feature = "testing"))]
        if crate::testing::process().is_some() {
            return replace(process, swaps);
        }
        for _ in 0..TRIES {
            let paused = os::Paused::new(process)?;
            // The first instruction is replaced as a whole, so a thread that
            // is about to run it is fine.
            let is_inside = paused.places()?.iter().any(|ip| {
                (swaps.iter())
                    .any(|swap| (swap.at + 1..swap.at + swap.to.len() as u64).contains(ip))
            });
            if !is_inside {
                return replace(process, swaps);
            }
            drop(paused);
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(SysError::CodeRunning)
    })
    .flatten();
    crate::frame::invalidate();
    result
}

fn replace(process: &attached::GameProcess, swaps: &[Swap]) -> SysResult {
    for swap in swaps {
        let mut now = vec![0; swap.from.len()];
        super::read_remote(swap.at, &mut now)?;
        if now != swap.from {
            return Err(SysError::CodeChanged { address: swap.at });
        }
    }
    for (done, swap) in swaps.iter().enumerate() {
        if let Err(error) = write(process, swap.at, swap.to) {
            let mut back = Ok(());
            for swap in &swaps[..=done] {
                back = back.and(put_back(process, swap));
            }
            return back.and(Err(error));
        }
    }
    Ok(())
}

/// Makes sure that what was there is there again.
fn put_back(process: &attached::GameProcess, swap: &Swap) -> SysResult {
    let mut now = vec![0; swap.from.len()];
    for _ in 0..3 {
        let _ = write(process, swap.at, swap.from);
        if super::read_remote(swap.at, &mut now).is_ok() && now == swap.from {
            return Ok(());
        }
    }
    Err(SysError::CodeChanged { address: swap.at })
}

/// Hooks code the game may be running: writes `code`, then swaps `original`
/// for the jump to it while the game stands still.
pub fn swap_in_hook(
    code: &[u8],
    code_location: impl Address,
    hook_location: impl Address,
    original: &[u8],
) -> SysResult {
    hook_location.validate_game()?;
    let jump = super::get_hook_bytes(code_location, hook_location, original.len() as u64)?;
    super::write_changed(code_location, code)?;
    swap_one(hook_location, original, &jump)
}

/// Puts back the code that a hook has replaced, while the game stands still.
pub fn swap_out_hook(hook_location: impl Address, original: &[u8]) -> SysResult {
    let mut now = vec![0; original.len()];
    super::read_bytes(hook_location, &mut now)?;
    swap_one(hook_location, &now, original)
}

fn swap_one(at: impl Address, from: &[u8], to: &[u8]) -> SysResult {
    let mut now = vec![0; to.len()];
    super::read_bytes(at, &mut now)?;
    if now == to {
        return Ok(());
    }
    swap_code(&[Swap {
        at: at.u64_address(),
        from,
        to,
    }])
}

fn write(process: &attached::GameProcess, address: u64, bytes: &[u8]) -> SysResult {
    #[cfg(any(test, feature = "testing"))]
    if let Some(result) = crate::testing::write(address, bytes) {
        return result;
    }
    os::write_remote(process, address, bytes)
}

/// Whether there is a jump at `site` that goes to `code`.
pub fn jumps_to(site: impl Address, code: impl Address) -> SysResult<bool> {
    let [jump, distance @ ..] = super::read::<[u8; 5]>(site)?;
    let mut target =
        (site.u64_address() + 5).wrapping_add_signed(i32::from_le_bytes(distance).into());
    if attached::is_32() {
        target &= u64::from(u32::MAX);
    }
    Ok(jump == 0xe9 && target == code.u64_address())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        address::Pointer,
        game_version::{DarkSouls3Version, GameVersion},
        testing::{FakeGame, fail_writes},
    };

    #[test]
    fn a_swap_that_fails_leaves_nothing_behind_or_says_where() {
        const SITES: [u64; 3] = [0x1_4000_1000, 0x1_4000_2000, 0x1_4000_3000];
        let swaps = SITES.map(|at| Swap {
            at,
            from: &[1, 2],
            to: &[3, 4],
        });
        let mut game = FakeGame::new(GameVersion::DarkSouls3(DarkSouls3Version::Version1_15_2));
        for at in SITES {
            game.write(at, &[1, 2]);
        }
        let (_, game) = game.run(|| {
            // The second one can't be written, nor at first the first one again.
            fail_writes(1, 2);
            let error = swap_code(&swaps).unwrap_err();
            assert!(!matches!(error, SysError::CodeChanged { .. }));
            for at in SITES {
                assert_eq!(crate::sys::read::<[u8; 2]>(at).unwrap(), [1, 2]);
            }
            // The third one can't be written, nor the first one again.
            fail_writes(2, 4);
            let error = swap_code(&swaps).unwrap_err();
            assert!(matches!(error, SysError::CodeChanged { address } if address == SITES[0]));
        });
        let now = SITES.map(|at| game.bytes(at, 2).unwrap().to_vec());
        assert_eq!(now, [[3, 4], [1, 2], [1, 2]]);
    }

    #[test]
    fn a_hook_goes_in_and_out_and_never_over_something_else() {
        const SITE: u64 = 0x1_4000_1000;
        const CODE: u64 = 0x1_4000_3000;
        const ORIGINAL: [u8; 7] = [0x40, 0x55, 0x57, 0x41, 0x54, 0x41, 0x55];
        let (site, code) = (Pointer::new(SITE, None), Pointer::new(CODE, None));
        let put_in = || swap_in_hook(&[0xc3; 3], code, site, &ORIGINAL);
        let mut game = FakeGame::new(GameVersion::DarkSouls3(DarkSouls3Version::Version1_15_2));
        game.write(SITE, &ORIGINAL).write(CODE, &[0; 3]);
        let (_, game) = game.run(|| {
            put_in().unwrap();
            put_in().unwrap();
            assert!(jumps_to(site, code).unwrap());
            swap_out_hook(site, &ORIGINAL).unwrap();
            swap_out_hook(site, &ORIGINAL).unwrap();
            crate::sys::write(site, 0xccu8).unwrap();
            assert!(put_in().is_err());
        });
        assert_eq!(game.bytes(SITE, 2).unwrap(), [0xcc, 0x55]);
        assert_eq!(game.bytes(CODE, 3).unwrap(), [0xc3; 3]);
    }
}
