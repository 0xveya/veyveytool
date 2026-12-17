pub use crate::obj_refs::player;
use {
    crate::{
        is_player_loaded,
        mem::run_custom_function,
        offsets::{
            code_cave::{hook_cave::HookCaveAddr, misc_cave::CaveAddr},
            module_offsets::{BasePointer, Data, Function, Hook},
        },
        pointer_cache::ResolvedPtr,
        resources::ASM,
    },
    std::sync::{LazyLock, Mutex, MutexGuard},
    strum::Display,
    veyveytool_game::{command::StatCommand, toggle_command, value_command},
    veyveytool_memory::{
        address::{Address, ChainReadExt, POINTER},
        slice_ops::read_from_slice,
        sys::{install_hook, read, sys_error::SysResult, write},
    },
};

#[repr(i32)]
pub enum ChrDbgOffset {
    PlayerNoDead = 0x0,
    PlayerExterminate = 0x1,
    AllNoStaminaConsume = 0x2,
    AllNoMpConsume = 0x3,
    AllNoArrowConsume = 0x4,
    AllNoMagicQtyConsume = 0x5,
    AllNoDead = 0x8,
    AllNoDamage = 0x9,
    AllNoHit = 0xa,
    AllNoAttack = 0xb,
    AllNoMove = 0xc,
    EnablePlayerReload = 0x11,
}

fn is_chr_dbg_flag(offset: ChrDbgOffset) -> SysResult<bool> {
    read::<u8>(Data::ChrDbgFlags.add(offset as i32)).map(|val| val == 1)
}

fn set_chr_dbg_flag(offset: ChrDbgOffset, state: bool) -> anyhow::Result<()> {
    Ok(write::<u8>(
        Data::ChrDbgFlags.add(offset as i32),
        state as u8,
    )?)
}

macro_rules! impl_chr_dbg {
    ($struct_name:ident, $chr_dbg_offset:path) => {
        toggle_command!($struct_name {
            is: {
                is_chr_dbg_flag($chr_dbg_offset)
            }

            set(state): {
                set_chr_dbg_flag($chr_dbg_offset, state)
            }
        });
    };
}

impl_chr_dbg!(PlayerExterminate, ChrDbgOffset::PlayerExterminate);
impl_chr_dbg!(InfiniteStamina, ChrDbgOffset::AllNoStaminaConsume);
impl_chr_dbg!(AllNoMpConsume, ChrDbgOffset::AllNoMpConsume);
impl_chr_dbg!(AllNoArrowConsume, ChrDbgOffset::AllNoArrowConsume);
impl_chr_dbg!(AllNoMagicQtyConsume, ChrDbgOffset::AllNoMagicQtyConsume);
impl_chr_dbg!(AllNoDead, ChrDbgOffset::AllNoDead);
impl_chr_dbg!(AllNoDamage, ChrDbgOffset::AllNoDamage);
impl_chr_dbg!(AllNoHit, ChrDbgOffset::AllNoHit);
impl_chr_dbg!(AllNoAttack, ChrDbgOffset::AllNoAttack);
impl_chr_dbg!(AllNoMove, ChrDbgOffset::AllNoMove);
impl_chr_dbg!(EnablePlayerReload, ChrDbgOffset::EnablePlayerReload);

const NO_DEATH_ORIGINAL: [u8; 6] = [0x44, 0x8b, 0x47, 0x08, 0x85, 0xf6];
toggle_command!(NoDeath {
    is: {
        read::<[u8; 6]>(Hook::PlayerNoDeath)
            .map(|val| val != NO_DEATH_ORIGINAL)
    }

    set(state): {
        match state {
            true => {
                let mut fun = ASM.get_function("player_no_death");
                fun.patch::<POINTER>("world_chr_man", BasePointer::WorldChrMan);
                fun.patch_rel32("hook_loc", HookCaveAddr::PlayerNoDeath, Hook::PlayerNoDeath.add(6), 4);
                install_hook(&fun.bytes, HookCaveAddr::PlayerNoDeath, Hook::PlayerNoDeath, 6)?;
            }
            false => {
                write::<[u8; 6]>(Hook::PlayerNoDeath, NO_DEATH_ORIGINAL)?;
            }
        }
        Ok(())
    }
});

// toggle_command!(InfiniteConsumables {
//     is: {
//         read::<u8>(Patch::SetVialCount)
//             .map(|val| val == 0x90)
//     }
//     set(state): {
//         let bytes = match state {
//             true => [0x90; 4],
//             false => [0x44, 0x89, 0x63, 0x08],
//         };
//         Ok(write::<[u8; 4]>(Patch::SetVialCount, bytes)?)
//     }
// });

value_command!(Health, i32 {
    get: {
        player()?.get_hp()
    }

    set(val): {
        Ok(player()?.set_hp(val)?)
    }
});

value_command!(BloodEchoes, u32 (cli_name = "souls") {
    get: {
        ResolvedPtr::PlayerGameData
            .get()
            .add_offset(0x94)
            .read::<u32>()
    }

    set(val): {
        Ok(ResolvedPtr::PlayerGameData
            .get()
            .add_offset(0x94)
            .write::<u32>(val)?)
    }
});

value_command!(Insight, u32 {
    get: {
        ResolvedPtr::PlayerGameData
            .get()
            .add_offset(0x84)
            .read::<u32>()
    }

    set(val): {
        Ok(ResolvedPtr::PlayerGameData
            .get()
            .add_offset(0x84)
            .write::<u32>(val)?)
    }
});

static PLAYER_GAME_DATA: LazyLock<Mutex<PlayerGameData>> =
    LazyLock::new(|| Mutex::new(PlayerGameData::default()));

pub fn player_game_data() -> MutexGuard<'static, PlayerGameData> {
    PLAYER_GAME_DATA
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl PlayerGameData {
    pub fn read(&mut self) {
        if is_player_loaded() {
            let buffer = ResolvedPtr::PlayerGameData
                .get()
                .read::<[u8; 0x100]>()
                .unwrap_or([0x0; 0x100]);
            let new = PlayerGameData {
                vitality: read_from_slice::<u32>(&buffer, 0x40).unwrap_or_default(),
                endurance: read_from_slice::<u32>(&buffer, 0x48).unwrap_or_default(),
                strength: read_from_slice::<u32>(&buffer, 0x58).unwrap_or_default(),
                skill: read_from_slice::<u32>(&buffer, 0x60).unwrap_or_default(),
                bloodtinge: read_from_slice::<u32>(&buffer, 0x68).unwrap_or_default(),
                arcane: read_from_slice::<u32>(&buffer, 0x70).unwrap_or_default(),
                level: read_from_slice::<i32>(&buffer, 0x90).unwrap_or_default(),
                souls: read_from_slice::<u32>(&buffer, 0x94).unwrap_or_default(),
                insight: read_from_slice::<u32>(&buffer, 0x84).unwrap_or_default(),
            };
            *self = new
        } else {
            *self = Self::default()
        }
    }
}

#[repr(C, packed)]
#[derive(Default, Debug)]
pub struct PlayerGameData {
    pub vitality: u32,
    pub endurance: u32,
    pub strength: u32,
    pub skill: u32,
    pub bloodtinge: u32,
    pub arcane: u32,
    pub level: i32,
    pub souls: u32,
    pub insight: u32,
}

#[expect(dead_code, reason = "written to game memory as a whole")]
struct LevelUpStruct {
    _pad: u64,
    level: i32,
    vitality: u32,
    endurance: u32,
    strength: u32,
    skill: u32,
    bloodtinge: u32,
    arcane: u32,
}

#[repr(i32)]
#[derive(Debug, Clone, Copy, Display)]
#[strum(serialize_all = "title_case")]
pub enum Stat {
    Vitality = 0x40,
    Endurance = 0x48,
    Strength = 0x58,
    Skill = 0x60,
    Bloodtinge = 0x68,
    Arcane = 0x70,
}

impl StatCommand for Stat {
    fn get(&self) -> anyhow::Result<u32> {
        let s = player_game_data();
        Ok(match self {
            Self::Vitality => s.vitality,
            Self::Endurance => s.endurance,
            Self::Strength => s.strength,
            Self::Skill => s.skill,
            Self::Bloodtinge => s.bloodtinge,
            Self::Arcane => s.arcane,
        })
    }

    fn set(&self, val: u32) -> anyhow::Result<()> {
        let val = val.min(99);
        let mut s = player_game_data();
        let orig = match self {
            Self::Vitality => s.vitality,
            Self::Endurance => s.endurance,
            Self::Strength => s.strength,
            Self::Skill => s.skill,
            Self::Bloodtinge => s.bloodtinge,
            Self::Arcane => s.arcane,
        };

        let diff = val as i32 - orig as i32;

        match self {
            Self::Vitality => s.vitality = val,
            Self::Endurance => s.endurance = val,
            Self::Strength => s.strength = val,
            Self::Skill => s.skill = val,
            Self::Bloodtinge => s.bloodtinge = val,
            Self::Arcane => s.arcane = val,
        }

        let levelup = LevelUpStruct {
            _pad: 0,
            level: s.level + diff,
            vitality: s.vitality,
            endurance: s.endurance,
            strength: s.strength,
            skill: s.skill,
            bloodtinge: s.bloodtinge,
            arcane: s.arcane,
        };

        write::<LevelUpStruct>(CaveAddr::LevelUpStruct, levelup)?;

        let mut fun = ASM.get_function("level_up");
        fun.patch::<POINTER>("level_up_struct", CaveAddr::LevelUpStruct);
        fun.patch::<POINTER>("fn_level_up", Function::LevelUp);
        fun.patch::<POINTER>("world_chr_man", BasePointer::WorldChrMan);

        run_custom_function(fun)
    }
}
