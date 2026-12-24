mod event_commands;
mod scripts;
pub use scripts::*;
use {
    crate::{
        mem::run_custom_function,
        offsets::{code_cave::CaveAddr, module_offsets::Function},
        resources::{asm_function, map_ids::MapId},
        utils::area_check,
    },
    veyveytool_memory::asm::DWORD,
    veyveytool_memory::{address::POINTER, sys::write_args},
};

struct EsdEventScript {
    map_id: MapId,
    functions: &'static [EventCommand],
}

struct EventCommand {
    event_id: i32,
    params: [i32; 3],
    params_len: u32,
}

fn execute_esd_event(event: &EventCommand, map_id: MapId) -> anyhow::Result<()> {
    area_check(map_id)?;

    write_args(CaveAddr::EzStateParams, &event.params)?;

    let mut fun = asm_function("ezstate_execute_event");

    fun.patch::<DWORD>("event_id", event.event_id);
    fun.patch::<POINTER>("fn_event_ctor", Function::EzStateExternalEventCtor);
    fun.patch::<DWORD>("map_id", map_id as u32);
    fun.patch::<DWORD>("params_len", event.params_len);
    fun.patch::<POINTER>("params_loc", CaveAddr::EzStateParams);
    fun.patch::<POINTER>("fn_execute_event", Function::EzStateExecuteEvent);

    run_custom_function(fun)
}

impl EsdEventScript {
    fn execute(&self) -> anyhow::Result<()> {
        self.functions
            .iter()
            .try_for_each(|fun| execute_esd_event(fun, self.map_id))
    }
}

impl EventCommand {
    const fn new(event_id: i32, params: &[i32]) -> Self {
        match params {
            [] => Self {
                event_id,
                params: [0; 3],
                params_len: 0,
            },
            [a] => Self {
                event_id,
                params: [*a, 0, 0],
                params_len: 1,
            },
            [a, b] => Self {
                event_id,
                params: [*a, *b, 0],
                params_len: 2,
            },
            [a, b, c] => Self {
                event_id,
                params: [*a, *b, *c],
                params_len: 3,
            },
            _ => panic!("too many params"),
        }
    }
}
