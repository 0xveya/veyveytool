pub use crate::obj_refs::target;
use {
    crate::{
        offsets::{
            code_cave::{hook_cave::HookCaveAddr, misc_cave::CaveAddr},
            module_offsets::Hook,
        },
        pointer_cache::ResolvedPtr,
        resources::ASM,
    },
    veyveytool_game::{toggle_command, unit_command, value_command, value_command_set},
    veyveytool_memory::{
        address::{Address, ChainReadExt, POINTER},
        sys::{install_hook, sys_error::SysResult},
    },
};

fn lock_off() -> SysResult {
    ResolvedPtr::LockTgtMan.get().add_offset(0x2821).write(0x1)
}

pub(crate) fn install_target_hook() -> SysResult {
    let mut fun = ASM.get_function("save_target");

    fun.patch::<POINTER>("saved_ptr_loc", CaveAddr::SavedTargetPointer);
    fun.patch_rel32(
        "hook_loc",
        HookCaveAddr::SaveTarget,
        Hook::LockedTargetPointer.add(8),
        4,
    );

    install_hook(
        &fun.bytes,
        HookCaveAddr::SaveTarget,
        Hook::LockedTargetPointer,
        8,
    )
}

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

value_command_set!(RepeatAction, u8 (cli_name = "target-repeat-action") {
    set(val): {
        Ok(target()?.repeat_act(val)?)
    }
});

toggle_command!(RepeatLastAction (cli_name = "target-repeat-last-action") {
    is: {
        target()?.is_repeat_act()
    }

    set(state): {
        Ok(target()?.set_repeat_last_act(state)?)
    }
});
