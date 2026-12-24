use {
    crate::{mem, offsets::Offset},
    veyveytool_game::toggle_command,
    veyveytool_memory::{
        address::{ChainReadExt, Pointer},
        sys::{self, sys_error::SysResult},
    },
};

fn enable() -> anyhow::Result<()> {
    mem::with_cave(|cave| {
        let code = cave + 0x4000u64;
        let hook = Offset::Draw.get()?;
        let mut bytes = include!("resources/EnableDraw.rs").to_vec();
        mem::relocate(
            &mut bytes,
            code,
            &[
                (3, 7, Offset::HgDraw.get()?),
                (0x1a, 0x1e, Offset::SetTag.get()?),
                (0x4e, 0x52, Offset::FinalizeEntry.get()?),
                (0x5e, 0x62, Offset::SetTag.get()?),
                (0x7e, 0x82, Offset::FinalizeEntry.get()?),
                (0x8b, 0x8f, hook + 8u64),
            ],
        )?;
        mem::set_hook(
            code,
            hook,
            &[0x44, 0x8b, 0xc6, 0xba, 0x16, 0, 0, 0],
            &bytes,
            true,
        )?;
        if crate::is_player_loaded() && sys::read::<u8>(cave + 0x4101u64)? == 0 {
            let code = cave + 0x4200u64;
            let flag = cave + 0x4100u64;
            let hook = Offset::DrawCommand.get()?;
            let mut bytes = include!("resources/LoadedEnableDraw.rs").to_vec();
            mem::relocate(
                &mut bytes,
                code,
                &[
                    (2, 7, flag),
                    (0xf, 0x14, flag),
                    (0x32, 0x36, Offset::HgDraw.get()?),
                    (0x15b, 0x15f, Offset::AllocateMemory.get()?),
                    (0x17d, 0x181, Offset::AllocateMemory.get()?),
                    (0x18c, 0x190, Offset::BeginTargetScene.get()?),
                    (0x1a1, 0x1a5, Offset::EndTargetScene.get()?),
                    (0x1fe, 0x203, flag),
                    (0x224, 0x228, hook + 5u64),
                ],
            )?;
            bytes[0xd5..0xdd].copy_from_slice(&Offset::DrawPlanEntity.get()?.address.to_le_bytes());
            sys::write(flag, 1u8)?;
            mem::set_hook(code, hook, &[0x33, 0xf6, 0x45, 0x33, 0xed], &bytes, true)?;
            // The assembly clears its one-shot flag after constructing the draw plans.
            let start = std::time::Instant::now();
            let waiting = || start.elapsed() < std::time::Duration::from_secs(2);
            // A failed read also ends the wait: the hook has to go either way.
            while sys::read::<u8>(flag).is_ok_and(|flag| flag != 0) && waiting() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            mem::set_hook(code, hook, &[0x33, 0xf6, 0x45, 0x33, 0xed], &[], false)?;
            anyhow::ensure!(
                sys::read::<u8>(flag)? == 0,
                "DSR debug draw initialization timed out"
            );
            sys::write(cave + 0x4101u64, 1u8)?;
        }
        Ok(())
    })
}

fn hitbox() -> SysResult<Pointer> {
    mem::non_null(sys::read_pointer(Offset::DamageManager.get()?)).add_offset(0x30)
}

toggle_command!(DrawHitboxes {
    is: { hitbox().read::<u8>().map(|value| value != 0) }
    set(state): {
        if state { enable()?; }
        Ok(hitbox().write(u8::from(state))?)
    }
});

toggle_command!(DrawEvents {
    is: { sys::read::<u8>(Offset::DrawEvent.get()?).map(|value| value != 0) }
    set(state): {
        if state { enable()?; }
        Ok(sys::write(Offset::DrawEvent.get()?, u8::from(state))?)
    }
});

toggle_command!(DrawSoundView {
    is: { sys::read::<u8>(Offset::DrawSoundView.get()?).map(|value| value != 0) }
    set(state): {
        if state { enable()?; }
        Ok(sys::write(Offset::DrawSoundView.get()?, u8::from(state))?)
    }
});

#[cfg(test)]
mod tests {
    /// The hook sits in the middle of a function, where the stack is aligned.
    #[test]
    fn the_draw_plans_are_allocated_on_an_aligned_stack() {
        const SAVES: std::ops::Range<usize> = 0x14..0x2b;
        let code: &[u8] = &include!("resources/LoadedEnableDraw.rs");
        let pushes = code[SAVES].iter().filter(|b| (0x50..0x58).contains(*b));
        let [0x48, 0x83, 0xec, reserved] = code[SAVES.end..SAVES.end + 4] else {
            panic!("sub rsp");
        };
        assert_eq!((pushes.count() * 8 + usize::from(reserved)) % 16, 0);
        assert_eq!(code[0x203..0x207], [0x48, 0x83, 0xc4, reserved]);
    }
}
