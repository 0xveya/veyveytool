pub use crate::obj_refs::player;
use {
    crate::{
        chr_ctrl::ResolvedChrPtr,
        code_switch::{CodeSwitch, ensure_known},
        game_state::{self, StateFlag},
        health,
        mem::*,
        offsets::{
            chr_ctrl::stats_offsets::{self},
            code_cave::CaveAddr,
            game_manager_imp::{
                self,
                game_data_manager_offsets::{INVENTORY, SPELL_BAG},
            },
            module_offsets::{BasePointer, Function, Hook, Patch},
        },
        place::Place,
        pointer_cache::ResolvedPtr,
        resources::asm_function,
        speffect,
        utils::player_loaded_check,
    },
    anyhow::Context,
    std::sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    strum::Display,
    veyveytool_game::{
        command::StatCommand, position::Position, toggle_command, unit_command, value_command,
        value_command_set,
    },
    veyveytool_memory::{
        address::{Address, ChainReadExt, Offset, POINTER},
        attached::{is_32, version},
        game_version::DarkSouls2Version,
        slice_ops::*,
        sys::{
            call::{Arg, Convention},
            ensure_no_late_call, install_hook, may_have_run, read,
            sys_error::SysResult,
            write, write_args, write_bytes,
        },
    },
};

value_command!(Souls, u32 {
    get: {
        player()?
            .get_ptr(ResolvedChrPtr::Stats)
            .add_offset(stats_offsets::SOULS)
            .read::<u32>()
    }

    set(val): {
        let souls_loc = player()?
            .get_ptr(ResolvedChrPtr::Stats)
            .add_offset(stats_offsets::SOULS);
        let current = souls_loc.read::<i32>()?;
        let diff = val.min(999999999) as i32 - current;
        if diff < 0 {
            souls_loc.write::<i32>(current + diff)?;
        } else {
            give_souls(diff)?;
        }
        Ok(())
    }
});

fn give_souls(amount: i32) -> anyhow::Result<()> {
    let args = [
        Arg::Ptr(player()?.get_ptr(ResolvedChrPtr::Stats)?),
        Arg::I32(amount),
    ];

    run_game_function(Function::GiveSouls, &args, Convention::Fastcall)
}

toggle_command!(NoDeath {
    is: {
        Ok(game_state::is_flag(StateFlag::PlayerNoDeath))
    }

    set(state): {
        game_state::set_flag(StateFlag::PlayerNoDeath, state)?;
        if game_state::is_loaded() {
            player()?.set_no_death(state)?;
        }
        Ok(())
    }
});

/// A switch the hook where characters lose health looks at.
macro_rules! health_command {
    ($name:ident, $flag:path) => {
        toggle_command!($name {
            is: { health::is($flag) }
            set(state): { health::set($flag, state) }
        });
    };
}

health_command!(NoDamage, StateFlag::PlayerNoDamage);
health_command!(AllNoDamage, StateFlag::AllNoDamage);
health_command!(AllNoDeath, StateFlag::AllNoDeath);

toggle_command!(OneShot {
    is: { health::is_one_shot() }
    set(state): { health::set_one_shot(state) }
});

toggle_command!(NoHit {
    is: { Ok(game_state::is_flag(StateFlag::PlayerNoHit)) }

    set(state): {
        // The game would clear the flag in the next frame.
        const KEEP: CodeSwitch = CodeSwitch {
            vanilla: (&[0x83, 0x22, 0xfe], &[0x90; 3]),
            scholar: (&[0x83, 0x20, 0xfe], &[0x90; 3]),
        };
        KEEP.set(Patch::NoHit, state)?;
        game_state::set_flag(StateFlag::PlayerNoHit, state)?;
        if game_state::is_loaded() {
            player()?.set_no_hit(state)?;
        }
        Ok(())
    }
});

const VANILLA_INFINITE_POISE_ORIGINAL: [u8; 7] = [0x83, 0xbb, 0xec, 0x05, 0x00, 0x00, 0x00];
const SCHOLAR_INFINITE_POISE_ORIGINAL: [u8; 6] = [0x39, 0x9d, 0xec, 0x05, 0x00, 0x00];
toggle_command!(InfinitePoise {
    is: {
        if is_32() {
            read::<[u8; 7]>(Hook::InfinitePoise).map(|val| val != VANILLA_INFINITE_POISE_ORIGINAL)
        } else {
            read::<[u8; 6]>(Hook::InfinitePoise).map(|val| val != SCHOLAR_INFINITE_POISE_ORIGINAL)
        }
    }

    set(state): {
        if state {
            let orig_instr_len = if is_32() { 7 } else { 6 };

            let mut fun = asm_function("infinite_poise_hook");

            fun.patch::<POINTER>("game_man_imp", BasePointer::GameManagerImp);
            fun.patch_rel32(
                "hook_loc",
                CaveAddr::InfinitePoiseHook,
                Hook::InfinitePoise.ptr() + orig_instr_len,
                4,
            )?;

            install_hook(
                &fun.bytes,
                CaveAddr::InfinitePoiseHook,
                Hook::InfinitePoise,
                orig_instr_len,
            )?;
        } else {
            let bytes: &[u8] = match is_32() {
                true => &VANILLA_INFINITE_POISE_ORIGINAL,
                false => &SCHOLAR_INFINITE_POISE_ORIGINAL,
            };
            write_bytes(Hook::InfinitePoise, bytes)?;
        }
        Ok(())
    }
});

toggle_command!(InfiniteStamina {
    is: {
        read::<u8>(Patch::InfiniteStamina)
            .map(|val| val != 0x83)
    }

    set(state): {
        let byte = if state { 0x82 } else { 0x83 };
        Ok(write::<u8>(Patch::InfiniteStamina, byte)?)
    }
});

toggle_command!(InfiniteDurability {
    is: {
        read::<[u8; 5]>(Patch::InfiniteDurability)
            .map(|val| val == [0x90; 5])
    }

    set(state): {
        let bytes: &[u8] = match (state, is_32()) {
            (true, true) => &[0x90; 5],
            (true, false) => &[0x90; 9],
            (false, true) => &[0xf3, 0x0f, 0x11, 0x47, 0x6c],
            (false, false) => &[0xf3, 0x0f, 0x11, 0xb4, 0xc3, 0x94, 0x00, 0x00, 0x00],
        };
        Ok(write_bytes(Patch::InfiniteDurability, bytes)?)
    }
});

toggle_command!(InfiniteConsumables {
    is: {
        read::<[u8; 4]>(Patch::InfiniteConsumables)
            .map(|val| val == [0x90; 4])
    }

    set(state): {
        let bytes: &[u8] = match (state, is_32()) {
            (true, true) | (true, false) => &[0x90; 4],
            (false, true) => &[0x66, 0x29, 0x5e, 0x18],
            (false, false) => &[0x66, 0x29, 0x73, 0x20],
        };
        Ok(write_bytes(Patch::InfiniteConsumables, bytes)?)
    }
});

const INFINITE_CASTS: CodeSwitch = CodeSwitch {
    vanilla: (&[0x88, 0x43, 0x18], &[0x90; 3]),
    scholar: (&[0x88, 0x4d, 0x20], &[0x90; 3]),
};
toggle_command!(InfiniteCasts {
    is: { INFINITE_CASTS.is(Patch::InfiniteCasts) }
    set(state): { INFINITE_CASTS.set(Patch::InfiniteCasts, state) }
});

const SOUL_MEMORY: [CodeSwitch; 2] = [
    CodeSwitch {
        vanilla: (&[0x89, 0x81, 0xf0, 0x00, 0x00, 0x00], &[0x90; 6]),
        scholar: (&[0x89, 0x81, 0xf4, 0x00, 0x00, 0x00], &[0x90; 6]),
    },
    CodeSwitch {
        vanilla: (&[0x89, 0x91, 0xf8, 0x00, 0x00, 0x00], &[0x90; 6]),
        scholar: (&[0x89, 0x81, 0xfc, 0x00, 0x00, 0x00], &[0x90; 6]),
    },
];
toggle_command!(NoSoulMemoryGain {
    is: { SOUL_MEMORY[0].is(Patch::SoulMemory) }

    set(state): {
        SOUL_MEMORY[1].set(Patch::SoulMemorySecond, state)?;
        SOUL_MEMORY[0].set(Patch::SoulMemory, state)
    }
});

toggle_command!(NoHollowing {
    is: {
        read::<[u8; 6]>(Patch::NoHollowing)
            .map(|val| val == [0x90; 6])
    }

    set(state): {
        let bytes: &[u8] = match (state, is_32()) {
            (true, true) | (true, false) => &[0x90; 6],
            (false, true) => &[0x88, 0x91, 0xa8, 0x01, 0x00, 0x00],
            (false, false) => &[0x88, 0x81, 0xac, 0x01, 0x00, 0x00],
        };
        Ok(write_bytes(Patch::NoHollowing, bytes)?)
    }
});

toggle_command!(NoSoulLoss {
    is: {
        read::<[u8; 6]>(Patch::NoSoulLoss)
            .map(|val| val == [0x90; 6])
    }

    set(state): {
        let bytes: &[u8] = match (state, is_32()) {
            (true, true) => &[0x90; 10],
            (true, false) => &[0x90; 6],
            (false, true) => &[0xc7, 0x80, 0xe8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
            (false, false) => &[0x89, 0x90, 0xec, 0x00, 0x00, 0x00],
        };
        Ok(write_bytes(Patch::NoSoulLoss, bytes)?)
    }
});

toggle_command!(NoSoulGain {
    is: {
        read::<[u8; 5]>(Patch::NoSoulGain)
            .map(|val| val == [0x90; 5])
    }

    set(state): {
        let bytes: &[u8] = match (state, is_32()) {
            (true, true) | (true, false) => &[0x90; 5],
            (false, true) => &[0xe8, 0xf7, 0xf5, 0xff, 0xff],
            (false, false) => &[0xe8, 0x71, 0x01, 0x00, 0x00],
        };
        Ok(write_bytes(Patch::NoSoulGain, bytes)?)
    }
});

toggle_command!(Hidden {
    is: {
        read::<u8>(Patch::PlayerHidden).map(|val| val != 0x84)
    }

    set(state): {
        let byte = if state { 0x85 } else { 0x84 };
        Ok(write::<u8>(Patch::PlayerHidden, byte)?)
    }
});

toggle_command!(Silent {
    is: {
        read::<[u8; 5]>(Patch::PlayerSilent)
            .map(|val| val == [0x90; 5])
    }

    set(state): {
        match is_32() {
            true => {
                let push_op_offset: i32 = match version() {
                    Some(DarkSouls2Version::Vanilla1_0_12) => -4,
                    _ => -1,
                };
                if state {
                    write_bytes(Patch::PlayerSilent, &[0x90; 15])?;
                    write::<u8>(Patch::PlayerSilent.ptr().add(push_op_offset), 0x90)?;
                } else {
                    let mut bytes = match version() {
                        Some(DarkSouls2Version::Vanilla1_0_12) => {
                            vec![
                                0xf3, 0x0f, 0x11, 0x04, 0x24, 0x51, 0x52, 0x53, 0x8b, 0xcf, 0xe8,
                                0x00, 0x00, 0x00, 0x00,
                            ]
                        }
                        _ => {
                            vec![
                                0xf3, 0x0f, 0x11, 0x04, 0x24, 0x52, 0x50, 0x53, 0x8b, 0xcf, 0xe8,
                                0x00, 0x00, 0x00, 0x00,
                            ]
                        }
                    };
                    write_rel_i32(&mut bytes, Patch::PlayerSilent, 11, Function::MakeSound, 4)?;
                    write_bytes(Patch::PlayerSilent, &bytes)?;
                    write::<u8>(Patch::PlayerSilent.ptr().add(push_op_offset), 0x51)?;
                }
            }
            false => {
                if state {
                    write_bytes(Patch::PlayerSilent, &[0x90; 5])?;
                } else {
                    let mut bytes = vec![0xe8; 5];
                    write_rel_i32(&mut bytes, Patch::PlayerSilent, 1, Function::MakeSound, 4)?;
                    write_bytes(Patch::PlayerSilent, &bytes)?;
                }
            }
        }
        Ok(())
    }
});

value_command!(Health, i32 {
    get: {
        player()?.get_hp()
    }

    set(val): {
        Ok(player()?.set_hp(val)?)
    }
});

value_command!(Stamina, i32 {
    get: { player()?.stamina() }
    set(val): { Ok(player()?.set_stamina(val)?) }
});

value_command!(AnimationSpeed, f32 {
    get: { player()?.speed() }
    set(val): { player()?.set_speed(val) }
});

unit_command!(Heal {
    let mut player = player()?;
    let most = player.hollowed_max_hp()?;
    Ok(player.set_hp(most)?)
});

unit_command!(Rtsr {
    // Red Tearstone Ring: just below 30 percent.
    let mut player = player()?;
    let most = player.hollowed_max_hp()?;
    Ok(player.set_hp((most * 30 / 100 - 1).max(1))?)
});

unit_command!(Die {
    Ok(player()?.set_hp(0)?)
});

unit_command!(RestoreCasts {
    player_loaded_check()?;
    if !is_32() {
        ensure_known(Function::RestoreCasts, &[&[0x40, 0x55, 0x53, 0x41, 0x54]])?;
    }
    let bag = ResolvedPtr::GameDataManager
        .get()
        .read_ptr(INVENTORY)
        .read_ptr(SPELL_BAG)?;
    let mut fun = asm_function("restore_casts");
    fun.patch::<POINTER>("spell_bag", bag);
    fun.patch::<POINTER>("fn_restore_casts", Function::RestoreCasts);
    run_custom_function(fun)
});

static POSITIONS: Mutex<[Option<Place>; 2]> = Mutex::new([None; 2]);

fn save_position(slot: usize) -> anyhow::Result<()> {
    player_loaded_check()?;
    let place = Place::of(&mut *player()?)?;
    POSITIONS.lock().unwrap_or_else(PoisonError::into_inner)[slot] = Some(place);
    Ok(())
}

/// Where the player stands.
pub fn here() -> anyhow::Result<Position> {
    player_loaded_check()?;
    Place::of(&mut *player()?)?.position().check()
}

/// Brings the player to a position, with a warp when it's in another area.
pub fn go_to(saved: Position) -> anyhow::Result<()> {
    player_loaded_check()?;
    let saved = saved.check()?;
    let here = Place::of(&mut *player()?)?;
    here.of_position(saved).go()
}

fn restore_position(slot: usize) -> anyhow::Result<()> {
    player_loaded_check()?;
    let place = POSITIONS.lock().unwrap_or_else(PoisonError::into_inner)[slot];
    place.context("No saved position")?.go()
}

unit_command!(SavePosition { save_position(0) });
unit_command!(RestorePosition { restore_position(0) });
unit_command!(SavePosition2 { save_position(1) });
unit_command!(RestorePosition2 { restore_position(1) });

unit_command!(RestoreHumanity {
    let speffect = speffect::RESTORE_HUMANITY;
    player()?.apply_speffect(speffect)
});

unit_command!(Rest {
    let speffect = speffect::REST;
    player()?.apply_speffect(speffect)
});

value_command_set!(ApplyEffect, u32 {
    set(id): { player()?.apply_speffect(speffect::SpEffect::new(id)) }
});

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, bytemuck::AnyBitPattern)]
pub(crate) struct Stats {
    pub vigor: u16,
    pub endurance: u16,
    pub vitality: u16,
    pub attunement: u16,
    pub strength: u16,
    pub dexterity: u16,
    pub intelligence: u16,
    pub faith: u16,
    pub adaptability: u16,
}

impl Stats {
    /// The player's stats, read now (inside a poll from the tick's page
    /// cache). An error means unavailable, not zero.
    pub fn read() -> SysResult<Self> {
        player()?
            .get_ptr(ResolvedChrPtr::Stats)
            .add_offset(stats_offsets::STATS)
            .read::<Self>()
    }
}

const NUM_LEVELS_SHORT: u64 = 0xe2;
const NUM_LEVELS_INT: u64 = 0xe8;
const CURRENT_LEVEL: u64 = 0xec;
const NEW_LEVEL: u64 = 0xf0;
const CURRENT_SOULS: u64 = 0xf4;
const SOULS_AFTER: u64 = 0xf8;
const REQUIRED_SOULS: u64 = 0xfc;

/// What the game's level up reads: the stats to end up with, how many levels
/// they are apart (negative to take some away), the level and the souls.
fn level_up_buffer(
    stats: [u8; 22],
    levels: i32,
    level: i32,
    souls: i32,
) -> Result<[u8; 0x100], SliceError> {
    let mut buffer = [0; 0x100];
    write_to_slice::<[u8; 22]>(&mut buffer, 0, stats)?;
    write_to_slice::<i16>(&mut buffer, NUM_LEVELS_SHORT, levels as i16)?;
    write_to_slice::<i32>(&mut buffer, NUM_LEVELS_INT, levels)?;
    write_to_slice::<i32>(&mut buffer, CURRENT_LEVEL, level)?;
    write_to_slice::<i32>(&mut buffer, NEW_LEVEL, level + levels)?;
    write_to_slice::<i32>(&mut buffer, CURRENT_SOULS, souls)?;
    Ok(buffer)
}

#[repr(u64)]
#[derive(Debug, Clone, Copy, Display)]
pub enum Stat {
    Vigor = 0x0,
    Endurance = 0x2,
    Vitality = 0x4,
    Attunement = 0x6,
    Strength = 0x8,
    Dexterity = 0xa,
    Intelligence = 0xc,
    Faith = 0xe,
    Adaptability = 0x10,
}

impl StatCommand for Stat {
    fn get(&self) -> anyhow::Result<u32> {
        let s = Stats::read()?;
        let val = match self {
            Self::Vigor => s.vigor,
            Self::Endurance => s.endurance,
            Self::Vitality => s.vitality,
            Self::Attunement => s.attunement,
            Self::Strength => s.strength,
            Self::Dexterity => s.dexterity,
            Self::Intelligence => s.intelligence,
            Self::Faith => s.faith,
            Self::Adaptability => s.adaptability,
        };
        Ok(val as u32)
    }
    fn set(&self, val: u32) -> anyhow::Result<()> {
        player_loaded_check()?;

        let player_stats_entity = player()?.get_ptr(ResolvedChrPtr::Stats);

        let stats_base = player_stats_entity.add_offset(stats_offsets::STATS);

        let stat_loc = stats_base.map(|addr| addr + *self as u64);

        let new_stat = val.min(99) as u16;
        let current_stat = stat_loc.read::<u16>()?;
        let num_levels = new_stat as i32 - current_stat as i32;

        let is_negative = num_levels <= 0;

        let current_level = player_stats_entity
            .add_offset(stats_offsets::SOUL_LEVEL)
            .read::<i32>()?;
        anyhow::ensure!(
            current_level
                .checked_add(num_levels)
                .is_some_and(|level| level > 0),
            "This would put the soul level below 1"
        );

        let current_souls = player_stats_entity
            .add_offset(stats_offsets::SOULS)
            .read::<i32>()?;

        let mut stat_bytes = stats_base.read::<[u8; 22]>()?;
        write_to_slice::<u16>(&mut stat_bytes, *self as u64, new_stat)?;

        // Everything from here on is read by the call, or by one still running.
        ensure_no_late_call()?;
        restore_level_check()?;

        let negative_flag_loc = CaveAddr::NegativeFlag;
        let buffer_loc = CaveAddr::LevelUpBuffer.ptr();

        let buffer = level_up_buffer(stat_bytes, num_levels, current_level, current_souls)?;
        write_args(buffer_loc, &buffer)?;
        write_args(negative_flag_loc, &[is_negative as u8])?;

        let mut fun = asm_function("level_up");

        fun.patch::<POINTER>("current_level", buffer_loc + CURRENT_LEVEL);
        fun.patch::<POINTER>("negative_flag", negative_flag_loc);
        fun.patch::<POINTER>("fn_level_lookup", Function::LevelLookup);
        fun.patch::<POINTER>("new_level", buffer_loc + NEW_LEVEL);
        fun.patch::<POINTER>("required_souls", buffer_loc + REQUIRED_SOULS);
        fun.patch::<POINTER>("current_souls", buffer_loc + CURRENT_SOULS);
        fun.patch::<POINTER>("stats_entity", player_stats_entity?);
        fun.patch::<POINTER>("fn_give_souls", Function::GiveSouls);
        fun.patch::<POINTER>("stats_entity", player_stats_entity?);
        fun.patch::<POINTER>("current_souls", buffer_loc + CURRENT_SOULS);
        fun.patch::<POINTER>("required_souls", buffer_loc + REQUIRED_SOULS);
        fun.patch::<POINTER>("souls_after", buffer_loc + SOULS_AFTER);
        fun.patch::<POINTER>("stats_entity", player_stats_entity?);
        fun.patch::<POINTER>("buffer", buffer_loc);
        fun.patch::<POINTER>("fn_level_up", Function::LevelUp);

        stat_loc.write::<u16>(new_stat)?;
        let leveled = (|| {
            if is_negative {
                invert_level_check()?;
            }
            run_custom_function(fun)
        })();
        // Not yet while the call still runs; `update` tries again.
        let restored = restore_level_check();
        if let Err(error) = leveled {
            if !may_have_run(&error) {
                stat_loc.write::<u16>(current_stat)?;
            }
            return Err(error);
        }

        let new_souls = player_stats_entity
            .add_offset(stats_offsets::SOULS)
            .read::<i32>()?;

        give_souls(current_souls - new_souls)?;
        Ok(restored?)
    }
}

/// Whether the game's level-up function takes levels away instead.
static LEVEL_CHECK_INVERTED: AtomicBool = AtomicBool::new(false);

/// The condition of the jump that refuses a level that isn't higher.
fn write_level_check(condition: u8) -> SysResult {
    const LEVEL_CHECK: Offset = Offset {
        x86: 0x32,
        x64: 0x39,
    };
    write::<u8>(Function::LevelUp.add(LEVEL_CHECK.resolve()), condition)
}

fn invert_level_check() -> SysResult {
    LEVEL_CHECK_INVERTED.store(true, Ordering::Relaxed);
    write_level_check(0x85)
}

/// Lets the game level up as usual again, once no call needs it otherwise.
pub(crate) fn restore_level_check() -> SysResult {
    if LEVEL_CHECK_INVERTED.load(Ordering::Relaxed) {
        ensure_no_late_call()?;
        write_level_check(0x84)?;
        LEVEL_CHECK_INVERTED.store(false, Ordering::Relaxed);
    }
    Ok(())
}

pub fn position() -> SysResult<[f32; 16]> {
    let pointer = game_manager_imp::player_coords_chain().follow_pointers()?;
    read::<[f32; 16]>(pointer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taking_levels_away_is_a_negative_number_in_both_sizes() {
        let sent = level_up_buffer([18; 22], -2, 50, 900).unwrap();
        let short = read_from_slice::<i16>(&sent, NUM_LEVELS_SHORT).unwrap();
        assert_eq!(short, -2);
        let long = read_from_slice::<[i32; 4]>(&sent, NUM_LEVELS_INT).unwrap();
        assert_eq!(long, [-2, 50, 48, 900]);
    }
}
