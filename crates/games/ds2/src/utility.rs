use {
    crate::{
        camera,
        code_switch::{CodeSwitch, ensure_known},
        game_state::{self, StateFlag},
        mem::*,
        offsets::{
            code_cave::CaveAddr,
            game_manager_imp::{
                self, game_data_manager_offsets::clearcount_ptr_offsets, save_load_system_offsets,
            },
            module_offsets::{BasePointer, Data, Function, Hook, Patch},
        },
        pointer_cache::ResolvedPtr,
        resources::asm_function,
        utils::player_loaded_check,
    },
    veyveytool_game::{toggle_command, unit_command, value_command},
    veyveytool_memory::{
        address::{Address, ChainReadExt, POINTER, Pointer},
        attached::is_32,
        sys::{
            call::Convention,
            install_hook, install_hook_and_patch_return_offset, read, read_pointer,
            sys_error::{SysError, SysResult},
            write, write_bytes,
        },
    },
};

unit_command!(Quitout {
    player_loaded_check()?;
    Ok(ResolvedPtr::GameManagerImp
        .get()
        .add_offset(game_manager_imp::QUITOUT)
        .write::<u8>(0x6)?)
});

value_command!(NewGameCycle, u8 {
    get: {
        ResolvedPtr::ClearCountPtr
            .get()
            .add_offset(clearcount_ptr_offsets::CLEARCOUNT)
            .read::<u8>()
    }

    set(val): {
        player_loaded_check()?;
        Ok(ResolvedPtr::ClearCountPtr
            .get()
            .add_offset(clearcount_ptr_offsets::CLEARCOUNT)
            .write::<u8>(val)?)
    }
});

unit_command!(TriggerNewGame {
    run_game_function(Function::TriggerNg, &[], Convention::Cdecl)
});

const VANILLA_MENU_PATCH_ORIGINAL: [u8; 2] = [0x0f, 0x85];
const SCHOLAR_MENU_PATCH_ORIGINAL: [u8; 2] = [0x75, 0xea];
toggle_command!(FastQuitout {
    is: {
        Ok(game_state::is_flag(StateFlag::FastQuitout))
    }

    set(state): {
        Ok(game_state::set_flag(StateFlag::FastQuitout, state)?)
    }
});

pub fn enable_skip_logos() -> SysResult {
    write::<u8>(Patch::SkipLogos, 0x1)
}

impl FastQuitout {
    pub(crate) fn is_hook(&self) -> SysResult<bool> {
        let patch_orig = if is_32() {
            VANILLA_MENU_PATCH_ORIGINAL
        } else {
            SCHOLAR_MENU_PATCH_ORIGINAL
        };
        read::<[u8; 2]>(Patch::MenuTransition).map(|val| val != patch_orig)
    }
    pub(crate) fn set_hook(&self, state: bool) -> SysResult {
        if state {
            let orig_instr_len = if is_32() { 5 } else { 8 };
            let patch_bytes = if is_32() { [0x0f, 0x84] } else { [0x74, 0xea] };
            write_bytes(Patch::MenuTransition, &patch_bytes)?;

            let mut fun = asm_function("faster_menu");
            fun.patch_rel32(
                "hook_loc",
                CaveAddr::FasterMenuHook,
                Hook::FasterMenu.ptr() + orig_instr_len,
                4,
            )?;
            install_hook(
                &fun.bytes,
                CaveAddr::FasterMenuHook,
                Hook::FasterMenu,
                orig_instr_len,
            )
        } else {
            let patch_orig = if is_32() {
                &VANILLA_MENU_PATCH_ORIGINAL
            } else {
                &SCHOLAR_MENU_PATCH_ORIGINAL
            };
            let hook_orig: &[u8] = if is_32() {
                &[0x33, 0xc5, 0x89, 0x45, 0xfc]
            } else {
                &[0x48, 0x89, 0x84, 0x24, 0x50, 0x01, 0x00, 0x0]
            };
            write_bytes(Patch::MenuTransition, patch_orig)?;
            write_bytes(Hook::FasterMenu, hook_orig)
        }
    }
}

const VANILLA_CREDITS_ORIGINAL: [u8; 6] = [0x81, 0xec, 0xfc, 0x01, 0x00, 0x00];
const SCHOLAR_CREDITS_ORIGINAL: [u8; 7] = [0x48, 0x81, 0xec, 0x20, 0x02, 0x00, 0x00];
toggle_command!(SkipCredits {
    is: {
        if is_32() {
            read::<[u8; 6]>(Hook::CreditsSkip)
                .map(|val| val != [0x81, 0xec, 0xfc, 0x01, 0x00, 0x00])
        } else {
            read::<[u8; 7]>(Hook::CreditsSkip)
                .map(|val| val != [0x48, 0x81, 0xec, 0x20, 0x02, 0x00, 0x00])
        }
    }

    set(state): {
        if state {
            let orig_instr_len = if is_32() { 6 } else { 7 };
            let modify_once = CaveAddr::CreditsModifyOnceFlag;
            let mut fun = asm_function("credits_skip");

            fun.patch::<POINTER>("modify_once_flag", modify_once);
            fun.patch_rel32(
                "hook_loc",
                CaveAddr::CreditsSkipHook,
                Hook::CreditsSkip.u64_address() + orig_instr_len,
                4,
            )?;

            write::<u8>(modify_once, 0x0)?;
            install_hook(&fun.bytes, CaveAddr::CreditsSkipHook, Hook::CreditsSkip, orig_instr_len)?;
        } else {
            let bytes: &[u8] =
                if is_32() { &VANILLA_CREDITS_ORIGINAL } else { &SCHOLAR_CREDITS_ORIGINAL };
            write_bytes(Hook::CreditsSkip, bytes)?;
        }
        Ok(())
    }
});

const DISABLE_ROLL_ORIGINAL: [u8; 2] = [0xb0, 0x01];
toggle_command!(DisableRoll {
    is: {
        read::<[u8; 2]>(Patch::NoRoll)
            .map(|val| val != DISABLE_ROLL_ORIGINAL)
    }

    set(state): {
        let bytes = if state { [0x30, 0xc0] } else { DISABLE_ROLL_ORIGINAL };
        Ok(write_bytes(Patch::NoRoll, &bytes)?)
    }
});

const DISABLE_BACKSTEP_ORIGINAL: [u8; 3] = [0x0f, 0x95, 0xc0];
toggle_command!(DisableBackstep {
    is: {
        read::<[u8; 3]>(Patch::NoBackstep)
            .map(|val| val != DISABLE_BACKSTEP_ORIGINAL)
    }

    set(state): {
        let bytes = if state { [0x30, 0xc0, 0x90] } else { DISABLE_BACKSTEP_ORIGINAL };
        Ok(write_bytes(Patch::NoBackstep, &bytes)?)
    }
});

/// Works out how fast a jump goes, from how fast the player is right then.
fn jump_speed() -> &'static [u8] {
    match is_32() {
        true => &[0x0f, 0x51, 0xc0, 0x0f, 0x29, 0x45, 0xb0],
        false => &[0x0f, 0x29, 0x44, 0x24, 0x20],
    }
}
toggle_command!(NoBabyJumps {
    is: { Ok(read::<u8>(Hook::JumpSpeed)? == 0xe9) }

    set(state): {
        let original = jump_speed();
        if state == NoBabyJumps.is()? {
            return Ok(());
        }
        if !state {
            return Ok(write_bytes(Hook::JumpSpeed, original)?);
        }
        ensure_known(Hook::JumpSpeed, &[original])?;
        let mut fun = asm_function("jump_speed");
        fun.patch::<POINTER>("game_man_imp", BasePointer::GameManagerImp);
        Ok(install_hook_and_patch_return_offset(
            fun,
            CaveAddr::JumpSpeedHook,
            Hook::JumpSpeed,
            original.len() as u64,
        )?)
    }
});

/// Whether the game ignores the actions bound to a double click, which delay
/// the ones of a single click.
fn no_double_click() -> SysResult<Pointer> {
    let app = read_pointer(BasePointer::KatanaMainApp);
    match is_32() {
        true => app
            .read_ptr(0x3c)
            .read_ptr(0x0)
            .read_ptr(0x4)
            .add_offset(0x39),
        false => app
            .read_ptr(0x60)
            .read_ptr(0x0)
            .read_ptr(0x8)
            .add_offset(0x6d),
    }
}
toggle_command!(DisableDoubleClick {
    is: { no_double_click().read::<u8>().map(|val| val != 0) }
    set(state): { Ok(no_double_click().write::<u8>(state as u8)?) }
});

const ALL_NO_AI: CodeSwitch = CodeSwitch {
    vanilla: (&[0x7f], &[0xeb]),
    scholar: (&[0x7f], &[0xeb]),
};
toggle_command!(AllDisableAi {
    is: { ALL_NO_AI.is(Patch::AllNoAi) }
    set(state): { ALL_NO_AI.set(Patch::AllNoAi, state) }
});

const HIDE_CHARACTERS: CodeSwitch = CodeSwitch {
    vanilla: (&[0x74, 0x05], &[0x75, 0x05]),
    scholar: (&[0x74, 0x05], &[0x75, 0x05]),
};
toggle_command!(HideCharacters {
    is: { HIDE_CHARACTERS.is(Patch::HideCharacters) }
    set(state): { HIDE_CHARACTERS.set(Patch::HideCharacters, state) }
});

const HIDE_MAP: CodeSwitch = CodeSwitch {
    vanilla: (&[0x0f, 0x88], &[0x0f, 0x89]),
    scholar: (&[0x0f, 0x88], &[0x0f, 0x89]),
};
toggle_command!(HideMap {
    is: { HIDE_MAP.is(Patch::HideMap) }
    set(state): { HIDE_MAP.set(Patch::HideMap, state) }
});

const DROP_RATE: CodeSwitch = CodeSwitch {
    vanilla: (&[0xf7, 0xf6], &[0x90; 2]),
    scholar: (&[0x41, 0xf7, 0xf2], &[0x90; 3]),
};
const VANILLA_DROP_COUNT_ORIGINAL: [u8; 5] = [0x0f, 0xb6, 0x51, 0x01, 0x40];
const SCHOLAR_DROP_COUNT_ORIGINAL: [u8; 5] = [0x41, 0x0f, 0xb6, 0x47, 0x01];
toggle_command!(GuaranteedDrop {
    is: { DROP_RATE.is(Patch::DropRate) }

    set(state): {
        DROP_RATE.set(Patch::DropRate, state)?;
        if state {
            let fun = asm_function("drop_count");
            install_hook_and_patch_return_offset(fun, CaveAddr::DropCountHook, Hook::DropCount, 5)?;
        } else {
            let original = if is_32() {
                VANILLA_DROP_COUNT_ORIGINAL
            } else {
                SCHOLAR_DROP_COUNT_ORIGINAL
            };
            write_bytes(Hook::DropCount, &original)?;
        }
        Ok(())
    }
});

value_command!(GameSpeed, f32 {
    get: {
        camera::game_speed().map_err(|error| {
            (error.downcast()).unwrap_or(SysError::UnsupportedFeature { feature: "Game speed" })
        })
    }
    set(val): { camera::set_game_speed(val) }
});

unit_command!(ForceSave {
    player_loaded_check()?;
    let system = ResolvedPtr::GameManagerImp
        .get()
        .read_ptr(game_manager_imp::SAVE_LOAD_SYSTEM)?;
    write::<i32>(system + save_load_system_offsets::REQUEST, 2)?;
    Ok(write::<u8>(system + save_load_system_offsets::REQUESTED, 1)?)
});

pub fn get_area_id() -> SysResult<u32> {
    read::<u32>(Data::MapId)
}
