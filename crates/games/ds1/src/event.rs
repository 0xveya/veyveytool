use {
    crate::{mem, offsets::Offset},
    veyveytool_game::{
        command::ToggleCommand,
        event_log::{EventLog, EventLogger},
        toggle_command, unit_command,
    },
    veyveytool_memory::{
        address::{Address, ChainReadExt},
        attached,
        game_version::DarkSouls1Version,
        sys::{self, call::Arg},
    },
};

pub fn set_event(id: u32, state: bool) -> anyhow::Result<()> {
    mem::ensure_game()?;
    let manager = mem::non_null(sys::read_pointer(Offset::EventFlagMan.get()?))?;
    mem::call(
        Offset::SetEvent.get()?,
        &[
            Arg::Ptr(manager),
            Arg::U32(id),
            Arg::U8(u8::from(state)),
            Arg::U32(0),
        ],
    )
}

pub fn get_event(id: u32) -> anyhow::Result<bool> {
    mem::ensure_game()?;
    let manager = mem::non_null(sys::read_pointer(Offset::EventFlagMan.get()?))?;
    mem::with_cave(|cave| {
        let result = cave + 0xa00u64;
        // Capture AL before the thread returns.
        let mut code = vec![0x48, 0x83, 0xec, 0x28, 0x48, 0xb9];
        code.extend_from_slice(&manager.address.to_le_bytes());
        code.push(0xba);
        code.extend_from_slice(&id.to_le_bytes());
        code.extend_from_slice(&[0x48, 0xb8]);
        code.extend_from_slice(&Offset::GetEvent.get()?.u64_address().to_le_bytes());
        code.extend_from_slice(&[0xff, 0xd0, 0x48, 0xb9]);
        code.extend_from_slice(&result.address.to_le_bytes());
        code.extend_from_slice(&[0x88, 0x01, 0x48, 0x83, 0xc4, 0x28, 0xc3]);
        mem::run_code(cave, &code)?;
        Ok(sys::read::<u8>(result)? != 0)
    })
}

fn event_stop() -> sys::sys_error::SysResult<veyveytool_memory::address::Pointer> {
    mem::ensure_game()?;
    if attached::version::<DarkSouls1Version>() != Some(DarkSouls1Version::Version1_0_3_1) {
        return Err(sys::sys_error::SysError::UnsupportedFeature {
            feature: "DSR event stop",
        });
    }
    // The native EventStop control binds +0xf4; upstream's +0xdc is a cursor index.
    Ok(mem::non_null(sys::read_pointer(Offset::DebugEventMan.get()?))? + 0xf4u64)
}

toggle_command!(DisableEvents {
    is: { event_stop().read::<u8>().map(|value| value != 0) }
    set(state): { Ok(event_stop().write(u8::from(state))?) }
});

unit_command!(UnlockKalameet { set_event(0xab0f60, true)?; set_event(0x71d, true) });
unit_command!(RingGargoyleBell { ring_bell(0xa8028c, 0xadf408) });
unit_command!(RingQuelaagBell { ring_bell(0xadf408, 0xa8028c) });
unit_command!(OpenSensGate {
    set_event(0xaf7aa8, true)?;
    if crate::travel::position()?.block == 0x0f000000 {
        let mut args = 1501000i32.to_le_bytes().to_vec();
        args.extend_from_slice(&0i32.to_le_bytes());
        crate::script::emevd(2005, 7, &args)?;
    }
    Ok(())
});
unit_command!(PlaceLordvessel {
    set_event(0xb40e24, true)?;
    let object = match crate::travel::position()?.block {
        0x0f010000 => { set_event(0xb28776, true)?; Some(1701710i32) },
        0x0d010000 => Some(1311710),
        0x0e010000 => Some(1411710),
        _ => None,
    };
    if let Some(object) = object {
        let mut args = object.to_le_bytes().to_vec();
        args.push(0);
        crate::script::emevd(2005, 3, &args)?;
        args[..4].copy_from_slice(&(object + 1).to_le_bytes());
        crate::script::emevd(2006, 1, &args)?;
    }
    Ok(())
});
unit_command!(DrainNewLondo { set_event(0xb100e5, true) });
unit_command!(LaurentiusToFirelink { set_event(0x4e3, true) });
unit_command!(LoganToFirelink { set_event(0x443, true)?; set_event(0xaf7c32, true) });
unit_command!(GriggsToFirelink { set_event(0x458, true)?; set_event(0xa82996, true) });

fn ring_bell(id: u32, other: u32) -> anyhow::Result<()> {
    set_event(id, true)?;
    if get_event(other)? {
        set_event(0xaf7aa8, true)?;
    }
    Ok(())
}

const LOG_INDEX: u64 = 0x6000;
const LOG_HOOK: u64 = 0x6100;
const LOG_BUFFER: u64 = 0x7000;
const SET_EVENT_ORIGINAL: [u8; 5] = [0x48, 0x89, 0x5c, 0x24, 0x08];

toggle_command!(StartEventLogger {
    is: { sys::read::<u8>(Offset::SetEvent.get()?).map(|byte| byte == 0xe9) }
    set(state): {
        mem::with_cave(|cave| {
            let hook = Offset::SetEvent.get()?;
            let code = cave + LOG_HOOK;
            // Serialize writers, publish complete records, and preserve registers and flags.
            let mut bytes = HOOK_TEMPLATE.to_vec();
            bytes[13..21].copy_from_slice(&(cave + LOG_INDEX).address.to_le_bytes());
            bytes[44..52].copy_from_slice(&(cave + LOG_BUFFER).address.to_le_bytes());
            mem::relocate(&mut bytes, code, &[(80, 84, hook + 5u64)])?;
            mem::set_hook(code, hook, &SET_EVENT_ORIGINAL, &bytes, state)
        })
    }
});

#[derive(Default)]
pub struct Ds1EventLogger {
    event_log: EventLog,
    pid: Option<u32>,
}

fn log_address(offset: u64) -> sys::sys_error::SysResult<veyveytool_memory::address::Pointer> {
    mem::read_cave().map(|cave| cave + offset).map_err(|error| {
        error
            .downcast_ref::<sys::sys_error::SysError>()
            .copied()
            .unwrap_or(sys::sys_error::SysError::NotAttached)
    })
}

impl EventLogger for Ds1EventLogger {
    fn event_log(&self) -> &EventLog {
        &self.event_log
    }
    fn event_log_mut(&mut self) -> &mut EventLog {
        &mut self.event_log
    }
    fn file_prefix(&self) -> &'static str {
        "darksouls1"
    }
    fn write_idx(&self) -> sys::sys_error::SysResult<i32> {
        sys::read(log_address(LOG_INDEX)?)
    }
    fn read_buffer(&self) -> sys::sys_error::SysResult<[u8; 0x1000]> {
        sys::read(log_address(LOG_BUFFER)?)
    }
    fn clear_cave(&self) -> sys::sys_error::SysResult {
        Ok(())
    }
    fn poll(&mut self) -> sys::sys_error::SysResult {
        let pid = veyveytool_memory::attached::pid()?.as_u32();
        if self.pid != Some(pid) {
            self.event_log.clear_at(0);
            self.pid = Some(pid);
        }
        let index = log_address(LOG_INDEX)?;
        // Reject a snapshot if a writer overlapped it. Never lock game threads from the host.
        for _ in 0..4 {
            if sys::read::<u32>(index + 4u64)? != 0 {
                continue;
            }
            let before = sys::read::<u32>(index)?;
            let buffer = self.read_buffer()?;
            let after = sys::read::<u32>(index)?;
            if before == after && sys::read::<u32>(index + 4u64)? == 0 {
                return self.event_log.poll_count(after, &buffer);
            }
        }
        Ok(())
    }
    fn clear(&mut self) -> sys::sys_error::SysResult {
        // Move the reader instead of clearing memory beneath active game threads.
        let index = self.write_idx()?;
        self.event_log.clear_at(index);
        self.pid = Some(veyveytool_memory::attached::pid()?.as_u32());
        Ok(())
    }
    fn toggle_hook(&self) -> anyhow::Result<()> {
        StartEventLogger.toggle()
    }
    fn is_ours(&self) -> sys::sys_error::SysResult<bool> {
        sys::jumps_to(Offset::SetEvent.get()?, log_address(LOG_HOOK)?)
    }
}

const HOOK_TEMPLATE: &[u8] = &[
    0x48, 0x89, 0x5c, 0x24, 0x08, 0x9c, 0x50, 0x41, 0x52, 0x41, 0x53, 0x49, 0xba, 0x88, 0x77, 0x66,
    0x55, 0x44, 0x33, 0x22, 0x11, 0xf0, 0x41, 0x0f, 0xba, 0x6a, 0x04, 0x00, 0x72, 0xf7, 0x41, 0x8b,
    0x02, 0x25, 0xff, 0x01, 0x00, 0x00, 0x48, 0x6b, 0xc0, 0x05, 0x49, 0xbb, 0x11, 0x22, 0x33, 0x44,
    0x55, 0x66, 0x77, 0x88, 0x49, 0x01, 0xc3, 0x41, 0x89, 0x13, 0x45, 0x88, 0x43, 0x04, 0x41, 0xff,
    0x02, 0x41, 0xc7, 0x42, 0x04, 0x00, 0x00, 0x00, 0x00, 0x41, 0x5b, 0x41, 0x5a, 0x58, 0x9d, 0xe9,
    0x00, 0x00, 0x00, 0x00,
];
