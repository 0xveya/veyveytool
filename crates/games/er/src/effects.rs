//! Effects without the checks of a debug build.
//!
//! Elden Ring's effects code was built with MSVC's run-time checks. Thousands of
//! functions fill their whole stack with `0xcc` first, and have it looked through at
//! the end for anything written beside a variable. Effects run these all the time, so
//! big ones cost a lot of frames. What's found is only reported and never changes
//! the game.
//!
//! That this is what's slow, and how to take it out, is the work of Recycle in
//! `FunnyFxrFix`.

use {
    std::sync::Arc,
    veyveytool_memory::{
        aob_scanner::each_in_code,
        attached::PerAttachment,
        sys::{
            read,
            sys_error::{SysError, SysResult},
            write, write_bytes,
        },
    },
};

/// `_RTC_CheckStackVars`, from its second byte on.
const CHECK: &str = "? 89 5c 24 08 48 89 6c 24 10 48 89 74 24 18 57 48 83 ec 20 33 db 48 8b f2 \
                     48 8b e9 39 1a 7e";
const CHECKS: u8 = 0x48;
/// `ret`
const RETURNS: u8 = 0xc3;

/// `mov eax, 0xcccccccc`, then one of these two.
const FILL: &str = "b8 cc cc cc cc ? ?";
/// `rep stosd`
const FILLS: [u8; 2] = [0xf3, 0xab];
/// `nop` in two bytes
const SKIPS: [u8; 2] = [0x66, 0x90];

#[derive(Clone)]
struct Places {
    check: u64,
    /// Where each `rep stosd` is.
    fills: Arc<[u64]>,
}

fn find() -> Option<Places> {
    let (mut checks, mut fills) = (Vec::new(), Vec::new());
    each_in_code(CHECK, |at, bytes| {
        if [CHECKS, RETURNS].contains(&bytes[0]) {
            checks.push(at);
        }
    })
    .ok()?;
    each_in_code(FILL, |at, bytes| {
        if [FILLS, SKIPS].iter().any(|kind| bytes.ends_with(kind)) {
            fills.push(at + 5);
        }
    })
    .ok()?;
    match checks[..] {
        [check] if !fills.is_empty() => Some(Places {
            check,
            fills: fills.into(),
        }),
        _ => None,
    }
}

/// Searched once per game, as it reads all of the game's code.
fn places() -> SysResult<Places> {
    static PLACES: PerAttachment<Option<Places>> = PerAttachment::new();
    crate::mem::ensure_game()?;
    PLACES
        .get_or_try_init(|| SysResult::Ok(find()))?
        .ok_or(SysError::UnsupportedFeature {
            feature: "Effects FPS Fix",
        })
}

pub(crate) fn is_fixed() -> SysResult<bool> {
    // The first one is written last.
    Ok(read::<[u8; 2]>(places()?.fills[0])? == SKIPS)
}

pub(crate) fn fix(on: bool) -> SysResult {
    let places = places()?;
    if on {
        // First, as a stack that wasn't filled would be reported. That's also why the
        // check stays off until the game restarts: a function may be halfway through.
        write(places.check, RETURNS)?;
    }
    let bytes = if on { SKIPS } else { FILLS };
    for &fill in places.fills.iter().rev() {
        write_bytes(fill, &bytes)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utility::EffectsFpsFix;
    use veyveytool_game::command::ToggleCommand;
    use veyveytool_memory::{
        game_version::{EldenRingVersion, GameVersion},
        testing::FakeGame,
    };

    const BASE: u64 = 0x1_4000_0000;
    const CHECK_AT: usize = 0x100;
    const FILLS_AT: [usize; 3] = [0x20, 0x200, 0x300];

    /// A game with these many checks in its code.
    fn game(checks: usize) -> FakeGame {
        let mut head = [0; 0x1000];
        head[0x3c] = 0x80;
        head[0x86] = 1;
        head[0x94] = 0xf0;
        head[0x188..0x18d].copy_from_slice(b".text");
        head[0x191] = 0x10;
        head[0x195] = 0x10;
        let mut code = [0; 0x1000];
        for at in FILLS_AT {
            code[at..at + 7].copy_from_slice(&[0xb8, 0xcc, 0xcc, 0xcc, 0xcc, 0xf3, 0xab]);
        }
        // Looks like a fill, but isn't.
        code[0x400..0x407].copy_from_slice(&[0xb8, 0xcc, 0xcc, 0xcc, 0xcc, 0xf3, 0xaa]);
        for i in 0..checks {
            let bytes = CHECK.split_whitespace().skip(1);
            let bytes = bytes.map(|byte| u8::from_str_radix(byte, 16).unwrap());
            let all: Vec<u8> = [CHECKS].into_iter().chain(bytes).collect();
            let at = CHECK_AT + i * 0x40;
            code[at..at + all.len()].copy_from_slice(&all);
        }
        let mut game = FakeGame::new(GameVersion::EldenRing(EldenRingVersion::Version2_7_2));
        game.write(BASE, &head).write(BASE + 0x1000, &code);
        game
    }

    #[test]
    fn stacks_are_neither_filled_nor_checked() {
        let code = |at: usize| BASE + 0x1000 + at as u64;
        let ((), game) = game(1).run(|| {
            let fills = || FILLS_AT.map(|at| read::<[u8; 2]>(code(at) + 5).unwrap());
            let check = || read::<u8>(code(CHECK_AT)).unwrap();
            assert!(!EffectsFpsFix.is().unwrap());
            EffectsFpsFix.set(true).unwrap();
            assert!(EffectsFpsFix.is().unwrap());
            assert_eq!((fills(), check()), ([SKIPS; 3], RETURNS));
            EffectsFpsFix.set(false).unwrap();
            assert!(!EffectsFpsFix.is().unwrap());
            assert_eq!((fills(), check()), ([FILLS; 3], RETURNS));
            EffectsFpsFix.set(true).unwrap();
        });
        assert_eq!(game.bytes(code(0x405), 2).unwrap(), [0xf3, 0xaa]);
        // Attached again, or the mod was there first.
        game.run(|| {
            assert!(EffectsFpsFix.is().unwrap());
            EffectsFpsFix.set(false).unwrap();
            assert!(!EffectsFpsFix.is().unwrap());
        });
    }

    #[test]
    fn an_unknown_game_is_left_alone() {
        for checks in [0, 2] {
            let ((), game) = game(checks).run(|| {
                assert!(EffectsFpsFix.is().is_err());
                assert!(EffectsFpsFix.set(true).is_err());
            });
            let first = game.bytes(BASE + 0x1000 + FILLS_AT[0] as u64 + 5, 2);
            assert_eq!(first.unwrap(), FILLS);
        }
    }
}
