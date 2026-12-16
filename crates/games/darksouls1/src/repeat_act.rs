//! Target AI Act selection, adapted from SilkySouls' three Lua hooks.
use {
    crate::{mem, offsets::Offset, target},
    veyveytool_memory::{
        address::{ChainReadExt, Pointer},
        sys,
    },
};

const ACT: u64 = 0x5000;
const COUNT: u64 = 0x5004;
const CONDITION: u64 = 0x5024;
const FINAL: u64 = 0x5028;
const IF_CODE: u64 = 0x5030;
const HISTORY: u64 = 0x5110;
const FLAG: u64 = 0x5120;
const SWITCH_CODE: u64 = 0x5130;
const ID: u64 = 0x5250;
const ID_LEN: u64 = 0x5260;
const IDENTIFIER: u64 = 0x5270;
const ID_CODE: u64 = 0x5280;
const SAVED_TARGET: u64 = 0x5320;
const SAVED_FORCE: u64 = 0x5328;
const LABEL: u64 = 0x532c;
const BATTLE_ID: u64 = 0x5330;

#[derive(Debug, Clone, Copy)]
pub struct RepeatAct {
    pub battle_id: u32,
    pub act: u32,
}

pub fn repeating_act() -> anyhow::Result<Option<RepeatAct>> {
    let cave = mem::read_cave()?;
    if sys::read::<u32>(cave + LABEL)? == 0 {
        return Ok(None);
    }
    Ok(Some(RepeatAct {
        battle_id: sys::read(cave + BATTLE_ID)?,
        act: sys::read(cave + LABEL)?,
    }))
}

fn hooks(cave: Pointer) -> anyhow::Result<[(Pointer, Pointer, &'static [u8]); 3]> {
    Ok([
        (
            cave + ID_CODE,
            Offset::BattleActivate.get()?,
            &[0x48, 0x8b, 0x45, 0x18, 0x48, 0x2b, 0x45, 0x10],
        ),
        (
            cave + SWITCH_CODE,
            Offset::LuaSwitch.get()?,
            &[0x44, 0x8b, 0xf8, 0x4f, 0x8d, 0x34, 0xec],
        ),
        (
            cave + IF_CODE,
            Offset::LuaCompare.get()?,
            &[0xe8, 0x01, 0x09, 0, 0, 0x41, 0x3b, 0xc7],
        ),
    ])
}

pub fn repeat_act(act: Option<u32>) -> anyhow::Result<()> {
    mem::ensure_game()?;
    let Some(act) = act else {
        return disable();
    };
    let target = target::pointer()?;
    let battle_id = target::battle_id()?;
    let acts = target::available_acts()?;
    let index = acts
        .iter()
        .position(|label| *label == act)
        .ok_or_else(|| anyhow::anyhow!("Act is absent from target Lua battle goal"))?;
    anyhow::ensure!(acts.len() <= 255, "too many target Acts");
    disable()?;
    let force = mem::non_null(Ok(target).read_ptr(if crate::offsets::old_layout() {
        0xa60
    } else {
        0xad0
    }))? + 0x360u64;
    mem::with_cave(|cave| {
        let original_force = sys::read::<u8>(force)?;
        sys::write(cave + SAVED_FORCE, original_force)?;
        sys::write(cave + SAVED_TARGET, target.address)?;
        sys::write(cave + ACT, index as u32)?;
        sys::write(cave + COUNT, 0u32)?;
        sys::write(cave + CONDITION, 0u32)?;
        sys::write(cave + FINAL, (acts.len() - 1) as u32)?;
        sys::write(cave + HISTORY, [0u32; 4])?;
        sys::write(cave + FLAG, 0u8)?;
        sys::write(cave + IDENTIFIER, 0u64)?;
        let id = battle_id.to_string();
        anyhow::ensure!(id.len() <= 15, "invalid battle goal ID");
        sys::write(cave + ID, [0u8; 16])?;
        sys::write_bytes(cave + ID, id.as_bytes())?;
        sys::write(cave + ID_LEN, id.len() as u64)?;
        let mut identifier = include!("resources/RepeatActIdCheck.rs").to_vec();
        mem::relocate(
            &mut identifier,
            cave + ID_CODE,
            &[
                (0x4e, 0x52, cave + ID),
                (0x55, 0x59, cave + ID_LEN),
                (0x73, 0x77, cave + IDENTIFIER),
                (0x87, 0x8b, Offset::BattleActivate.get()? + 8u64),
            ],
        )?;
        let mut switch = include!("resources/RepeatActFlagSet.rs").to_vec();
        mem::relocate(
            &mut switch,
            cave + SWITCH_CODE,
            &[
                (2, 7, cave + FLAG),
                (0x10, 0x15, cave + FLAG),
                (0x18, 0x1c, cave + HISTORY + 4u64),
                (0x1e, 0x22, cave + HISTORY),
                (0x24, 0x28, cave + HISTORY + 8u64),
                (0x2a, 0x2e, cave + HISTORY + 4u64),
                (0x30, 0x34, cave + HISTORY + 12u64),
                (0x36, 0x3a, cave + HISTORY + 8u64),
                (0x3c, 0x40, cave + HISTORY + 12u64),
                (0x42, 0x46, cave + HISTORY),
                (0x4d, 0x51, cave + HISTORY + 4u64),
                (0x58, 0x5c, cave + HISTORY + 8u64),
                (0x63, 0x67, cave + HISTORY + 12u64),
                (0x6e, 0x73, cave + FLAG),
                (0x77, 0x7b, cave + HISTORY + 4u64),
                (0x82, 0x86, cave + HISTORY + 8u64),
                (0x8d, 0x91, cave + HISTORY + 12u64),
                (0x98, 0x9d, cave + FLAG),
                (0xa6, 0xaa, Offset::LuaSwitch.get()? + 7u64),
            ],
        )?;
        let mut compare = include!("resources/RepeatAct.rs").to_vec();
        let original_call = Offset::LuaCompare.get()? + 0x906u64;
        mem::relocate(
            &mut compare,
            cave + IF_CODE,
            &[
                (2, 7, cave + FLAG),
                (0xd, 0x11, cave + IDENTIFIER),
                (0x18, 0x1c, original_call),
                (0x20, 0x24, cave + COUNT),
                (0x26, 0x2a, cave + ACT),
                (0x30, 0x35, cave + CONDITION),
                (0x39, 0x3d, cave + COUNT),
                (0x3f, 0x43, cave + CONDITION),
                (0x47, 0x4c, cave + CONDITION),
                (0x57, 0x5b, cave + FINAL),
                (0x61, 0x65, cave + COUNT),
                (0x67, 0x6b, cave + CONDITION),
                (0x76, 0x7a, original_call),
                (0x4f, 0x53, Offset::LuaCompare.get()? + 8u64),
                (0x70, 0x74, Offset::LuaCompare.get()? + 8u64),
                (0x7e, 0x82, Offset::LuaCompare.get()? + 8u64),
            ],
        )?;
        let hooks = hooks(cave)?;
        for (index, bytes) in [identifier, switch, compare].iter().enumerate() {
            let (code, hook, original) = hooks[index];
            if let Err(error) = mem::set_hook(code, hook, original, bytes, true) {
                for (code, hook, original) in hooks[..index].iter().rev() {
                    mem::set_hook(*code, *hook, original, &[], false)?;
                }
                return Err(error);
            }
        }
        let result = (|| {
            sys::write(force, (index + 1) as u8)?;
            sys::write(cave + BATTLE_ID, battle_id)?;
            Ok(sys::write(cave + LABEL, act)?)
        })();
        if result.is_err() {
            for (code, hook, original) in hooks.iter().rev() {
                mem::set_hook(*code, *hook, original, &[], false)?;
            }
            sys::write(cave + LABEL, 0u32)?;
            sys::write(force, original_force)?;
        }
        result
    })
}

pub fn disable() -> anyhow::Result<()> {
    let characters = mem::characters()?;
    mem::with_cave(|cave| {
        if sys::read::<u32>(cave + LABEL)? == 0 {
            return Ok(());
        }
        for (code, hook, original) in hooks(cave)?.iter().rev() {
            mem::set_hook(*code, *hook, original, &[], false)?;
        }
        let saved = sys::read::<u64>(cave + SAVED_TARGET)?;
        if let Some(target) = characters.iter().find(|target| target.address == saved) {
            let ai = mem::non_null(Ok(*target).read_ptr(if crate::offsets::old_layout() {
                0xa60
            } else {
                0xad0
            }))?;
            sys::write(ai + 0x360u64, sys::read::<u8>(cave + SAVED_FORCE)?)?;
        }
        Ok(sys::write(cave + LABEL, 0u32)?)
    })
}
