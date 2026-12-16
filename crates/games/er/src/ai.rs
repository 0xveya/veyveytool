use {
    crate::{
        mem::run_game_function,
        offsets::module_offsets::Function,
    },
    veyveytool_memory::{address::Pointer, sys::call::Arg},
};

pub fn add_cool_time(ai_think_ptr: Pointer, animation_id: u32) -> anyhow::Result<()> {
    let args = [Arg::Ptr(ai_think_ptr), Arg::U32(animation_id)];

    run_game_function(Function::AddCoolTime, &args)
}
