use {
    crate::{
        mem::run_game_function,
        offsets::{
            code_cave::CaveAddr,
            module_offsets::{BasePointer, Function},
        },
        pointer_cache::ResolvedPtr,
        resources::{
            ASM,
            bonfires::{BONFIRES, Bonfire},
            bosses::Boss,
        },
        utils::{dlc_check, found, player_loaded_check},
    },
    anyhow::Context,
    veyveytool_game::{
        command::ToggleCommand, impl_event_logger, map_flags, toggle_command, unit_command,
    },
    veyveytool_memory::{
        address::{Address, ChainReadExt, POINTER, Pointer},
        sys::{
            call::Arg, read, read_pointer, swap_in_hook, swap_out_hook, sys_error::SysResult,
            write, write_bytes,
        },
    },
};

impl_event_logger!(
    Ds3EventLogger,
    "darksouls3",
    CaveAddr::EventLogWriteIdx,
    CaveAddr::EventLogBuffer,
    Function::SetEventFlag,
    CaveAddr::EventLogHook
);

const EVENT_LOG_HOOK_ORIGINAL: [u8; 5] = [0x40, 0x55, 0x57, 0x41, 0x54];
toggle_command!(StartEventLogger {
    is: {
        read::<[u8; 5]>(Function::SetEventFlag)
            .map(|bytes| bytes != EVENT_LOG_HOOK_ORIGINAL)
    }

    set(state): {
        match state {
            true => {
                let mut fun = ASM.get_function("event_log");

                fun.patch::<POINTER>("write_index", CaveAddr::EventLogWriteIdx);
                fun.patch::<POINTER>("buffer", CaveAddr::EventLogBuffer);
                fun.patch_rel32("hook_loc", CaveAddr::EventLogHook, Function::SetEventFlag.add(5), 4)?;

                swap_in_hook(&fun.bytes, CaveAddr::EventLogHook, Function::SetEventFlag, &EVENT_LOG_HOOK_ORIGINAL)?;
            }
            false => swap_out_hook(Function::SetEventFlag, &EVENT_LOG_HOOK_ORIGINAL)?,
        }
        Ok(())
    }
});

fn set_event_flag(flag_id: u32, state: bool) -> anyhow::Result<()> {
    player_loaded_check()?;

    let args = [
        Arg::Ptr(ResolvedPtr::EventFlagMan.get()?),
        Arg::U32(flag_id),
        Arg::U8(state as u8),
        Arg::U8(0),
    ];

    run_game_function(Function::SetEventFlag, &args)
}

/// The number of a map among the flags, `None` for a map the game doesn't know.
fn flag_group(area: u32, block: u32) -> SysResult<Option<u32>> {
    let area_man = found(BasePointer::FieldArea, "Event flags of a map")?;
    let worlds = read_pointer(area_man).read_ptr(0x10)?;
    let list = read_pointer(worlds + 0x10u64)?;
    // Both counts are small; more is a list changing while it's read.
    for world in 0..u64::from(read::<u32>(worlds + 0x8u64)?.min(64)) {
        let world = list + world * 0x38;
        if u32::from(read::<u8>(world + 0xbu64)?) != area {
            continue;
        }
        let blocks = read_pointer(world + 0x28u64)?;
        for index in 0..u64::from(read::<u32>(world + 0x20u64)?.min(64)) {
            let at = blocks + index * 0x70;
            let id = read::<u32>(at + 0x8u64)?;
            if id >> 24 == area && id >> 16 & 0xff == block {
                return Ok(read::<i32>(at + 0x20u64)?.try_into().ok());
            }
        }
    }
    Ok(None)
}

/// Reads a flag where the game itself looks for it.
pub fn get_event_flag(flag: u32) -> SysResult<bool> {
    map_flags::is_on(ResolvedPtr::EventFlagMan.get()?.address, flag, flag_group)
}

impl Bonfire {
    /// Whether you own the DLC it is in.
    pub fn is_available(&self) -> bool {
        dlc_check(self.dlc).is_ok()
    }

    pub fn light(&self) -> anyhow::Result<()> {
        dlc_check(self.dlc)?;
        set_event_flag(self.flag.context("This one can't be lit")?, true)
    }
}

/// Lights every bonfire of the areas you own.
pub fn light_all_bonfires() -> anyhow::Result<()> {
    (BONFIRES.iter())
        .filter(|bonfire| bonfire.is_available())
        .filter_map(|bonfire| bonfire.flag)
        .try_for_each(|flag| set_event_flag(flag, true))
}

impl Boss {
    /// Brings it back the next time its area loads.
    pub fn revive(&self, first_encounter: bool) -> anyhow::Result<()> {
        dlc_check(self.dlc)?;
        set_event_flag(self.death_flag, false)?;
        let met: &[u32] = if first_encounter {
            self.intro_flags
        } else {
            &[]
        };
        let mut others = self.death_flags.iter().chain(met);
        others.try_for_each(|flag| set_event_flag(*flag, false))
    }
}

unit_command!(UnlockMidir {
    set_event_flag(0xE66928, true)
});

fn events_off() -> SysResult<Pointer> {
    Ok(read_pointer(found(BasePointer::SprjDbgEvent, "Disabling events")?)? + 0xd4u64)
}

toggle_command!(DisableEvents {
    is: { read::<u8>(events_off()?).map(|off| off != 0) }
    set(state): { Ok(write::<u8>(events_off()?, u8::from(state))?) }
});
