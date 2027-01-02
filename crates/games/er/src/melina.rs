//! Melina, unseen. She sits down and talks as always, only her model isn't drawn.
//!
//! The game creates her when she appears at a grace, so the loaded characters are
//! gone through on every update while the switch is on. In a cutscene she isn't one
//! of them, and is still drawn.

use {
    crate::{chr_ins::ChrIns, offsets::chr_ins, pointer_cache::ResolvedPtr, target::update_list},
    std::{
        collections::HashSet,
        sync::{Mutex, PoisonError},
    },
    veyveytool_memory::{
        address::Address,
        attached::version,
        game_version::EldenRingVersion,
        sys::{
            read, read_bytes,
            sys_error::{SysError, SysResult},
            write,
        },
    },
};

/// Both characters that are called Melina.
const MODELS: [i32; 2] = [2180, 8906];
const MAX_CHARACTERS: u64 = 0x1_0000;

/// What is known about the loaded characters.
#[derive(Default)]
struct Known {
    /// Who they are not, so that nobody is asked twice.
    others: HashSet<u64>,
    /// Every Melina who was drawn before. The game's own events hide characters in
    /// the same way, and those stay hidden.
    hidden: HashSet<u64>,
}

static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

pub(crate) fn forget() {
    *KNOWN.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

fn characters() -> SysResult<Vec<u64>> {
    let unsupported = SysError::UnsupportedFeature {
        feature: "Hide Melina",
    };
    if version::<EldenRingVersion>().is_none_or(|v| v <= EldenRingVersion::Version1_7_0) {
        return Err(unsupported);
    }
    let world = ResolvedPtr::WorldChrMan.get()?;
    let (begin, end) = update_list();
    let [begin, end] = [read::<u64>(world.add(begin))?, read::<u64>(world.add(end))?];
    let size = end
        .checked_sub(begin)
        .filter(|&size| size <= MAX_CHARACTERS * 8);
    let mut list = vec![0; size.ok_or(unsupported)? as usize];
    if !list.is_empty() {
        read_bytes(begin, &mut list)?;
    }
    let (list, _) = list.as_chunks();
    Ok(list
        .iter()
        .map(|&at| u64::from_le_bytes(at))
        .filter(|&at| at != 0)
        .collect())
}

/// Don't draw any Melina there is.
pub(crate) fn hide() -> SysResult {
    let characters = characters()?;
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let old = known.take().unwrap_or_default();
    let mut now = Known {
        others: HashSet::with_capacity(characters.len()),
        ..Known::default()
    };
    for at in characters {
        if old.others.contains(&at) {
            now.others.insert(at);
            continue;
        }
        // One that is just going can't be read anymore.
        let Ok(model) = ChrIns::new(at.into()).chr_id() else {
            continue;
        };
        if !MODELS.contains(&model) {
            now.others.insert(at);
        } else if set_drawn(at, false).unwrap_or(false) || old.hidden.contains(&at) {
            now.hidden.insert(at);
        }
    }
    *known = Some(now);
    Ok(())
}

/// Draw everyone again who was hidden here.
pub(crate) fn show() -> SysResult {
    let characters = characters()?;
    let known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner).take();
    let hidden = known.unwrap_or_default().hidden;
    for at in characters.into_iter().filter(|at| hidden.contains(at)) {
        if ChrIns::new(at.into())
            .chr_id()
            .is_ok_and(|model| MODELS.contains(&model))
        {
            set_drawn(at, true)?;
        }
    }
    Ok(())
}

/// Returns whether that changed anything.
fn set_drawn(character: u64, drawn: bool) -> SysResult<bool> {
    let at = character + chr_ins::DRAW_FLAGS;
    let flags = read::<u8>(at)?;
    let wanted = match drawn {
        true => flags | chr_ins::bit_flags::DRAWN,
        false => flags & !chr_ins::bit_flags::DRAWN,
    };
    if wanted != flags {
        write(at, wanted)?;
    }
    Ok(wanted != flags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::offsets::{module_offsets::BasePointer, world_chr_man};
    use veyveytool_memory::{game_version::GameVersion, testing::FakeGame};

    const WORLD: u64 = 0x5000_0000;
    const LIST: u64 = 0x5100_0000;
    const CHARACTERS: u64 = 0x5200_0000;
    const DRAWN: u8 = 0x48;
    const HIDDEN: u8 = 0x40;

    fn at(character: u64) -> u64 {
        CHARACTERS + character * 0x1000
    }

    fn show_first(characters: u64) {
        let end = WORLD + update_list().1 as u64;
        write(end, LIST + characters * 8).unwrap();
    }

    fn flags(characters: u64) -> Vec<u8> {
        (0..characters)
            .map(|i| read(at(i) + chr_ins::DRAW_FLAGS).unwrap())
            .collect()
    }

    /// A game with these models, and none of them in the list yet.
    fn game(version: EldenRingVersion, models: &[i32]) -> FakeGame {
        let version = GameVersion::EldenRing(version);
        let ((world, list), mut game) =
            FakeGame::new(version).run(|| (BasePointer::WorldChrMan.u64_address(), update_list()));
        game.put(world, WORLD)
            .write(WORLD + 0x18000, &[0; 0x8000])
            .put(WORLD + world_chr_man::player_ins() as u64, at(0))
            .put(WORLD + list.0 as u64, LIST)
            .put(WORLD + list.1 as u64, LIST);
        for (i, &model) in models.iter().enumerate() {
            let i = i as u64;
            game.put(LIST + i * 8, at(i))
                .write(at(i), &[0; 0x200])
                .put(at(i) + chr_ins::CHR_ID as u64, model)
                .put(at(i) + chr_ins::DRAW_FLAGS, DRAWN);
        }
        game
    }

    #[test]
    fn only_melina_goes_and_comes_back() {
        game(EldenRingVersion::Version2_7_2, &[0, 2180, 3200, 8906]).run(|| {
            forget();
            hide().unwrap();
            // She is only created once the player rests.
            show_first(3);
            hide().unwrap();
            assert_eq!(flags(4), [DRAWN, HIDDEN, DRAWN, DRAWN]);
            show_first(4);
            hide().unwrap();
            assert_eq!(flags(4), [DRAWN, HIDDEN, DRAWN, HIDDEN]);
            show().unwrap();
            assert_eq!(flags(4), [DRAWN; 4]);

            // Someone else went, and she is where they were.
            show_first(2);
            hide().unwrap();
            write(at(2) + chr_ins::CHR_ID as u64, 2180).unwrap();
            show_first(3);
            hide().unwrap();
            assert_eq!(flags(3), [DRAWN, HIDDEN, HIDDEN]);
        });
    }

    #[test]
    fn whoever_the_game_hid_stays_hidden() {
        game(EldenRingVersion::Version2_7_2, &[0, 2180, 2180]).run(|| {
            forget();
            write(at(1) + chr_ins::DRAW_FLAGS, HIDDEN).unwrap();
            show_first(3);
            hide().unwrap();
            hide().unwrap();
            assert_eq!(flags(3), [DRAWN, HIDDEN, HIDDEN]);
            show().unwrap();
            assert_eq!(flags(3), [DRAWN, HIDDEN, DRAWN]);
        });
    }

    #[test]
    fn versions_with_other_flags_are_left_alone() {
        game(EldenRingVersion::Version1_7_0, &[0, 2180]).run(|| {
            forget();
            show_first(2);
            assert!(hide().is_err());
            assert_eq!(flags(2), [DRAWN; 2]);
        });
    }
}
