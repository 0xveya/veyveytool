use {
    crate::{
        mem::run_custom_function,
        offsets::{
            code_cave::CaveAddr,
            module_offsets::{BasePointer, Function},
        },
        resources::ASM,
        utils::player_loaded_check,
    },
    veyveytool_memory::asm::DWORD,
    veyveytool_memory::{address::POINTER, slice_ops::*, sys::write_args},
};

fn execute_emevd_command(group_id: i32, command_id: i32, args: &[u8]) -> anyhow::Result<()> {
    anyhow::ensure!(args.len() <= 0x30, "Too many event command arguments");
    write_args(CaveAddr::EmevdArgs, args)?;

    let mut fun = ASM.get_function("execute_emevd_command");

    fun.patch::<POINTER>("fn_emk_event_ins_ctor", Function::EmkEventInsCtor);
    fun.patch::<DWORD>("group_id", group_id);
    fun.patch::<DWORD>("command_id", command_id);
    fun.patch::<POINTER>("args_loc", CaveAddr::EmevdArgs);
    fun.patch::<POINTER>("cs_emk_system", BasePointer::CsEmkSystem);
    fun.patch::<POINTER>("fn_emevd_switch", Function::EmevdSwitch);

    run_custom_function(fun)
}

pub fn set_night() -> anyhow::Result<()> {
    let mut param_data: [u8; 20] = [0x0; 20];
    write_to_slice::<u8>(&mut param_data, 0, 20)?;
    write_to_slice::<u8>(&mut param_data, 5, 1)?;
    write_to_slice::<f32>(&mut param_data, 8, 0.75_f32)?;
    write_to_slice::<f32>(&mut param_data, 12, 2.0_f32)?;
    write_to_slice::<f32>(&mut param_data, 16, 0.0_f32)?;
    execute_emevd_command(2001, 4, &param_data)
}

pub fn rest() -> anyhow::Result<()> {
    player_loaded_check()?;
    execute_emevd_command(2004, 47, &[])
}

pub fn reset_character_position(entity_id: u32) -> anyhow::Result<()> {
    player_loaded_check()?;
    let mut param_data: [u8; 20] = [0x0; 20];
    write_to_slice::<u32>(&mut param_data, 0, entity_id)?;
    execute_emevd_command(2004, 81, &param_data)
}

pub fn force_animation_playback(
    entity_id: u32,
    animation_id: u32,
    should_loop: bool,
    should_wait_for_completion: bool,
    ignore_wait_for_transition: bool,
) -> anyhow::Result<()> {
    let mut param_data: [u8; 20] = [0x0; 20];
    write_to_slice::<u32>(&mut param_data, 0, entity_id)?;
    write_to_slice::<u32>(&mut param_data, 4, animation_id)?;
    write_to_slice::<u8>(&mut param_data, 8, should_loop as u8)?;
    write_to_slice::<u8>(&mut param_data, 9, should_wait_for_completion as u8)?;
    write_to_slice::<u8>(&mut param_data, 10, ignore_wait_for_transition as u8)?;
    execute_emevd_command(2003, 18, &param_data)
}

/// A bullet of the player's team that starts at a point of a character.
pub fn shoot_bullet(from: u32, point: i32, behavior: i32) -> anyhow::Result<()> {
    const PLAYER: i32 = 10000;
    player_loaded_check()?;
    let angles = [0, 1, 0];
    let args = [PLAYER, from.cast_signed(), point, behavior]
        .into_iter()
        .chain(angles)
        .flat_map(i32::to_le_bytes)
        .collect::<Vec<_>>();
    execute_emevd_command(2003, 5, &args)
}
