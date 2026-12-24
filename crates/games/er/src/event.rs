use {
    crate::{
        event,
        mem::*,
        offsets::{code_cave::CaveAddr, module_offsets::Function},
        player,
        pointer_cache::ResolvedPtr,
        resources::{
            ASM,
            bosses::{BOSSES, Boss},
            graces::{self, Grace},
            talk_commands::TalkCommand,
        },
        utils::{dlc_check, player_loaded_check},
    },
    anyhow::ensure,
    std::fmt::Display,
    veyveytool_game::{
        command::ToggleCommand, event_flags, impl_event_logger, toggle_command, unit_command,
    },
    veyveytool_memory::asm::DWORD,
    veyveytool_memory::{
        address::{Address, POINTER},
        sys::{
            call::Arg, install_hook, read, sys_error::SysResult, write, write_args, write_bytes,
        },
    },
};

pub fn get_event(event_id: u32) -> SysResult<bool> {
    event_flags::is_on(ResolvedPtr::VirtualMemFlag.get()?.address, event_id)
}

pub fn set_event(event_id: u32, state: bool) -> anyhow::Result<()> {
    player_loaded_check()?;

    let args = [
        Arg::Ptr(ResolvedPtr::VirtualMemFlag.get()?),
        Arg::U32(event_id),
        Arg::U8(state as u8),
    ];

    run_game_function(Function::SetEvent, &args)
}

pub fn execute_talk_command(
    command_id: i32,
    params: &[i32],
    chr_handle: u64,
) -> anyhow::Result<()> {
    ensure!(params.len() <= 10, "Too many talk command arguments");

    let mut fun = ASM.get_function("execute_talk_command");

    fun.patch::<DWORD>("command_id", command_id);
    fun.patch::<POINTER>(
        "fn_external_event_temp_ctor",
        Function::ExternalEventTempCtor,
    );
    fun.patch::<POINTER>("chr_handle", chr_handle);
    fun.patch::<DWORD>("params_len", params.len() as u32);
    fun.patch::<POINTER>("params_loc", CaveAddr::EzStateParams);
    fun.patch::<POINTER>("fn_execute_talk_command", Function::ExecuteTalkCommand);

    write_args(CaveAddr::EzStateParams, params)?;
    run_custom_function(fun)
}

impl TalkCommand {
    pub fn execute(&self) -> anyhow::Result<()> {
        player_loaded_check()?;
        if self.dlc {
            dlc_check()?;
        }
        let handle = match self.handle {
            Some(function) => function()?.address,
            None => 0,
        };
        if self.command_id == 24 {
            execute_talk_command(49, &[6001, 232], 0)?;
            execute_talk_command(49, &[6001, 233], 0)?;
            execute_talk_command(49, &[6001, 234], 0)?;
            execute_talk_command(49, &[6001, 235], 0)?;
        }
        execute_talk_command(self.command_id, self.params, handle)
    }
}

impl_event_logger!(
    ErEventLogger,
    "eldenring",
    CaveAddr::EventLogWriteIdx,
    CaveAddr::EventLogBuffer,
    Function::SetEvent,
    CaveAddr::EventLogHook
);

const EVENT_LOG_HOOK_ORIGINAL: [u8; 5] = [0x48, 0x89, 0x5c, 0x24, 0x08];
toggle_command!(StartEventLogger {
    is: {
        read::<[u8; 5]>(Function::SetEvent)
            .map(|bytes| bytes != EVENT_LOG_HOOK_ORIGINAL)
    }

    set(state): {
        match state {
            true => {
                let mut fun = ASM.get_function("event_log");

                fun.patch::<POINTER>("write_index", CaveAddr::EventLogWriteIdx);
                fun.patch::<POINTER>("buffer", CaveAddr::EventLogBuffer);
                fun.patch_rel32("hook_loc", CaveAddr::EventLogHook, Function::SetEvent.add(5), 4)?;

                install_hook(&fun.bytes, CaveAddr::EventLogHook, Function::SetEvent, 5)?;
            }
            false => write_bytes(Function::SetEvent, &EVENT_LOG_HOOK_ORIGINAL)?,
        }
        Ok(())
    }
});

unit_command!(FightFortissax {
    general_area_check(201523200)?;
    set_event(12032859, true)
});

unit_command!(FightEldenBeast {
    general_area_check(318767104)?;
    set_event(19002802, true)?;
    set_event(19002805, true)
});

toggle_command!(DlcClear {
    is: {
        get_event(70)
    }

    set(state): {
        dlc_check()?;
        set_event(70, state)
    }
});

unit_command!(UnlockMetyr {
        dlc_check()?;
        let events = [
            2050400600,
            2053460600,
            2051459226,
            2051459228,
            2051459229,
            2051459230,
            2051455023,
            2051459249,
            2051452717,
            2050407000,
            400662,
            4856,
            4855,
            4854,
            4849,
            2051452718,
            2051459213,
            2051450715,
            9440,
            2051450180,
        ];
        events.iter().try_for_each(|&i| set_event(i, true))
});

unit_command!(MassReviveBosses {
    BOSSES
        .iter()
        // Without the DLC there is nothing to revive there.
        .filter(|boss| !boss.dlc || crate::is_dlc_available())
        .try_for_each(|boss| boss.revive(true))
});

pub enum AliveStatus {
    Dead,
    Alive,
    AliveSecondEncounter,
}

impl Boss {
    pub fn revive(&self, first_encounter: bool) -> anyhow::Result<()> {
        player_loaded_check()?;
        if self.dlc {
            dlc_check()?;
        }
        if first_encounter {
            self.fe_flags
                .iter()
                .try_for_each(|(id, state)| set_event(*id, *state))?;
        }
        self.flags
            .iter()
            .try_for_each(|(id, state)| set_event(*id, *state))?;
        Ok(())
    }
    pub fn revive_status(&self) -> AliveStatus {
        if event::get_event(self.flags[0].0).unwrap_or_default() {
            return AliveStatus::Dead;
        }
        if self
            .fe_flags
            .iter()
            .all(|x| event::get_event(x.0).unwrap_or_default() == x.1)
        {
            AliveStatus::Alive
        } else {
            AliveStatus::AliveSecondEncounter
        }
    }
}

impl Display for AliveStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::Alive => "Alive",
            Self::AliveSecondEncounter => "Alive (Second Encounter)",
            Self::Dead => "Dead",
        };
        write!(f, "{s}")
    }
}

impl Grace {
    pub fn is_unlocked(&self) -> SysResult<bool> {
        get_event(self.flag_id)
    }
    pub fn unlock(&self) -> anyhow::Result<()> {
        set_event(self.flag_id, true)
    }
}

unit_command!(UnlockAllGraces {
    graces::GRACES.iter().try_for_each(|grace| grace.unlock())
});

fn general_area_check(area_id: u32) -> anyhow::Result<()> {
    player_loaded_check()?;
    ensure!(
        matches!(player::player()?.block_id(), Ok(id) if id == area_id),
        "Must be in general area"
    );
    Ok(())
}
