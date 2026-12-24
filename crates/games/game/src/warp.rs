//! What warping to a position needs in every game: code of the game that is
//! only replaced for the length of one loading screen, and waits that end.
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use veyveytool_memory::{
    address::{Address, Pointer},
    attached,
    sys::{self, sys_error::SysResult},
};

/// How long a loading screen may take. A hidden or minimized game runs slowly,
/// so this is generous.
const LOAD_TIMEOUT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(20);

static STOPPING: AtomicBool = AtomicBool::new(false);

/// Tells waits that block their thread to end, or that they may go on.
pub fn set_stopping(stopping: bool) {
    STOPPING.store(stopping, Ordering::Relaxed);
}

pub fn is_stopping() -> bool {
    STOPPING.load(Ordering::Relaxed)
}

/// Code of the game that a hook replaces until this is dropped, however the
/// warp ends.
#[must_use = "dropping it puts the game's code back"]
pub struct TemporaryHook {
    at: Pointer,
    original: Vec<u8>,
    owner: u64,
}

impl TemporaryHook {
    /// Remember the code at `at`, then let `install` put its jump there.
    /// `original` is what goes back if a hook of an earlier run is still there.
    pub fn new(
        at: impl Address,
        original: &[u8],
        install: impl FnOnce() -> SysResult,
    ) -> SysResult<Self> {
        const JUMP: u8 = 0xe9;
        let mut found = vec![0; original.len()];
        sys::read_bytes(at, &mut found)?;
        if found.first() == Some(&JUMP) {
            found.copy_from_slice(original);
        }
        let hook = Self {
            at: at.ptr(),
            original: found,
            owner: attached::generation(),
        };
        install()?;
        Ok(hook)
    }

    /// Put the game's code back and report it when that fails.
    pub fn remove(mut self) -> SysResult {
        let original = std::mem::take(&mut self.original);
        sys::write_bytes(self.at, &original)
    }
}

impl Drop for TemporaryHook {
    fn drop(&mut self) {
        // Another process than the hooked one has its own code there.
        if !self.original.is_empty() && self.owner == attached::generation() {
            let _ = sys::write_bytes(self.at, &self.original);
        }
    }
}

/// Wait until `done`. Ends with an error if the game closes, `done` fails or
/// `what` takes longer than a loading screen can.
pub async fn wait_until(
    what: &str,
    mut done: impl FnMut() -> SysResult<bool>,
) -> anyhow::Result<()> {
    let owner = attached::generation();
    let deadline = tokio::time::Instant::now() + LOAD_TIMEOUT;
    loop {
        attached::detach_if_invalid();
        anyhow::ensure!(
            attached::generation() == owner,
            "The game closed during the warp"
        );
        anyhow::ensure!(!is_stopping(), "veyveytool is closing");
        if done()? {
            return Ok(());
        }
        anyhow::ensure!(
            tokio::time::Instant::now() < deadline,
            "{what} within {} s. Keep the game window visible while warping",
            LOAD_TIMEOUT.as_secs()
        );
        tokio::time::sleep(POLL).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use veyveytool_memory::{
        game_version::{DarkSouls3Version, GameVersion},
        sys::sys_error::SysError,
        testing::{FakeGame, reattach},
    };

    const CODE: u64 = 0x1_4000_1000;
    const ORIGINAL: [u8; 8] = [0x66, 0x0f, 0x7f, 0x80, 0x40, 0x0a, 0, 0];
    const HOOKED: [u8; 8] = [0xe9, 1, 2, 3, 4, 0x90, 0x90, 0x90];

    fn game(code: [u8; 8]) -> FakeGame {
        let version = GameVersion::DarkSouls3(DarkSouls3Version::Version1_15_2);
        let mut game = FakeGame::new(version);
        game.put(CODE, code);
        game
    }

    fn code() -> [u8; 8] {
        sys::read(CODE).unwrap()
    }

    fn hook() -> SysResult<TemporaryHook> {
        TemporaryHook::new(CODE, &ORIGINAL, || sys::write(CODE, HOOKED))
    }

    /// Time passes only while everything waits.
    fn play<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn a_hook_is_taken_out_however_it_ends() {
        game(ORIGINAL).run(|| {
            let installed = hook().unwrap();
            assert_eq!(code(), HOOKED);
            drop(installed);
            assert_eq!(code(), ORIGINAL);

            hook().unwrap().remove().unwrap();
            assert_eq!(code(), ORIGINAL);

            // Written, then failed.
            let failed = TemporaryHook::new(CODE, &ORIGINAL, || {
                sys::write(CODE, HOOKED)?;
                Err(SysError::NotAttached)
            });
            assert!(failed.is_err());
            assert_eq!(code(), ORIGINAL);
        });
    }

    #[test]
    fn a_hook_puts_back_what_was_there() {
        let other = [0x90; 8];
        game(other).run(|| {
            drop(hook().unwrap());
            assert_eq!(code(), other);
        });
        // A hook left by a tool that crashed isn't the game's code.
        game(HOOKED).run(|| {
            drop(hook().unwrap());
            assert_eq!(code(), ORIGINAL);
        });
    }

    #[test]
    fn a_hook_leaves_another_game_alone() {
        game(ORIGINAL).run(|| {
            let installed = hook().unwrap();
            reattach();
            drop(installed);
            assert_eq!(code(), HOOKED);
        });
    }

    #[test]
    fn waiting_ends_when_it_is_done_fails_closes_or_takes_too_long() {
        game(ORIGINAL).run(|| {
            let mut left = 3;
            play(wait_until("Nothing happened", || {
                left -= 1;
                Ok(left == 0)
            }))
            .unwrap();

            let error = play(wait_until("Nothing happened", || Ok(false))).unwrap_err();
            assert!(
                error
                    .to_string()
                    .starts_with("Nothing happened within 60 s")
            );

            assert!(play(wait_until("x", || Err(SysError::NotAttached))).is_err());

            let error = play(wait_until("x", || {
                reattach();
                Ok(false)
            }))
            .unwrap_err();
            assert!(error.to_string().contains("closed"));
        });
    }

    #[test]
    fn a_warp_that_is_given_up_leaves_no_hook() {
        game(ORIGINAL).run(|| {
            let warp = async {
                let _hook = hook().unwrap();
                wait_until("Nothing happened", || Ok(false)).await
            };
            play(async {
                tokio::select! {
                    _ = warp => panic!("it never loads"),
                    () = tokio::time::sleep(Duration::from_secs(1)) => {}
                }
            });
            assert_eq!(code(), ORIGINAL);
        });
    }
}
