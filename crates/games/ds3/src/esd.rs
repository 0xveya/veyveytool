use {
    crate::{
        mem::run_custom_function,
        offsets::{code_cave::CaveAddr, module_offsets::Function},
        resources::ASM,
        utils::player_loaded_check,
    },
    veyveytool_memory::asm::DWORD,
    veyveytool_memory::{address::POINTER, sys::write_args},
};

pub struct TalkCommand {
    pub name: &'static str,
    pub id: u32,
    pub params: &'static [i32],
}

impl TalkCommand {
    pub fn execute(&self) -> anyhow::Result<()> {
        execute_talk_command(self.id, self.params)
    }
}

fn execute_talk_command(command_id: u32, params: &'static [i32]) -> anyhow::Result<()> {
    player_loaded_check()?;
    write_args(CaveAddr::TalkCommandArgs, params)?;

    let mut fun = ASM.get_function("execute_talk_command");

    fun.patch::<DWORD>("command_id", command_id);
    fun.patch::<POINTER>("fn_event_ctor", Function::EzStateExternalEventCtor);
    fun.patch::<DWORD>("params_len", params.len() as u32);
    fun.patch::<POINTER>("params_loc", CaveAddr::TalkCommandArgs);
    fun.patch::<POINTER>("fn_execute_event", Function::ExecuteTalkCommand);

    run_custom_function(fun)
}
