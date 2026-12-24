use {
    crate::{
        mem::{player_loaded_check, run_custom_function},
        offsets::{
            code_cave::{event_cave::EventCaveAddr, hook_cave::HookCaveAddr},
            module_offsets::{BasePointer, Function},
        },
        pointer_cache::ResolvedPtr,
        resources::{ASM, bosses::Boss},
    },
    veyveytool_game::{command::ToggleCommand, event_flags, impl_event_logger, toggle_command},
    veyveytool_memory::asm::DWORD,
    veyveytool_memory::{
        address::POINTER,
        sys::{
            install_hook_and_patch_return_offset, read, sys_error::SysResult, write, write_bytes,
        },
    },
};

pub fn set_event_flag(event_id: u32, state: bool) -> anyhow::Result<()> {
    player_loaded_check()?;
    let mut fun = ASM.get_function("set_event");
    fun.patch::<POINTER>("sprj_event_flag_man_ptr", BasePointer::SprjEventFlagMan);
    fun.patch::<DWORD>("event_id", event_id);
    fun.patch::<DWORD>("state", state as u32);
    fun.patch::<POINTER>("fn_set_event", Function::SetEvent);
    run_custom_function(fun)
}

pub fn get_event_flag(event_id: u32) -> SysResult<bool> {
    event_flags::is_on(ResolvedPtr::SprjEventFlagMan.get()?.address, event_id)
}

impl_event_logger!(
    BbEventLogger,
    "bloodborne",
    EventCaveAddr::EventLogWriteIdx,
    EventCaveAddr::EventLogBuffer,
    Function::SetEvent,
    HookCaveAddr::EventLog
);

const EVENT_LOG_HOOK_ORIGINAL: [u8; 6] = [0x41, 0x89, 0xd0, 0x8b, 0x4f, 0x1c];
toggle_command!(StartEventLogger {
    is: {
        read::<[u8; 6]>(Function::SetEvent)
            .map(|bytes| bytes != EVENT_LOG_HOOK_ORIGINAL)
    }
    set(state): {
        match state {
            true => {
                let mut fun = ASM.get_function("event_log");
                fun.patch::<POINTER>("write_index", EventCaveAddr::EventLogWriteIdx);
                fun.patch::<POINTER>("buffer", EventCaveAddr::EventLogBuffer);
                install_hook_and_patch_return_offset(fun, HookCaveAddr::EventLog, Function::SetEvent, 6)?;
            }
            false => write_bytes(Function::SetEvent, &EVENT_LOG_HOOK_ORIGINAL)?,
        }
        Ok(())
    }
});

toggle_command!(NightTime {
    is: {
        get_event_flag(5901)
    }

    set(state): {
        set_event_flag(5901, state)
    }
});

toggle_command!(BloodMoon {
    is: {
        get_event_flag(5902)
    }

    set(state): {
        set_event_flag(5902, state)
    }
});

impl Boss {
    /// Brings it back the next time its area loads.
    pub fn revive(&self) -> anyhow::Result<()> {
        set_event_flag(self.death_flag, false)
    }
}
