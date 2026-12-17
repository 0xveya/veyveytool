use {
    crate::{offsets::module_offsets::Data, pointer_cache::ResolvedPtr},
    veyveytool_game::{toggle_command, value_command},
    veyveytool_memory::{
        address::{Address, ChainReadExt},
        sys::{read, sys_error::SysResult, write},
    },
};

#[repr(u64)]
enum DebugFlag {
    NoDeath = 0x0,
    OneShot = 0x1,
    InfiniteStamina = 0x2,
    InfiniteFp = 0x3,
    InfiniteArrows = 0x4,
    Hidden = 0x6,
    Silent = 0x7,
    AllNoDeath = 0x8,
    AllNoDamage = 0x9,
    AllNoAttack = 0xb,
    AllNoMove = 0xc,
    AllNoUpdate = 0xd,
}

fn is_dbg_flag(offset: DebugFlag) -> SysResult<bool> {
    read::<u8>(Data::DebugFlags.ptr() + offset as u64).map(|val| val == 1)
}

fn set_dbg_flag(offset: DebugFlag, state: bool) -> anyhow::Result<()> {
    Ok(write::<u8>(
        Data::DebugFlags.ptr() + offset as u64,
        state as u8,
    )?)
}

macro_rules! impl_debug_command {
    ($struct_name:ident, $chr_dbg_offset:path) => {
        toggle_command!($struct_name {
            is: {
                is_dbg_flag($chr_dbg_offset)
            }

            set(state): {
                set_dbg_flag($chr_dbg_offset, state)
            }
        });
    };
}

impl_debug_command!(NoDeath, DebugFlag::NoDeath);
impl_debug_command!(OneShot, DebugFlag::OneShot);
impl_debug_command!(InfiniteStamina, DebugFlag::InfiniteStamina);
impl_debug_command!(InfiniteFp, DebugFlag::InfiniteFp);
impl_debug_command!(InfiniteArrows, DebugFlag::InfiniteArrows);
impl_debug_command!(Hidden, DebugFlag::Hidden);
impl_debug_command!(Silent, DebugFlag::Silent);
impl_debug_command!(AllNoDeath, DebugFlag::AllNoDeath);
impl_debug_command!(AllNoDamage, DebugFlag::AllNoDamage);
impl_debug_command!(AllNoAttack, DebugFlag::AllNoAttack);
impl_debug_command!(AllNoMove, DebugFlag::AllNoMove);
impl_debug_command!(AllNoUpdate, DebugFlag::AllNoUpdate);

value_command!(Souls, u32 {
    get: {
        ResolvedPtr::PlayerGameData
            .get()
            .add_offset(0x74)
            .read::<u32>()
    }
    set(val): {
        let souls_loc = ResolvedPtr::PlayerGameData
            .get()
            .add_offset(0x74);
        let current = souls_loc.read::<u32>()?;
        souls_loc.write::<u32>(val)?;

        if current < val {
            let total_souls_loc = ResolvedPtr::PlayerGameData
                .get()
                .add_offset(0x78);

            let current_total = total_souls_loc.read::<u32>()?;
            let diff = val.saturating_sub(current);

            total_souls_loc.write::<u32>(current_total.saturating_add(diff))?;
        }

        Ok(())
    }
});

// toggle_command!(Ember {
//     is: {
//         Ok(player_game_data().ember != 0)
//     }
//     set(state): {
//         ResolvedPtr::PlayerGameData
//             .get()
//             .add_offset(0x100)
//             .write::<u8>(state as u8)?;
//         Ok(())
//     }
// });
