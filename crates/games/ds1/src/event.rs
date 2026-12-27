use {
    crate::{mem, offsets::Offset},
    veyveytool_game::{
        command::ToggleCommand,
        event_log::{EventLog, EventLogger},
        map_flags, toggle_command, unit_command,
    },
    veyveytool_memory::{
        address::ChainReadExt,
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

/// The maps with flags, in the order the game numbers them.
const FLAG_MAPS: [(u32, u32); 17] = [
    (10, 0),
    (10, 1),
    (10, 2),
    (11, 0),
    (12, 0),
    (12, 1),
    (13, 0),
    (13, 1),
    (13, 2),
    (14, 0),
    (14, 1),
    (15, 0),
    (15, 1),
    (16, 0),
    (17, 0),
    (18, 0),
    (18, 1),
];

/// Reads a flag where the game itself looks for it.
pub fn get_event(id: u32) -> anyhow::Result<bool> {
    mem::ensure_game()?;
    let manager = mem::non_null(sys::read_pointer(Offset::EventFlagMan.get()?))?;
    let number = |area, block| {
        let map = FLAG_MAPS.iter().position(|map| *map == (area, block));
        Ok(map.and_then(|map| map.try_into().ok()))
    };
    Ok(map_flags::is_on(manager.address, id, number)?)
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
            if mem::is_hooked(code, hook, &SET_EVENT_ORIGINAL)? == state {
                return Ok(());
            }
            // The hit counter puts it in while the game runs.
            if state {
                sys::swap_in_hook(&bytes, code, hook, &SET_EVENT_ORIGINAL)?;
            } else {
                sys::swap_out_hook(hook, &SET_EVENT_ORIGINAL)?;
            }
            Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_memory::{game_version::GameVersion, testing::FakeGame};

    const FLAGS: u64 = 0x3000_0000;
    const KINDS: u64 = FLAGS + 0x1000;
    const GROUPS: u64 = FLAGS + 0x2000;
    const WORDS: u64 = FLAGS + 0x4000;

    #[test]
    fn flags_are_read_where_the_game_looks() {
        // DSR-Gadget knows these by their distance from the first group: a
        // group is 0x500 bytes, a thousand 0x80.
        for (id, group, thousand) in [
            (16, 0, 0),
            (11_010_902, 2, 0),
            (11_210_001, 6, 0),
            (11_810_900, 17, 0),
        ] {
            let version = GameVersion::DarkSouls1(DarkSouls1Version::Version1_0_3_1);
            let (manager, mut game) =
                FakeGame::new(version).run(|| Offset::EventFlagMan.get().unwrap().address);
            let kind = u64::from(id / 10_000_000);
            let bit = u64::from(id % 1000);
            game.put(manager, FLAGS)
                .put(FLAGS + 0x218, KINDS)
                .put(KINDS + kind * 0x18, GROUPS)
                .put(GROUPS + group * 0xa8 + thousand * 0x10, WORDS)
                .put(WORDS + bit / 32 * 4, 1u32 << (31 - bit % 32));
            game.run(|| {
                assert!(get_event(id).unwrap(), "{id}");
                assert!(!get_event(id + 1).unwrap(), "{id}");
                assert!(!get_event(11_910_000).unwrap(), "no such map");
            });
        }
    }
}
