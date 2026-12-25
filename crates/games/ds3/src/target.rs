pub use crate::obj_refs::target;
use {
    crate::{
        chr_ins::{self, Flag},
        offsets::{code_cave::CaveAddr, module_offsets::Hook},
        resources::ASM,
        utility::is_hooked,
        utils::found,
    },
    veyveytool_game::{
        code_switch::ensure_known, toggle_command, unit_command, value_command, value_command_set,
    },
    veyveytool_memory::asm::DWORD,
    veyveytool_memory::{
        address::{Address, ChainReadExt, POINTER},
        slice_ops::write_to_slice,
        sys::{
            install_hook, install_hook_and_patch_return_offset, read, sys_error::SysResult,
            write_bytes,
        },
    },
};

const TARGET_HOOK_BYTES_ORIGINAL: [u8; 7] = [0x48, 0x8b, 0x80, 0, 0, 0, 0];
toggle_command!(SaveTargetHook {
    is: {
        read::<u8>(Hook::LockedTargetPointer)
            .map(|val| val != 0x48)
    }

    set(state): {
        if state {
            let mut fun = ASM.get_function("save_target_hook");
            fun.patch::<POINTER>("saved_pointer_loc", CaveAddr::SavedTargetPointer);
            fun.patch::<DWORD>("modules_offset", chr_ins::modules_offset());
            fun.patch_rel32("hook_loc", CaveAddr::SaveTargetHook, Hook::LockedTargetPointer.add(7), 4)?;
            install_hook(&fun.bytes, CaveAddr::SaveTargetHook, Hook::LockedTargetPointer, 7)?;
        } else {
            let mut bytes = TARGET_HOOK_BYTES_ORIGINAL;
            write_to_slice::<i32>(&mut bytes, 3, chr_ins::modules_offset())?;
            write_bytes(Hook::LockedTargetPointer, &bytes)?;
        }
        Ok(())
    }
});

unit_command!(Kill (cli_name = "target-kill") {
    Ok(target()?.kill()?)
});

value_command!(Health, i32 (cli_name = "target-health") {
    get: { target()?.get_hp() }
    set(val): { Ok(target()?.set_hp(val)?) }
});

value_command!(HealthPercentage, f32 (display = "Health %") (cli_name = "target-health-percentage") {
    get: { target()?.get_hp_pct() }
    set(val): { target()?.set_hp_pct(val) }
});

value_command_set!(RepeatAction, u8 (cli_name = "target-repeat-action") {
    set(val): { Ok(target()?.repeat_act(val)?) }
});

toggle_command!(RepeatLastAction (cli_name = "target-repeat-last-action") {
    is: { Ok(target()?.repeating_act()?.is_some()) }
    set(state): { target()?.repeat_last_act(state) }
});

toggle_command!(NoDamage (cli_name = "target-no-damage") {
    is: { target()?.is_no_damage() }
    set(state): { Ok(target()?.set_no_damage(state)?) }
});

toggle_command!(NoStagger (cli_name = "target-no-stagger") {
    is: { target()?.is_infinite_poise() }
    set(state): { Ok(target()?.set_infinite_poise(state)?) }
});

value_command!(Speed, f32 (cli_name = "target-speed") {
    get: { target()?.animation_speed().read::<f32>() }
    set(value): {
        anyhow::ensure!(value.is_finite() && value >= 0., "Enter a nonnegative target speed");
        Ok(target()?.animation_speed().write::<f32>(value)?)
    }
});

toggle_command!(DisableAi (cli_name = "target-disable-ai") {
    is: { target()?.flag(Flag::DisableAi) }
    set(state): { Ok(target()?.set_flag(Flag::DisableAi, state)?) }
});

toggle_command!(NoAttack (cli_name = "target-no-attack") {
    is: { target()?.flag(Flag::NoAttack) }
    set(state): { Ok(target()?.set_flag(Flag::NoAttack, state)?) }
});

toggle_command!(NoMove (cli_name = "target-no-move") {
    is: { target()?.flag(Flag::NoMove) }
    set(state): { Ok(target()?.set_flag(Flag::NoMove, state)?) }
});

const UPDATE_AI_ORIGINAL: [u8; 5] = [0x48, 0x89, 0x5c, 0x24, 0x08];
toggle_command!(DisableAiExceptTarget {
    is: { is_hooked(found(Hook::UpdateAi, "Only the target's AI")?) }

    set(state): {
        let site = found(Hook::UpdateAi, "Only the target's AI")?;
        if is_hooked(site)? == state {
            return Ok(());
        }
        if !state {
            return Ok(write_bytes(site, &UPDATE_AI_ORIGINAL)?);
        }
        ensure_known(site, &[&UPDATE_AI_ORIGINAL])?;
        let mut fun = ASM.get_function("only_target_ai");
        fun.patch::<POINTER>("saved_target", CaveAddr::SavedTargetPointer);
        Ok(install_hook_and_patch_return_offset(fun, CaveAddr::OnlyTargetAiHook, site, 5)?)
    }
});
