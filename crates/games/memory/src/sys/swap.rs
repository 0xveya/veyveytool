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
            for swap in &swaps[..=done] {
                let _ = write(process, swap.at, swap.from);
            }
            return Err(error);
        }
    }
    Ok(())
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
