use {
    crate::{
        mem,
        offsets::{self, Offset},
        player,
    },
    veyveytool_game::{command::ToggleCommand, toggle_command, value_command},
    veyveytool_memory::{
        address::Pointer,
        sys::{self, sys_error::SysResult},
    },
};

const DATA: u64 = 0x3000;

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
            if active == state { return Ok(()); }
            let hooks = hooks()?;
            let code = code(cave)?;
            if state {
                let player = player::pointer()?;
                sys::write(cave + DATA + 8u64, [u8::from(player::NoDeath.is()?), u8::from(player::NoDamage.is()?)])?;
                sys::write(cave + DATA + 16u64, player.address)?;
                sys::write(cave + DATA, 0u8)?;
                if sys::read::<f32>(cave + DATA + 4u64)? <= 0.0 { sys::write(cave + DATA + 4u64, 0.2f32)?; }
                player::NoDeath.set(true)?;
                player::NoDamage.set(true)?;
            }
            for (index, ((hook, offset, original), bytes)) in hooks.iter().zip(code.iter()).enumerate() {
                if let Err(error) = mem::set_hook(cave + *offset, hook.get()?, original, bytes, state) {
                    if state {
                        for (hook, offset, original) in hooks[..index].iter().rev() {
                            mem::set_hook(cave + *offset, hook.get()?, original, &[], false)?;
                        }
                        restore_flags(cave)?;
                    }
                    return Err(error);
                }
            }
            if !state { restore_flags(cave)?; }
            Ok(())
        })
    }
});

fn restore_flags(cave: Pointer) -> anyhow::Result<()> {
    let flags = sys::read::<[u8; 2]>(cave + DATA + 8u64)?;
    player::NoDeath.set(flags[0] != 0)?;
    if player::pointer().is_ok_and(|player| {
        sys::read::<u64>(cave + DATA + 16u64).is_ok_and(|saved| saved == player.address)
    }) {
        player::NoDamage.set(flags[1] != 0)?;
    }
    Ok(())
}

value_command!(NoClipSpeed, f32 {
    get: { sys::read::<f32>(mem::read_cave().map_err(|_| veyveytool_memory::sys::sys_error::SysError::NotAttached)? + DATA + 4u64).map(|value| if value == 0.0 { 1.0 } else { value / 0.2 }) }
    set(val): {
        anyhow::ensure!(val.is_finite() && val > 0.0, "noclip speed must be finite and positive");
        mem::with_cave(|cave| Ok(sys::write(cave + DATA + 4u64, val * 0.2)?))
    }
});
