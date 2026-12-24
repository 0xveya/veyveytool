//! Bounded game-script calls used by menus and practice shortcuts.
use {
    crate::{mem, offsets::Offset},
    veyveytool_memory::sys::{self, call},
};

pub(crate) fn emevd(group: u32, command: u32, args: &[u8]) -> anyhow::Result<Option<bool>> {
    crate::player::pointer()?;
    anyhow::ensure!(args.len() <= 0x80, "EMEVD arguments exceed scratch space");
    mem::with_cave(|cave| {
        let mut bytes = include!("resources/ExecuteEmevd.rs").to_vec();
        for (offset, address) in [
            (0x22, Offset::EmkSystem.get()?),
            (0x55, Offset::EventConstructor.get()?),
            (0x83, cave + 0x1500u64),
            (0x97, Offset::EmkSystem.get()?),
            (0xae, Offset::ExecuteEmevd.get()?),
            (0xd8, cave + 0x1580u64),
        ] {
            bytes[offset..offset + 8].copy_from_slice(&address.address.to_le_bytes());
        }
        bytes[0x68..0x6c].copy_from_slice(&group.to_le_bytes());
        bytes[0x6f..0x73].copy_from_slice(&command.to_le_bytes());
        sys::write_bytes(cave + 0x1500u64, args)?;
        sys::write(cave + 0x1580u64, 0xffu8)?;
        mem::run_code(cave, &call::keep_registers(&bytes)?)?;
        Ok(match sys::read::<u8>(cave + 0x1580u64)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        })
    })
}

pub(crate) fn talk(command: u32, params: &[i32]) -> anyhow::Result<()> {
    crate::player::pointer()?;
    anyhow::ensure!(
        !params.is_empty() && params.len() <= 16,
        "talk commands require 1..16 parameters"
    );
    mem::with_cave(|cave| {
        let code = cave + 0x500u64 + call::SAVE_REGISTERS_64.len() as u64;
        let mut bytes = include!("resources/ExecuteTalkEvent.rs").to_vec();
        bytes[0x12..0x16].copy_from_slice(&command.to_le_bytes());
        bytes[0x40..0x44].copy_from_slice(&(params.len() as u32).to_le_bytes());
        mem::relocate(
            &mut bytes,
            code,
            &[
                (0x17, 0x1b, Offset::TalkConstructor.get()?),
                (0x4f, 0x53, cave + 0x1500u64),
                (0x73, 0x77, Offset::TalkParameter.get()?),
                (0x8c, 0x90, Offset::ExecuteTalk.get()?),
            ],
        )?;
        for (index, value) in params.iter().enumerate() {
            sys::write(cave + 0x1500u64 + index as u64 * 4, *value)?;
        }
        mem::run_code(cave, &call::keep_registers(&bytes)?)
    })
}
