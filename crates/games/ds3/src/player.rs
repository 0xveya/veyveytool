use {
    crate::{
        camera,
        chr_ins::{ChrIns, Flag},
        game_state::{self, StateFlag},
        mem::run_game_function,
        obj_refs::PLAYER,
        offsets::module_offsets::{Data, Function, Patch},
        pointer_cache::ResolvedPtr,
        utils::{found, player_loaded_check},
    },
    anyhow::{Context, ensure},
    std::sync::{Mutex, PoisonError},
    strum::Display,
    veyveytool_game::{
        code_switch::NumberSwitch, command::StatCommand, obj_ref::ObjGuard, position::Position,
        toggle_command, unit_command, value_command, value_command_set,
    },
    veyveytool_memory::{
        address::{Address, ChainReadExt},
        sys::{call::Arg, read, sys_error::SysResult, write},
    },
};

pub fn player() -> SysResult<ObjGuard<'static, ChrIns>> {
    PLAYER.obj()
}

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

/// A switch of the player's character, set again after every load.
macro_rules! impl_kept_command {
    ($struct_name:ident, |$chr:ident, $state:ident| $set:expr) => {
        toggle_command!($struct_name {
            is: { game_state::is_flag(StateFlag::$struct_name) }

            set(state): {
                game_state::set_flag(StateFlag::$struct_name, state)?;
                if game_state::is_loaded() {
                    #[allow(unused_mut)]
                    let mut $chr = player()?;
                    let $state = state;
                    $set?;
                }
                Ok(())
            }
        });
    };
}

impl_kept_command!(NoDamage, |chr, state| chr.set_no_damage(state));
impl_kept_command!(NoHit, |chr, state| chr.set_flag(Flag::NoHit, state));
impl_kept_command!(InfinitePoise, |chr, state| chr.set_infinite_poise(state));
impl_kept_command!(InfiniteConsumables, |chr, state| chr
    .set_flag(Flag::InfiniteConsumables, state));

value_command!(Health, i32 {
    get: { player()?.get_hp() }
    set(val): { Ok(player()?.set_hp(val)?) }
});

value_command!(Fp, i32 (display = "FP") {
    get: { player()?.fp().read::<i32>() }
    set(val): { Ok(player()?.fp().write::<i32>(val)?) }
});

value_command!(Stamina, i32 {
    get: { player()?.stamina().read::<i32>() }
    set(val): { Ok(player()?.stamina().write::<i32>(val)?) }
});

unit_command!(Heal {
    let mut chr = player()?;
    let max = chr.get_max_hp()?;
    Ok(chr.set_hp(max)?)
});

unit_command!(Rtsr {
    // Red Tearstone Ring: just below 20 percent.
    let mut chr = player()?;
    let max = chr.get_max_hp()?;
    Ok(chr.set_hp((max / 5 - 1).max(1))?)
});

unit_command!(Rest {
    player_loaded_check()?;
    let rest = found(Function::Rest, "Rest")?;
    let args = [Arg::Ptr(ResolvedPtr::PlayerIns.get()?), Arg::U32(10)];
    run_game_function(rest, &args)?;
    // Fills up from the storage box.
    run_game_function(Function::RefreshFromStorage, &[])
});

const EMBER: u32 = 3290;
unit_command!(Ember {
    change_effect(Function::ApplySpEffect, EMBER)
});

fn change_effect(function: Function, id: u32) -> anyhow::Result<()> {
    player_loaded_check()?;
    ChrIns::new(ResolvedPtr::PlayerIns.get()?).change_effect(function, id)
}

value_command_set!(ApplyEffect, u32 {
    set(id): { change_effect(Function::ApplySpEffect, id) }
});

value_command_set!(RemoveEffect, u32 {
    set(id): { change_effect(Function::FindAndRemoveSpEffect, id) }
});

const DURABILITY: NumberSwitch = NumberSwitch {
    opcode: &[0x0f],
    at: &[1],
    original: 0x85,
    changed: 0x84,
};
toggle_command!(InfiniteDurability {
    is: { DURABILITY.is(found(Patch::InfiniteDurability, "Infinite durability")?) }
    set(state): {
        DURABILITY.set(found(Patch::InfiniteDurability, "Infinite durability")?, state)
    }
});

unit_command!(Die {
    Ok(player()?.set_hp(0)?)
});

value_command!(AnimationSpeed, f32 {
    get: { player()?.animation_speed().read::<f32>() }

    set(val): {
        ensure!(val.is_finite() && val >= 0.0, "The animation speed can't be negative");
        Ok(player()?.animation_speed().write::<f32>(val)?)
    }
});

#[repr(u64)]
#[derive(Debug, Clone, Copy, Display)]
#[strum(serialize_all = "title_case")]
pub enum Stat {
    Vigor = 0x44,
    Attunement = 0x48,
    Endurance = 0x4c,
    Strength = 0x50,
    Dexterity = 0x54,
    Intelligence = 0x58,
    Faith = 0x5c,
    Luck = 0x60,
    Vitality = 0x6c,
}

const SOUL_LEVEL: u64 = 0x70;
const TOTAL_SOULS: u64 = 0x78;

impl StatCommand for Stat {
    fn get(&self) -> anyhow::Result<u32> {
        player_loaded_check()?;
        Ok(read::<u32>(
            ResolvedPtr::PlayerGameData.get()? + *self as u64,
        )?)
    }

    fn set(&self, value: u32) -> anyhow::Result<()> {
        player_loaded_check()?;
        let data = ResolvedPtr::PlayerGameData.get()?;
        let value = value.clamp(1, 99) as i32;
        let old = read::<i32>(data + *self as u64)?;
        let level = read::<i32>(data + SOUL_LEVEL)?;
        let new_level = level_after(level, old, value)?;
        // The game compares the level with all souls ever found.
        let cost: u32 = (level + 1..=new_level).map(level_up_cost).sum();
        if cost > 0 {
            let total = read::<u32>(data + TOTAL_SOULS)?;
            write::<u32>(data + TOTAL_SOULS, total.saturating_add(cost))?;
        }
        write::<i32>(data + SOUL_LEVEL, new_level)?;
        Ok(write::<i32>(data + *self as u64, value)?)
    }
}

/// The level that belongs to a stat going from `old` to `new`.
fn level_after(level: i32, old: i32, new: i32) -> anyhow::Result<i32> {
    level
        .checked_add(new.saturating_sub(old))
        .filter(|level| (1..=802).contains(level))
        .context("This would put the soul level outside 1 to 802")
}

/// What going up to `level` costs.
fn level_up_cost(level: i32) -> u32 {
    const FIRST: [u32; 10] = [673, 690, 707, 724, 741, 758, 775, 793, 811, 829];
    if let Some(cost) = usize::try_from(level - 2).ok().and_then(|i| FIRST.get(i)) {
        return *cost;
    }
    let x = f64::from(level);
    (0.02 * x.powi(3) + 3.06 * x.powi(2) + 105.6 * x - 895.)
        .max(0.)
        .round() as u32
}

/// Where you are: the map block, the position in it and the angle you face.
pub fn position() -> anyhow::Result<(u32, [f32; 3], f32)> {
    let block = player()?.block_id()?;
    let (at, angle) = camera::player()?;
    ensure!(at.iter().all(|v| v.is_finite()), "Position unavailable");
    Ok((block, at, angle))
}

static POSITIONS: Mutex<[Option<Position>; 2]> = Mutex::new([None; 2]);

/// Where the player stands.
pub fn here() -> anyhow::Result<Position> {
    player_loaded_check()?;
    let (block, at, angle) = position()?;
    Position { block, at, angle }.check()
}

/// Moves the player within the same area; anywhere else warps there, which
/// takes a loading screen.
pub fn go_to(saved: Position) -> anyhow::Result<()> {
    player_loaded_check()?;
    let saved = saved.check()?;
    if player()?.block_id()? != saved.block {
        return crate::travel::warp_and_wait(saved);
    }
    camera::move_player(saved.at)?;
    camera::turn_player(saved.angle)
}

fn save_position(slot: usize) -> anyhow::Result<()> {
    let here = here()?;
    POSITIONS.lock().unwrap_or_else(PoisonError::into_inner)[slot] = Some(here);
    Ok(())
}

fn restore_position(slot: usize) -> anyhow::Result<()> {
    let saved = POSITIONS.lock().unwrap_or_else(PoisonError::into_inner)[slot];
    go_to(saved.context("No saved position")?)
}

unit_command!(SavePosition { save_position(0) });
unit_command!(RestorePosition { restore_position(0) });
unit_command!(SavePosition2 { save_position(1) });
unit_command!(RestorePosition2 { restore_position(1) });

#[cfg(test)]
mod tests {
    use super::{level_after, level_up_cost};

    #[test]
    fn levels_cost_what_the_game_asks() {
        assert_eq!(level_up_cost(2), 673);
        assert_eq!(level_up_cost(11), 829);
        assert_eq!(level_up_cost(12), 847);
        assert_eq!(level_up_cost(1), 0);
        assert_eq!(level_after(10, 5, 8).unwrap(), 13);
        assert!(level_after(1, 10, 9).is_err());
    }
}
