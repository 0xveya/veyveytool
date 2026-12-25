pub use crate::obj_refs::target;
use {
    crate::{
        chr_ins::ResolvedChrPtr,
        offsets::{
            chr_ins::{CHR_RESIST_MODULE, bit_flags},
            code_cave::CaveAddr,
            lock_tgt_man_imp,
            module_offsets::Hook,
        },
        phase_transition,
        pointer_cache::ResolvedPtr,
        resources::ASM,
    },
    veyveytool_game::{
        act_array::ActArray, toggle_command, unit_command, value_command, value_command_set,
    },
    veyveytool_memory::asm::DWORD,
    veyveytool_memory::{
        address::{Address, ChainReadExt, POINTER},
        sys::{
            install_hook, read, read_pointer,
            sys_error::{SysError, SysResult},
            write, write_bytes,
        },
    },
};

pub fn unlock() -> SysResult {
    ResolvedPtr::LockTgtMan
        .get()
        .add_offset(lock_tgt_man_imp::IS_LOCKED)
        .write::<u8>(0x0)
}

const TARGET_HOOK_BYTES_ORIGINAL: [u8; 7] = [0x48, 0x8b, 0x8f, 0x88, 0x00, 0x00, 0x00];
toggle_command!(SaveTargetHook {
    is: {
        read::<[u8; 7]>(Hook::LockedTargetPointer)
            .map(|val| val != TARGET_HOOK_BYTES_ORIGINAL)
    }

    set(state): {
        if state {
            let mut fun = ASM.get_function("save_target_hook");
            fun.patch::<POINTER>("saved_pointer_loc", CaveAddr::SavedTargetPointer);
            fun.patch_rel32("hook_loc", CaveAddr::SaveTargetHook, Hook::LockedTargetPointer.add(7), 4)?;
            install_hook(&fun.bytes, CaveAddr::SaveTargetHook, Hook::LockedTargetPointer, 7)?;
        } else {
            write_bytes(Hook::LockedTargetPointer, &TARGET_HOOK_BYTES_ORIGINAL)?;
        }
        Ok(())
    }
});

value_command!(Health, i32 (cli_name = "target-health") {
    get: {
        target()?.get_current_hp()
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

unit_command!(NextPhase (cli_name = "target-next-phase") {
    phase_transition::target_next_phase()
});

value_command_set!(RepeatAction, u8 (cli_name = "target-repeat-action") {
    set(val): {
        Ok(target()?.repeat_act(val)?)
    }
});

value_command_set!(ForceActSequence, ActArray (cli_name = "target-force-act-sequence") {
    set(val): {
        let bytes = val.as_dword_le_bytes();
        anyhow::ensure!((4..=40).contains(&bytes.len()), "Use 1 to 10 acts");
        let orig_instr_off = crate::offsets::chr_ins::ai_think_offsets::force_act();

        let location = CaveAddr::ForceActSequenceHook;
        let npc_think_param_id = target()?.npc_think_param_id()?;

        let mut fun = ASM.get_function("force_act_sequence_hook");

        fun.patch::<POINTER>("should_run_flag", CaveAddr::ActSequenceShouldRun);
        fun.patch::<DWORD>("npc_think_param_id", npc_think_param_id);
        fun.patch::<POINTER>("current_idx", CaveAddr::CurrentActIdx);
        fun.patch::<POINTER>("act_array", CaveAddr::ActArray);
        fun.patch::<DWORD>("orig_instr_off", orig_instr_off);
        fun.patch::<DWORD>("act_count", (bytes.len() / 4) as u32);
        fun.patch_rel32("hook_loc", location, Hook::GetForceActIdx.add(7), 4)?;

        write::<u8>(CaveAddr::ActSequenceShouldRun, 0)?;
        write_bytes(CaveAddr::ActArray, &bytes)?;
        write::<i32>(CaveAddr::CurrentActIdx, 0)?;
        install_hook(&fun.bytes, location, Hook::GetForceActIdx, 7)?;
        Ok(write::<u8>(CaveAddr::ActSequenceShouldRun, 1)?)
    }
});

unit_command!(ResetPosition (cli_name = "target-reset-position") {
    target()?.reset_position()
});

toggle_command!(NoDamage (cli_name = "target-no-damage") {
    is: {
        target()?.is_no_damage()
    }

    set(state): {
        Ok(target()?.set_no_damage(state)?)
    }
});

const TARGET_STAGGER_HOOK_BYTES_ORIGINAL: [u8; 8] =
    [0x48, 0x8b, 0x41, 0x08, 0x83, 0x48, 0x2c, 0x08];
toggle_command!(NoStagger (cli_name = "target-no-stagger") {
    is: {
        read::<[u8; 8]>(Hook::TargetNoStagger)
            .map(|val| val != TARGET_STAGGER_HOOK_BYTES_ORIGINAL)
    }

    set(state): {
        if state {
            let mut fun = ASM.get_function("target_stagger_hook");
            fun.patch::<POINTER>("target_ptr_loc", CaveAddr::SavedTargetPointer);
            fun.patch_rel32("hook_loc", CaveAddr::TargetStaggerHook, Hook::TargetNoStagger.add(8), 4)?;
            install_hook(&fun.bytes, CaveAddr::TargetStaggerHook, Hook::TargetNoStagger, 8)?;
        } else {
            write_bytes(Hook::TargetNoStagger, &TARGET_STAGGER_HOOK_BYTES_ORIGINAL)?;
        }
        Ok(())
    }
});

toggle_command!(DisableAi (cli_name = "target-disable-ai") {
    is: {
        target()?.is_disable_ai()
    }

    set(state): {
        Ok(target()?.set_disable_ai(state)?)
    }
});

toggle_command!(RepeatLastAction (cli_name = "target-repeat-last-action") {
    is: {
        target()?.is_repeat_act()
    }

    set(state): {
        target()?.set_repeat_last_act(state)
    }
});

value_command!(Speed, f32 (cli_name = "target-speed") {
    get: { target()?.get_animation_speed() }
    set(value): {
        anyhow::ensure!(value.is_finite() && value >= 0., "Enter a nonnegative target speed");
        Ok(target()?.set_animation_speed(value)?)
    }
});

toggle_command!(NoAttack (cli_name = "target-no-attack") {
    is: { target()?.flags().is_bit_set(bit_flags::NO_ATTACK) }
    set(state): { Ok(target()?.flags().set_bit(bit_flags::NO_ATTACK, state)?) }
});

toggle_command!(NoMove (cli_name = "target-no-move") {
    is: { target()?.flags().is_bit_set(bit_flags::NO_MOVE) }
    set(state): { Ok(target()?.flags().set_bit(bit_flags::NO_MOVE, state)?) }
});

fn targeting_flags() -> SysResult<veyveytool_memory::address::Pointer> {
    target()?
        .get_ptr(ResolvedChrPtr::AiThink)
        .read_ptr(0xc480)
        .add_offset(0xc9)
}

toggle_command!(TargetingView (cli_name = "target-targeting-view") {
    is: { targeting_flags().is_bit_set(1 << 3) }
    set(state): { Ok(targeting_flags().set_bit(1 << 3, state)?) }
});

value_command_set!(RequestAnimation, i32 (cli_name = "target-animation") {
    set(id): {
        anyhow::ensure!(id >= 0, "Enter a nonnegative animation ID");
        Ok(target()?.get_ptr(ResolvedChrPtr::AiThink).add_offset(0xc428).write(id)?)
    }
});

#[derive(Clone, Copy, Debug)]
pub struct Resistance {
    pub current: i32,
    pub max: i32,
    pub immune: bool,
}

/// Poison, rot, bleed, frost, sleep, in status-meter order.
pub fn resistances(chr: &mut crate::chr_ins::ChrIns) -> SysResult<[Resistance; 5]> {
    let meters = chr
        .get_ptr(ResolvedChrPtr::Modules)
        .read_ptr(CHR_RESIST_MODULE)
        .add_offset(0x10)
        .read::<[i32; 13]>()?;
    let npc = chr.get_ptr(ResolvedChrPtr::AiThink).read_ptr(0x18)?;
    let poison_rot = read::<[i32; 2]>(npc + 0x64)?;
    let others = read::<[i32; 4]>(npc + 0x178)?;
    let meter = |index: usize, immune| Resistance {
        current: meters[index],
        max: meters[index + 7],
        immune,
    };
    Ok([
        meter(0, poison_rot[0] == 90000),
        meter(1, poison_rot[1] == 90010),
        meter(2, others[0] == 90020),
        meter(4, others[2] == 90040),
        meter(5, others[3] == 90300),
    ])
}

/// Raw damage multipliers in standard, slash, strike, thrust, magic, fire,
/// lightning and holy order.
pub fn defenses(chr: &mut crate::chr_ins::ChrIns) -> SysResult<[f32; 8]> {
    chr.get_ptr(ResolvedChrPtr::AiThink)
        .read_ptr(0x18)
        .add_offset(0x1a4)
        .read()
}

toggle_command!(NoHeal (cli_name = "target-no-heal") {
    is: { crate::scanned::TARGET_NO_HEAL.is() }
    set(state): {
        if state {
            target()?;
        }
        crate::scanned::TARGET_NO_HEAL.set(state)
    }
});

toggle_command!(DisableAllExceptTarget (display = "Disable AI Except Target") (cli_name = "target-only-ai") {
    is: { crate::scanned::ONLY_TARGET_AI.is() }
    set(state): {
        if state {
            target()?;
        }
        crate::scanned::ONLY_TARGET_AI.set(state)
    }
});

/// The update-priority list of every loaded character, as begin/end
/// pointers inside `WorldChrMan`.
fn update_list() -> (i32, i32) {
    use veyveytool_memory::{
        attached::version,
        game_version::EldenRingVersion::{self, *},
    };
    match version::<EldenRingVersion>() {
        Some(v) if v <= Version1_6_0 => (0x18f10, 0x18f18),
        Some(Version1_7_0 | Version2_0_0) => (0x1f1b0, 0x1f1b8),
        Some(Version2_7_2) => (0x1f1c8, 0x1f1d0),
        _ => (0x1f1b8, 0x1f1c0),
    }
}

/// Characters with this ID are left alone, like TarnishedTool does.
const SKIPPED_CHR_ID: u32 = 80_000_000;
const CHR_ID: u64 = 0x60;

unit_command!(KillAllButTarget (display = "Kill All But Target") (cli_name = "target-kill-others") {
    let keep = target()?.base;
    let world = ResolvedPtr::WorldChrMan.get()?;
    let player = read_pointer(world.add(crate::offsets::world_chr_man::player_ins()))?;
    anyhow::ensure!(!player.is_null(), "Player not loaded");
    let player_class = read::<u64>(player)?;
    let (begin, end) = update_list();
    let (begin, end) = (read::<u64>(world.add(begin))?, read::<u64>(world.add(end))?);
    anyhow::ensure!(begin <= end && end - begin <= 0x10000 * 8, "Character list unavailable");
    for slot in (begin..end).step_by(8) {
        let chr = read_pointer(slot)?;
        if chr.is_null() || chr == keep || read::<u64>(chr)? == player_class {
            continue;
        }
        if read::<u32>(u64::from(chr) + CHR_ID)? == SKIPPED_CHR_ID {
            continue;
        }
        match crate::chr_ins::ChrIns::new(chr).set_hp(0) {
            // It is only just appearing or already going.
            Err(SysError::NullPointer { .. }) => {}
            killed => killed?,
        }
    }
    Ok(())
});
