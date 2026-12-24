//! Integer EzState environment queries used by the flask dialogs.
use crate::{mem::run_custom_function, offsets::code_cave::CaveAddr, resources::ASM, scanned};
use anyhow::{Result, ensure};
use veyveytool_memory::{
    address::{Address, POINTER},
    asm::{AsmFunction, DWORD},
    attached::PerAttachment,
    sys::{read, write, write_args},
};

static NPC_TALK: PerAttachment<()> = PerAttachment::new();

pub(crate) fn reset() {
    NPC_TALK.clear();
}

fn create_npc_talk(ctor: u64) -> AsmFunction {
    let mut fun = ASM.get_function("create_npc_talk");
    fun.patch::<POINTER>("saved_npc_talk", CaveAddr::SavedNpcTalk);
    fun.patch::<POINTER>("fn_npc_talk_ctor", ctor);
    fun
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Value {
    int: i32,
    high: i32,
    tag: i32,
    reserved: i32,
}

const INT: i32 = 2;

fn stack(args: &[i32]) -> Result<[Value; 6]> {
    let mut slots = [Value::default(); 6];
    ensure!(
        (1..=slots.len()).contains(&args.len()),
        "Invalid EzState query length"
    );
    for (slot, &arg) in slots.iter_mut().zip(args) {
        slot.int = arg;
        slot.tag = INT;
    }
    Ok(slots)
}

fn execute_env_query(function: u64, count: usize) -> AsmFunction {
    let mut fun = ASM.get_function("execute_env_query");
    fun.patch::<DWORD>("param_count", count as u32);
    // EzState reads backwards from the first free slot on its value stack.
    fun.patch::<POINTER>(
        "params_end",
        CaveAddr::EnvParams.ptr() + (count * size_of::<Value>()) as u64,
    );
    fun.patch::<POINTER>("saved_npc_talk", CaveAddr::SavedNpcTalk);
    fun.patch::<POINTER>("result", CaveAddr::EnvResult);
    fun.patch::<POINTER>("fn_env_query", function);
    fun
}

pub(crate) fn query(args: &[i32]) -> Result<i32> {
    let values = stack(args)?;
    let function = scanned::site(&scanned::EZ_STATE_ENV_QUERY_IMPL_CTOR)?;
    NPC_TALK.get_or_try_init(|| {
        run_custom_function(create_npc_talk(scanned::site(
            &scanned::NPC_EZ_STATE_TALK_CTOR,
        )?))
    })?;
    write_args(CaveAddr::EnvParams, &[values])?;
    write(CaveAddr::EnvResult, Value::default())?;
    run_custom_function(execute_env_query(function, args.len()))?;
    let result = read::<Value>(CaveAddr::EnvResult)?;
    ensure!(
        result.tag == INT,
        "Unexpected EzState result for query {}",
        args[0]
    );
    Ok(result.int)
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_memory::{
        game_version::{EldenRingVersion, GameVersion},
        testing::FakeGame,
    };

    #[test]
    fn inventory_query_uses_six_tagged_slots_and_points_past_the_last() {
        let args = [47, 3, 10010, 4, 5, 0];
        let slots = stack(&args).unwrap();
        assert_eq!(size_of::<Value>(), 0x10);
        assert_eq!(std::mem::offset_of!(Value, tag), 8);
        assert_eq!(slots.map(|slot| slot.int), args);
        assert!(slots.iter().all(|slot| slot.tag == INT));
        assert!(stack(&[0; 7]).is_err());
        FakeGame::new(GameVersion::EldenRing(EldenRingVersion::Version2_7_2)).run(|| {
            let ctor = create_npc_talk(0x140001000);
            let query = execute_env_query(0x140002000, args.len());
            assert_eq!(ctor.bytes.last(), Some(&0xc3));
            assert_eq!(query.bytes.last(), Some(&0xc3));
            let at = ASM.get_function("execute_env_query").reloc("params_end") as usize;
            assert_eq!(
                &query.bytes[at..at + 8],
                &(CaveAddr::EnvParams.u64_address() + 0x60).to_le_bytes()
            );
        });
    }
}
