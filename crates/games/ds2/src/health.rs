//! The two places where characters get damage: where a hit is worked out, and
//! where health goes down for any reason.
use {
    crate::{
        code_switch::ensure_known,
        game_state::{self, StateFlag},
        offsets::{
            code_cave::CaveAddr,
            module_offsets::{BasePointer, Hook},
        },
        resources::asm_function,
    },
    anyhow::Result,
    veyveytool_memory::{
        address::POINTER,
        attached::is_32,
        sys::{install_hook_and_patch_return_offset, read, sys_error::SysResult, write_bytes},
    },
};

const FLAGS: [StateFlag; 4] = [
    StateFlag::PlayerNoDamage,
    StateFlag::TargetNoDamage,
    StateFlag::AllNoDamage,
    StateFlag::AllNoDeath,
];

/// Writes the new health.
fn lose_health() -> &'static [u8] {
    match is_32() {
        true => &[0x89, 0x8e, 0xfc, 0x00, 0x00, 0x00],
        false => &[0x89, 0x83, 0x68, 0x01, 0x00, 0x00],
    }
}

pub(crate) fn is(flag: StateFlag) -> SysResult<bool> {
    Ok(read::<u8>(flag.address())? != 0 && !has(Hook::PlayerNoDamage, lose_health())?)
}

fn has(site: Hook, original: &[u8]) -> SysResult<bool> {
    Ok(read::<[u8; 8]>(site)?.starts_with(original))
}

pub(crate) fn set(flag: StateFlag, state: bool) -> Result<()> {
    game_state::set_flag(flag, state)?;
    let mut wanted = false;
    for flag in FLAGS {
        wanted |= read::<u8>(flag.address())? != 0;
    }
    if !wanted {
        return Ok(write_bytes(Hook::PlayerNoDamage, lose_health())?);
    }
    let mut fun = asm_function("keep_health");
    fun.patch::<POINTER>("flags", StateFlag::PlayerNoDamage.address());
    fun.patch::<POINTER>("game_man_imp", BasePointer::GameManagerImp);
    fun.patch::<POINTER>("saved_target", CaveAddr::SavedTargetPointer);
    Ok(install_hook_and_patch_return_offset(
        fun,
        CaveAddr::KeepHealthHook,
        Hook::PlayerNoDamage,
        6,
    )?)
}

fn deal_damage() -> &'static [u8] {
    match is_32() {
        true => &[0x53, 0x56, 0x8b, 0x75, 0x0c],
        false => &[0x0f, 0x29, 0x74, 0x24, 0x20],
    }
}

pub(crate) fn is_one_shot() -> SysResult<bool> {
    // A jump, not just other code of a version that has it elsewhere.
    Ok(read::<u8>(Hook::DamageDealt)? == 0xe9)
}

pub(crate) fn set_one_shot(state: bool) -> Result<()> {
    let is_on = is_one_shot()?;
    if state == is_on {
        return Ok(());
    }
    if !state {
        return Ok(write_bytes(Hook::DamageDealt, deal_damage())?);
    }
    ensure_known(Hook::DamageDealt, &[deal_damage()])?;
    let mut fun = asm_function("one_shot");
    fun.patch::<POINTER>("game_man_imp", BasePointer::GameManagerImp);
    Ok(install_hook_and_patch_return_offset(
        fun,
        CaveAddr::DamageDealtHook,
        Hook::DamageDealt,
        5,
    )?)
}
