use {
    crate::{
        mem,
        offsets::{self, Offset},
        player,
    },
    veyveytool_game::{command::ToggleCommand, toggle_command, value_command},
    veyveytool_memory::{
        address::Pointer,
        sys::{
            self,
            sys_error::{SysError, SysResult},
        },
    },
};

const DATA: u64 = 0x3000;
/// Where [`DATA`] says whether noclip still has something to give back.
const OWED: u64 = 10;

fn hooks() -> SysResult<[(Offset, u64, &'static [u8]); 5]> {
    Ok([
        (
            Offset::NoClipInAirTimer,
            0x3100,
            &[0xf3, 0x0f, 0x58, 0x9b, 0xb0, 0x01, 0x00, 0x00],
        ),
        (
            Offset::NoClipKeyboard,
            0x3200,
            &[0xc6, 0x43, 0xf0, 0x01, 0xc6, 0x00, 0x01],
        ),
        (
            Offset::NoClipControllerR2,
            0x3300,
            &[0x0f, 0xb6, 0x44, 0x24, 0x27],
        ),
        (
            Offset::NoClipControllerL2,
            0x3400,
            &[0x0f, 0xb6, 0x44, 0x24, 0x26],
        ),
        (
            Offset::NoClipUpdateCoords,
            0x3500,
            &[0x0f, 0x14, 0xda, 0x0f, 0x29, 0x5b, 0x10],
        ),
    ])
}

fn code(cave: Pointer) -> anyhow::Result<[Vec<u8>; 5]> {
    let z = cave + DATA;
    let mut air = include!("resources/NoClip_InAirTimer.rs").to_vec();
    let mut kb = include!("resources/NoClip_ZDirection_KB.rs").to_vec();
    let mut r2 = include!("resources/NoClip_ZDirection_R2.rs").to_vec();
    let mut l2 = include!("resources/NoClip_ZDirection_L2.rs").to_vec();
    let mut coords = include!("resources/NoClip_UpdateCoords.rs").to_vec();
    air[0x21] = offsets::low(0x68) as u8;
    coords[0x24] = offsets::low(0x68) as u8;
    mem::relocate(
        &mut air,
        cave + 0x3100u64,
        &[
            (0xc, 0x10, Offset::WorldChrMan.get()?),
            (0x32, 0x36, Offset::NoClipInAirTimer.get()? + 8u64),
        ],
    )?;
    mem::relocate(
        &mut kb,
        cave + 0x3200u64,
        &[
            (0x17, 0x1b, Offset::NoClipKeyboard.get()? + 7u64),
            (0x1d, 0x22, z),
            (0x2a, 0x2e, Offset::NoClipKeyboard.get()? + 7u64),
            (0x30, 0x35, z),
            (0x3d, 0x41, Offset::NoClipKeyboard.get()? + 7u64),
        ],
    )?;
    mem::relocate(
        &mut r2,
        cave + 0x3300u64,
        &[
            (9, 13, Offset::NoClipControllerR2.get()? + 5u64),
            (15, 20, z),
            (23, 27, Offset::NoClipControllerR2.get()? + 5u64),
        ],
    )?;
    mem::relocate(
        &mut l2,
        cave + 0x3400u64,
        &[
            (9, 13, Offset::NoClipControllerL2.get()? + 5u64),
            (15, 20, z),
            (23, 27, Offset::NoClipControllerL2.get()? + 5u64),
        ],
    )?;
    mem::relocate(
        &mut coords,
        cave + 0x3500u64,
        &[
            (7, 11, Offset::WorldChrMan.get()?),
            (0x7c, 0x80, Offset::PadMan.get()?),
            (0x87, 0x8b, Offset::DbgMapWalkPadVtable.get()?),
            (0xa4, 0xa8, Offset::GetYMovement.get()?),
            (0xb3, 0xb7, Offset::GetXMovement.get()?),
            (0xe9, 0xed, Offset::FieldArea.get()?),
            (0xfa, 0xfe, Offset::MatrixVectorProduct.get()?),
            (0x13a, 0x13e, z + 4u64),
            (0x14d, 0x151, z),
            (0x177, 0x17c, z),
            (0x1a1, 0x1a5, Offset::NoClipUpdateCoords.get()? + 7u64),
        ],
    )?;
    Ok([air, kb, r2, l2, coords])
}

toggle_command!(NoClip {
    is: { Ok(sys::read::<u8>(Offset::NoClipUpdateCoords.get()?)? == 0xe9) }
    set(state): {
        mem::with_cave(|cave| {
            let active = sys::read::<u8>(Offset::NoClipUpdateCoords.get()?)? == 0xe9;
            if active == state && (state || sys::read::<u8>(cave + DATA + OWED)? == 0) {
                return Ok(());
            }
            let hooks = hooks()?;
            if !state {
                return give_back(cave, &hooks);
            }
            let code = code(cave)?;
            take_flags(cave)?;
            sys::write(cave + DATA, 0u8)?;
            if sys::read::<f32>(cave + DATA + 4u64)? <= 0.0 { sys::write(cave + DATA + 4u64, 0.2f32)?; }
            let installed = (|| {
                player::NoDeath.set(true)?;
                player::NoDamage.set(true)?;
                for ((hook, offset, original), bytes) in hooks.iter().zip(&code) {
                    mem::set_hook(cave + *offset, hook.get()?, original, bytes, true)?;
                }
                Ok(())
            })();
            installed.map_err(|error: anyhow::Error| {
                match give_back(cave, &hooks) {
                    Ok(()) => error,
                    Err(undo) => anyhow::anyhow!("{error:#}. Not everything could be put back: {undo:#}"),
                }
            })
        })
    }
});

/// Take the hooks out and put the flags back. All of it is attempted, and
/// stays owed until all of it worked.
fn give_back(cave: Pointer, hooks: &[(Offset, u64, &[u8])]) -> anyhow::Result<()> {
    let flags = restore_flags(cave);
    hooks
        .iter()
        .rev()
        .map(|(hook, offset, original)| {
            mem::set_hook(cave + *offset, hook.get()?, original, &[], false)
        })
        .fold(flags, |all, one| all.and(one))?;
    Ok(sys::write(cave + DATA + OWED, 0u8)?)
}

/// Remember the flags the player has without noclip, unless they are still
/// owed from a time they couldn't be put back.
fn take_flags(cave: Pointer) -> anyhow::Result<()> {
    let player = player::pointer()?;
    let owed = sys::read::<u8>(cave + DATA + OWED)? != 0;
    if owed && sys::read::<u64>(cave + DATA + 16u64)? == player.address {
        return Ok(());
    }
    let flags = [player::NoDeath.is()?, player::NoDamage.is()?];
    sys::write(cave + DATA + 8u64, flags.map(u8::from))?;
    sys::write(cave + DATA + 16u64, player.address)?;
    Ok(sys::write(cave + DATA + OWED, 1u8)?)
}

/// Put back what [`take_flags`] remembered.
fn restore_flags(cave: Pointer) -> anyhow::Result<()> {
    let flags = sys::read::<[u8; 2]>(cave + DATA + 8u64)?;
    let death = player::NoDeath.set(flags[0] != 0);
    // The other flag belongs to the player, who may be a new one by now.
    let saved = sys::read::<u64>(cave + DATA + 16u64)?;
    match player::pointer() {
        Ok(player) if saved == player.address => player::NoDamage.set(flags[1] != 0)?,
        // The one that had it is gone, and the flag with it.
        Ok(_) | Err(SysError::NullPointer { .. }) => {}
        // It may still have it.
        Err(error) => return Err(error.into()),
    }
    death
}

value_command!(NoClipSpeed, f32 {
    get: { sys::read::<f32>(mem::read_cave().map_err(|_| SysError::NotAttached)? + DATA + 4u64).map(|value| if value == 0.0 { 1.0 } else { value / 0.2 }) }
    set(val): {
        anyhow::ensure!(val.is_finite() && val > 0.0, "noclip speed must be finite and positive");
        mem::with_cave(|cave| Ok(sys::write(cave + DATA + 4u64, val * 0.2)?))
    }
});

#[cfg(test)]
mod tests {
    use {
        super::*,
        veyveytool_memory::{
            game_version::{DarkSouls1Version, GameVersion},
            testing::{FakeGame, without_page},
        },
    };

    const CAVE: u64 = 0x2000_0000;
    const WORLD: u64 = 0x3000_0000;
    const PLAYER: u64 = 0x4000_0000;

    fn game() -> FakeGame {
        let version = GameVersion::DarkSouls1(DarkSouls1Version::Version1_0_3_1);
        let ([world, flags], mut game) = FakeGame::new(version).run(|| {
            [Offset::WorldChrMan, Offset::DebugFlags].map(|offset| offset.get().unwrap().address)
        });
        game.put(world, WORLD)
            .put(WORLD + 0x68, PLAYER)
            .put(PLAYER + 0x500, 0u64)
            .put(CAVE + DATA, 0u64)
            .put(flags, 0u64);
        game
    }

    /// The player can be hurt, and then noclip takes over.
    fn take() -> Pointer {
        let cave = mem::ptr(CAVE);
        player::NoDamage.set(false).unwrap();
        take_flags(cave).unwrap();
        player::NoDamage.set(true).unwrap();
        cave
    }

    #[test]
    fn a_player_that_cannot_be_read_is_still_owed_its_flag() {
        game().run(|| {
            let cave = take();
            without_page(WORLD, || assert!(give_back(cave, &[]).is_err()));
            assert!(player::NoDamage.is().unwrap());
            give_back(cave, &[]).unwrap();
            assert!(!player::NoDamage.is().unwrap());
        });
    }

    #[test]
    fn a_player_that_is_gone_is_owed_nothing() {
        game().run(|| {
            let cave = take();
            sys::write(mem::ptr(WORLD + 0x68), 0u64).unwrap();
            give_back(cave, &[]).unwrap();
            assert_eq!(sys::read::<u8>(cave + DATA + OWED).unwrap(), 0);
        });
    }
}
