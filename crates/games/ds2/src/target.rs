pub use crate::obj_refs::target;
use {
    crate::{
        enemy,
        game_state::StateFlag,
        health,
        offsets::{code_cave::CaveAddr, module_offsets::Hook},
        resources::asm_function,
    },
    veyveytool_game::{toggle_command, unit_command, value_command, value_command_set},
    veyveytool_memory::{
        address::{Address, POINTER},
        attached::is_32,
        sys::{install_hook, read, sys_error::SysResult, write, write_bytes},
    },
};

/// Attack ids from here to [`COMBOS_END`] are attack 10 onward as a combo.
const COMBOS: i32 = 50;
const COMBOS_END: i32 = 70;
const FIRST_COMBO: i32 = 10;
/// Attack ids from here on aren't attacks, like going up a ladder.
const ATTACKS_END: i32 = 30;
/// Added to an attack's number when it begins with a dash.
const DASH: u32 = 100;

/// The number of the attack the game means by `id`.
pub fn attack_of(id: i32) -> Option<u32> {
    let number = match id {
        COMBOS..COMBOS_END => id - COMBOS + FIRST_COMBO,
        id => Some(id).filter(|id| (0..ATTACKS_END).contains(id))?,
    };
    number.try_into().ok()
}

/// The id that makes the game do attack `number`.
pub fn id_of(number: u32) -> Option<i32> {
    let number = i32::try_from(number % DASH).ok()?;
    match number {
        ATTACKS_END.. => None,
        FIRST_COMBO.. => Some(number - FIRST_COMBO + COMBOS),
        _ => Some(number),
    }
}

const SAVE_TARGET_ORIGINAL_VANILLA: [u8; 6] = [0x89, 0xb7, 0xb8, 0x00, 0x00, 0x00];
const SAVE_TARGET_ORIGINAL_SCHOLAR: [u8; 7] = [0x48, 0x89, 0xbb, 0xc0, 0x00, 0x00, 0x00];
toggle_command!(SaveTargetHook {
    is: {
        if is_32() {
            read::<[u8; 6]>(Hook::LockedTargetPointer)
                .map(|val| val != SAVE_TARGET_ORIGINAL_VANILLA)
        } else {
            read::<[u8; 7]>(Hook::LockedTargetPointer)
                .map(|val| val != SAVE_TARGET_ORIGINAL_SCHOLAR)
        }
    }

    set(state): {
        if state {
            let orig_instr_len = if is_32() { 6 } else { 7 };

            let mut fun = asm_function("save_target_hook");

            fun.patch::<POINTER>("saved_ptr_loc", CaveAddr::SavedTargetPointer);
            fun.patch_rel32(
                "hook_loc",
                CaveAddr::SaveTargetHook,
                Hook::LockedTargetPointer.ptr() + orig_instr_len,
                4,
            )?;
            install_hook(
                &fun.bytes,
                CaveAddr::SaveTargetHook,
                Hook::LockedTargetPointer,
                orig_instr_len,
            )?;
        } else {
            let bytes: &[u8] = match is_32() {
                true => &SAVE_TARGET_ORIGINAL_VANILLA,
                false => &SAVE_TARGET_ORIGINAL_SCHOLAR,
            };
            write_bytes(Hook::LockedTargetPointer, bytes)?;
        }
        Ok(())
    }
});

value_command!(Health, i32 (cli_name = "target-health") {
    get: {
        target()?.get_hp()
    }
    set(val): {
        Ok(target()?.set_hp(val)?)
    }
});

value_command!(HealthPercentage, f32 (display = "Health %") (cli_name = "target-health-percentage") {
    get: {
        target()?.get_hp_pct()
    }

    set(val): {
        target()?.set_hp_pct(val)
    }
});

unit_command!(Kill (cli_name = "target-kill") {
    Ok(target()?.set_hp(0)?)
});

value_command_set!(RepeatAction, i32 (cli_name = "target-repeat-action") {
    set(val): {
        Ok(target()?.repeat_action(val)?)
    }
});

toggle_command!(RepeatLastAction (cli_name = "target-repeat-last-action") {
    is: {
        target()?.is_action_repeating()
    }

    set(state): {
        target()?.repeat_last_action(state)
    }
});

toggle_command!(NoDamage (cli_name = "target-no-damage") {
    is: { health::is(StateFlag::TargetNoDamage) }
    set(state): { health::set(StateFlag::TargetNoDamage, state) }
});

value_command!(Speed, f32 (cli_name = "target-speed") {
    get: { target()?.speed() }
    set(val): { target()?.set_speed(val) }
});

toggle_command!(DisableAi (cli_name = "target-disable-ai") {
    is: {
        target()?.is_ai_disabled()
    }

    set(state): {
        Ok(target()?.set_disable_ai(state)?)
    }
});

toggle_command!(DisableAiExceptTarget {
    is: {
        read::<u8>(CaveAddr::DisableAllExceptTarget).map(|val| val != 0)
    }

    set(state): {
        let byte = match state {
            true => {
                enemy::install_disable_ai_hook()?;
                1
            }
            false => 0,
        };
        Ok(write::<u8>(CaveAddr::DisableAllExceptTarget, byte)?)
    }
});

#[cfg(test)]
mod tests {
    use super::{attack_of, id_of};

    #[test]
    fn attacks_and_combos_have_ids() {
        assert_eq!(attack_of(7), Some(7));
        assert_eq!(attack_of(0x32), Some(10));
        assert_eq!(
            (attack_of(30), attack_of(-1), attack_of(70)),
            (None, None, None)
        );
        for number in 0..30 {
            assert_eq!(attack_of(id_of(number).unwrap()), Some(number));
            assert_eq!(id_of(number + 100), id_of(number), "with a dash");
        }
        assert_eq!(id_of(45), None);
    }
}
