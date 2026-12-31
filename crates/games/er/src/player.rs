pub use crate::{
    obj_refs::{player, torrent},
    offsets::{chr_dbg_flags::ChrDbgOffset, game_data_man::PlayerGameDataOffset},
};
use {
    crate::{
        chr_ins::ResolvedChrPtr,
        emevd,
        game_state::{self, StateFlag},
        is_player_loaded,
        mem::*,
        offsets::{
            chr_ins::{bit_flags, data_offsets, physics_offsets, ride_offsets},
            code_cave::CaveAddr,
            game_man,
            module_offsets::{BasePointer, Data, Function, Hook, Patch},
            world_chr_man,
        },
        pointer_cache::ResolvedPtr,
        resources::ASM,
        utils::{dlc_check, player_loaded_check, switch_both},
    },
    anyhow::Context,
    strum::Display,
    veyveytool_game::{
        command::StatCommand, position::Position, toggle_command, unit_command, value_command,
        value_command_set,
    },
    veyveytool_memory::asm::{BYTE, DWORD},
    veyveytool_memory::{
        address::{Address, ChainReadExt, POINTER},
        attached::version,
        game_version::{EldenRingVersion, EldenRingVersion::*},
        slice_ops::write_to_slice,
        sys::{
            call::Arg,
            install_hook, read,
            sys_error::{SysError, SysResult},
            write, write_bytes,
        },
    },
};

fn is_chr_dbg_flag(offset: ChrDbgOffset) -> SysResult<bool> {
    read::<u8>(Data::ChrDbgFlags.ptr() + offset as u64).map(|val| val == 1)
}

fn set_chr_dbg_flag(offset: ChrDbgOffset, state: bool) -> anyhow::Result<()> {
    Ok(write::<u8>(
        Data::ChrDbgFlags.ptr() + offset as u64,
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

impl_chr_dbg!(NoDeath, ChrDbgOffset::PlayerNoDeath);
impl_chr_dbg!(OneShot, ChrDbgOffset::OneShot);
impl_chr_dbg!(InfiniteStamina, ChrDbgOffset::InfiniteStamina);
impl_chr_dbg!(InfiniteFp, ChrDbgOffset::InfiniteFp);
impl_chr_dbg!(InfiniteArrows, ChrDbgOffset::InfiniteArrows);
impl_chr_dbg!(InfiniteConsumables, ChrDbgOffset::InfiniteConsumables);
impl_chr_dbg!(Hidden, ChrDbgOffset::Hidden);
impl_chr_dbg!(Silent, ChrDbgOffset::Silent);
impl_chr_dbg!(AllNoDeath, ChrDbgOffset::AllNoDeath);
impl_chr_dbg!(AllNoDamage, ChrDbgOffset::AllNoDamage);
impl_chr_dbg!(AllNoHit, ChrDbgOffset::AllNoHit);
impl_chr_dbg!(AllNoAttack, ChrDbgOffset::AllNoAttack);
impl_chr_dbg!(AllNoMove, ChrDbgOffset::AllNoMove);
impl_chr_dbg!(AllDisableAi, ChrDbgOffset::AllDisableAi);

toggle_command!(NoHit {
    is: { player()?.flags().is_bit_set(bit_flags::NO_HIT) }
    set(state): { Ok(player()?.flags().set_bit(bit_flags::NO_HIT, state)?) }
});

toggle_command!(NoGravity {
    is: {
        player()?.get_ptr(ResolvedChrPtr::PhysicsModule)
            .add_offset(physics_offsets::NO_GRAVITY).read::<u8>().map(|v| v != 0)
    }
    set(state): {
        player()?.get_ptr(ResolvedChrPtr::PhysicsModule)
            .add_offset(physics_offsets::NO_GRAVITY).write(u8::from(state))?;
        if let Ok(mut horse) = torrent() {
            horse.get_ptr(ResolvedChrPtr::PhysicsModule)
                .add_offset(physics_offsets::NO_GRAVITY).write(u8::from(state))?;
        }
        Ok(())
    }
});

macro_rules! resource {
    ($name:ident, $display:literal, $current:ident, $max:ident) => {
        value_command!($name, i32 (display = $display) {
            get: {
                player()?.get_ptr(ResolvedChrPtr::DataModule).add_offset(data_offsets::$current).read()
            }
            set(value): {
                let data = player()?.get_ptr(ResolvedChrPtr::DataModule);
                let max = data.add_offset(data_offsets::$max).read::<i32>()?;
                anyhow::ensure!((0..=max).contains(&value), "Enter a value between 0 and {max}");
                Ok(data.add_offset(data_offsets::$current).write(value)?)
            }
        });
    };
}

resource!(Fp, "FP", FP, MAX_FP);
resource!(Stamina, "Stamina", SP, MAX_SP);

unit_command!(Heal {
    let mut chr = player()?;
    let max = chr.get_max_hp()?;
    Ok(chr.set_hp(max)?)
});

unit_command!(Rfbs (display = "RFBS") {
    Ok(set_rfbs_hp()?)
});

value_command_set!(ApplyEffect, u32 {
    set(id): { player()?.set_speffect(id) }
});

value_command_set!(RemoveEffect, u32 {
    set(id): { player()?.remove_speffect(id) }
});

toggle_command!(NoDamage {
    is: {
        Ok(game_state::is_flag(StateFlag::PlayerNoDamage))
    }

    set(state): {
        game_state::set_flag(StateFlag::PlayerNoDamage, state)?;
        if game_state::is_loaded() {
            set_no_damage(state)?;
        }
        Ok(())

    }
});

pub fn set_no_damage(state: bool) -> SysResult {
    player()?.set_no_damage(state)
}

value_command!(Health, i32 {
    get: {
        player()?.get_current_hp()
    }

    set(val): {
        Ok(player()?.set_hp(val)?)
    }
});

unit_command!(Die {
    Ok(player()?.set_hp(0)?)
});

value_command!(AnimationSpeed, f32 {
    get: {
        player()?.get_animation_speed()
    }

    set(val): {
        anyhow::ensure!(val.is_finite() && val >= 0.0, "The animation speed can't be negative");
        Ok(player()?.set_animation_speed(val)?)
    }
});

unit_command!(Rest {
    emevd::rest()
});

toggle_command!(RuneArc {
    is: {
        Ok(player_game_data().is_ok_and(|data| data.rune_arc_active != 0)
            || game_state::is_flag(StateFlag::RuneArc))
    }

    set(state): {
        game_state::set_flag(StateFlag::RuneArc, state)?;
        if game_state::is_loaded() {
            set_rune_arc(state)?;
        }
        Ok(())
    }
});

pub fn set_rune_arc(state: bool) -> SysResult {
    ResolvedPtr::PlayerGameData
        .get()
        .add_offset(PlayerGameDataOffset::RuneArc as i32)
        .write::<u8>(state as u8)
}

toggle_command!(SetRfbsOnLoad {
    is: {
        Ok(game_state::is_flag(StateFlag::Rfbs))
    }

    set(state): {
        Ok(game_state::set_flag(StateFlag::Rfbs, state)?)
    }
});

pub fn set_rfbs_hp() -> SysResult {
    let max_hp = player()?.get_max_hp()?;
    player()?.set_hp((max_hp * 20) / 100 - 1)
}

value_command!(Runes, u32 (cli_name = "souls") {
    get: {
        Ok(player_game_data()?.rune_count)
    }

    set(val): {
        let current_amount = player_game_data()?.rune_count;
        let to_give = i64::from(val.min(999_999_999)) - i64::from(current_amount);
        give_runes(to_give as u64)
    }
});

fn give_runes(amount: u64) -> anyhow::Result<()> {
    player_loaded_check()?;

    let args = [
        Arg::Ptr(ResolvedPtr::PlayerGameData.get()?),
        Arg::U64(amount),
    ];

    run_game_function(Function::GiveRunes, &args)
}

toggle_command!(TorrentAnywhere {
    is: {
        read::<[u8; 3]>(Patch::WhistleDisabled)
            .map(|val| val != [0x0f, 0x95, 0xc0])
    }

    set(state): {
        let patch = |at: Patch| {
            move |on| write_bytes(at, if on { &[0x30, 0xc0, 0x90] } else { &[0x0f, 0x95, 0xc0] })
        };
        Ok(switch_both(
            state,
            patch(Patch::TorrentDisabledUnderworld),
            patch(Patch::WhistleDisabled),
        )?)
    }
});

toggle_command!(NoRuneLossOnDeath {
    is: {
        read::<u8>(Patch::NoRuneLossOnDeath)
            .map(|val| val != 0xf)
    }

    set(state): {
        let orig_bytes = match version::<EldenRingVersion>() {
            Some(v) if v <= Version2_0_1 => [0xf, 0x84, 0xdc, 0x1, 0x0, 0x0],
            _ => [0xf, 0x84, 0xe4, 0x1, 0x0, 0x0],
        };
        match state {
            true => {
                let mut bytes = [0xe9, 0x0, 0x0, 0x0, 0x0, 0x90];
                let orig_jump = i32::from_le_bytes([
                    orig_bytes[2],
                    orig_bytes[3],
                    orig_bytes[4],
                    orig_bytes[5],
                ]);
                write_to_slice::<i32>(&mut bytes, 1, orig_jump + 1)?;
                write_bytes(Patch::NoRuneLossOnDeath, &bytes)?
            }
            false => write_bytes(Patch::NoRuneLossOnDeath, &orig_bytes)?,
        }
        Ok(())
    }
});

const NO_TIME_PASS_ORIGINAL: [u8; 5] = [0x4c, 0x8b, 0x74, 0x24, 0x70];
toggle_command!(NoTimePassOnDeath {
    is: {
        read::<[u8; 5]>(Hook::NoTimePassOnDeath)
            .map(|val| val != NO_TIME_PASS_ORIGINAL)
    }

    set(state): {
        match state {
            true => {
                let mut fun = ASM.get_function("no_time_pass_on_death");

                fun.patch::<POINTER>("world_area_time_impl", BasePointer::WorldAreaTimeImpl);
                fun.patch::<POINTER>("game_man", BasePointer::GameMan);
                fun.patch::<BYTE>("stored_time_off", game_man::stored_time() as u8);
                fun.patch_rel32("hook_loc", CaveAddr::NoTimePassOnDeathHook, Hook::NoTimePassOnDeath.add(5), 4)?;

                install_hook(
                    &fun.bytes,
                    CaveAddr::NoTimePassOnDeathHook,
                    Hook::NoTimePassOnDeath,
                    5,
                )?
            }
            false => write::<[u8; 5]>(Hook::NoTimePassOnDeath, NO_TIME_PASS_ORIGINAL)?,
        }
        Ok(())
    }
});

toggle_command!(TorrentNoDeath {
    is: {
        Ok(game_state::is_flag(StateFlag::TorrentNoDeath))
    }

    set(state): {
        game_state::set_flag(StateFlag::TorrentNoDeath, state)?;
        if game_state::is_loaded() {
            set_torrent_no_death(state)?;
        }
        Ok(())
    }
});

pub fn set_torrent_no_death(state: bool) -> SysResult {
    torrent()?.set_no_death(state)
}

toggle_command!(InfinitePoise {
    is: {
        read::<[u8; 7]>(Hook::PlayerInfinitePoise)
            .map(|val| val != infinite_poise_bytes_original())
    }

    set(state): {
        Ok(switch_both(state, set_infinite_poise_hook, set_no_grab_hook)?)
    }
});

const GRAB_HOOK_BYTES_ORIGINAL: [u8; 9] = [0x41, 0x8b, 0x56, 0x44, 0x48, 0x8d, 0x4c, 0x24, 0x40];
fn infinite_poise_bytes_original() -> [u8; 7] {
    match version::<EldenRingVersion>() {
        Some(v) if v <= Version1_2_3 => [0x4c, 0x8b, 0xc7, 0x41, 0x0f, 0xb6, 0xd6],
        _ => [0x4c, 0x8b, 0xc7, 0x40, 0x0f, 0xb6, 0xd5],
    }
}

fn set_infinite_poise_hook(state: bool) -> SysResult {
    if state {
        let mut fun = ASM.get_function("infinite_poise_hook");
        // It starts with the instructions its jump replaces.
        let replaced = infinite_poise_bytes_original();
        fun.bytes[..replaced.len()].copy_from_slice(&replaced);

        fun.patch::<POINTER>("world_chr_man", BasePointer::WorldChrMan);
        fun.patch::<DWORD>("player_ins_off", world_chr_man::player_ins() as u32);
        fun.patch::<POINTER>("fn_get_chr_ins", Function::GetChrInsByEntityId);
        fun.patch_rel32(
            "hook_loc",
            CaveAddr::InfinitePoiseHook,
            Hook::PlayerInfinitePoise.add(7),
            4,
        )?;

        install_hook(
            &fun.bytes,
            CaveAddr::InfinitePoiseHook,
            Hook::PlayerInfinitePoise,
            7,
        )
    } else {
        write_bytes(Hook::PlayerInfinitePoise, &infinite_poise_bytes_original())
    }
}

fn set_no_grab_hook(state: bool) -> SysResult {
    if state {
        let mut fun = ASM.get_function("grab_hook");

        let location = CaveAddr::NoGrabHook;
        let skip_grab_jmp_location = Hook::PlayerNoGrab.add(0x95);

        fun.patch::<POINTER>("world_chr_man", BasePointer::WorldChrMan);
        fun.patch::<DWORD>("player_ins_off", world_chr_man::player_ins() as u32);
        fun.patch_rel32(
            "skip_grab_jmp_location",
            location,
            skip_grab_jmp_location,
            4,
        )?;
        fun.patch_rel32("hook_loc", location, Hook::PlayerNoGrab.add(9), 4)?;

        install_hook(&fun.bytes, location, Hook::PlayerNoGrab, 9)
    } else {
        write_bytes(Hook::PlayerNoGrab, &GRAB_HOOK_BYTES_ORIGINAL)
    }
}

pub fn map_coords() -> SysResult<[f32; 3]> {
    read::<[f32; 3]>(player()?.base + world_chr_man::player_ins_offsets::current_map_coords())
}

/// The map block the player is in, and where in it.
pub fn position() -> SysResult<(u32, [f32; 3])> {
    let block = player()?.block_id()?;
    Ok((block, map_coords()?))
}

/// The player's physics position: the space the camera (`camera::camera`)
/// lives in, unlike the map-block coordinates of [`map_coords`].
pub fn physics_coords() -> SysResult<[f32; 3]> {
    player()?.local_coords()
}

/// Move the player within its area, in [`physics_coords`] space.
pub fn set_physics_coords(coords: [f32; 3]) -> anyhow::Result<()> {
    crate::utils::player_loaded_check()?;
    anyhow::ensure!(coords.iter().all(|v| v.is_finite()), "Invalid position");
    Ok(player()?.set_local_coords(coords)?)
}

/// Whether the player is on Torrent.
pub fn riding() -> SysResult<bool> {
    let node = player()?
        .get_ptr(ResolvedChrPtr::RideModule)
        .read_ptr(ride_offsets::NODE)?;
    Ok(!node.is_null() && read::<i32>(node + ride_offsets::IS_RIDING)? != 0)
}

/// Where the player, or Torrent while mounted, is in [`physics_coords`]
/// space.
pub fn body_coords() -> SysResult<[f32; 3]> {
    if riding()? {
        torrent()?.local_coords()
    } else {
        physics_coords()
    }
}

/// Move the player, or Torrent with its rider while mounted, within its
/// area in [`physics_coords`] space.
pub fn set_body_coords(coords: [f32; 3]) -> anyhow::Result<()> {
    if !riding()? {
        return set_physics_coords(coords);
    }
    crate::utils::player_loaded_check()?;
    anyhow::ensure!(coords.iter().all(|v| v.is_finite()), "Invalid position");
    Ok(torrent()?.set_local_coords(coords)?)
}

pub fn map_angle() -> SysResult<f32> {
    read::<f32>(player()?.base + world_chr_man::player_ins_offsets::current_map_angle())
}

#[repr(C)]
#[derive(Default, Clone, Copy, bytemuck::AnyBitPattern)]
pub struct PlayerGameData {
    vftable: usize,
    pub character_event_id: u32,
    pub player_id: u32,
    pub current_hp: u32,
    pub current_max_hp: u32,
    pub base_max_hp: u32,
    pub current_fp: u32,
    pub current_max_fp: u32,
    pub base_max_fp: u32,
    unk28: f32,
    pub current_stamina: u32,
    pub current_max_stamina: u32,
    pub base_max_stamina: u32,
    unk38: f32,
    pub vigor: u32,
    pub mind: u32,
    pub endurance: u32,
    pub strength: u32,
    pub dexterity: u32,
    pub intelligence: u32,
    pub faith: u32,
    pub arcane: u32,
    pub base_hero_point: f32,
    pub base_hero_point_2: f32,
    pub base_durability: f32,
    pub level: u32,
    pub rune_count: u32,
    pub rune_memory: u32,
    unk74: u32,
    pub poison_resist: u32,
    pub rot_resist: u32,
    pub bleed_resist: u32,
    pub death_resist: u32,
    pub frost_resist: u32,
    pub sleep_resist: u32,
    pub madness_resist: u32,
    pub pending_block_clear_bonus: f32,
    pub chr_type: i32,
    character_name: [u16; 17],
    pub gender: u8,
    pub archetype: u8,
    pub vow_type: u8,
    unkc1: u8,
    pub voice_type: u8,
    pub starting_gift: u8,
    unkc4: u8,
    pub unlocked_magic_slots: u8,
    pub unlocked_talisman_slots: u8,
    pub matchmaking_spirit_ashes_level: u8,
    pub total_summon_count: u32,
    pub coop_success_count: u32,
    pub game_data_man_index: u32,
    unkd4: [u8; 0xb],
    pub furlcalling_finger_remedy_active: u8,
    unke0: u8,
    unke1: u8,
    pub matching_weapon_level: u8,
    pub white_ring_active: u8,
    pub blue_ring_active: u8,
    pub multiplay_role: u8,
    unke6: u8,
    pub is_my_world: u8,
    unke8: [u8; 0x3],
    unke9: u8,
    pub character_id: u32,
    pub invasions_success_count: u32,
    pub solo_breakin_point: u32,
    pub invaders_killed: u32,
    pub scadutree_blessing: u8,
    pub revered_spirit_ash: u8,
    pub resist_curse_item_count: u8,
    pub rune_arc_active: u8,
    unk100: u8,
    pub max_hp_flask: u8,
    pub max_fp_flask: u8,
}

impl PlayerGameData {
    /// What the character is called.
    pub fn name(&self) -> String {
        let units = self.character_name.split(|unit| *unit == 0).next();
        String::from_utf16_lossy(units.unwrap_or_default())
    }
}

/// The player's `PlayerGameData`, read now (inside a poll it comes from the
/// tick's page snapshot). An error means the player isn't loaded: stats are
/// unavailable, not zero.
pub fn player_game_data() -> SysResult<PlayerGameData> {
    if !is_player_loaded() {
        return Err(SysError::null_pointer(
            &veyveytool_game::obj_ref::PlayerPointerType,
        ));
    }
    ResolvedPtr::PlayerGameData.get().read::<PlayerGameData>()
}

#[repr(i32)]
#[derive(Debug, Clone, Copy, Display)]
#[strum(serialize_all = "title_case")]
pub enum Stat {
    Vigor = 0x3c,
    Mind = 0x40,
    Endurance = 0x44,
    Strength = 0x48,
    Dexterity = 0x4c,
    Intelligence = 0x50,
    Faith = 0x54,
    Arcane = 0x58,
    ScadutreeBlessing = 0xfc,
    ReveredSpiritAsh = 0xfd,
}

impl StatCommand for Stat {
    fn get(&self) -> anyhow::Result<u32> {
        anyhow::ensure!(is_player_loaded(), "Player not loaded");
        let field = ResolvedPtr::PlayerGameData.get().add_offset(*self as i32);
        Ok(match self {
            Self::ScadutreeBlessing | Self::ReveredSpiritAsh => u32::from(field.read::<u8>()?),
            _ => field.read::<u32>()?,
        })
    }

    fn set(&self, val: u32) -> anyhow::Result<()> {
        set_stat(*self, val)
    }
}

fn set_stat(stat: Stat, val: u32) -> anyhow::Result<()> {
    player_loaded_check()?;

    match stat {
        Stat::ScadutreeBlessing | Stat::ReveredSpiritAsh => {
            dlc_check()?;

            ResolvedPtr::PlayerGameData
                .get()
                .add_offset(stat as i32)
                .write::<u8>(val.min(20) as u8)?;
        }
        _ => {
            let val = val.min(99) as i32;

            let game_data = ResolvedPtr::PlayerGameData.get()?;
            let current_val = read::<i32>(game_data + stat as u64)?;

            let current_level = read::<i32>(game_data + PlayerGameDataOffset::RuneLevel as u64)?;
            let new_level = level_after(current_level, current_val, val)?;

            if new_level > current_level {
                let rune_cost: u32 = (current_level + 1..=new_level)
                    .map(|level| level_up_cost(level) as u32)
                    .sum();
                let rune_memory = game_data + PlayerGameDataOffset::RuneMemory as u64;
                let spent = read::<u32>(rune_memory)?;
                write::<u32>(rune_memory, spent.saturating_add(rune_cost))?;
            }
            write::<i32>(
                game_data + PlayerGameDataOffset::RuneLevel as u64,
                new_level,
            )?;
            write::<i32>(game_data + stat as u64, val)?;
        }
    }
    Ok(())
}

/// The level that belongs to a stat going from `old` to `new`.
fn level_after(level: i32, old: i32, new: i32) -> anyhow::Result<i32> {
    level
        .checked_add(new.saturating_sub(old))
        .filter(|level| (1..=713).contains(level))
        .context("This would put the rune level outside 1 to 713")
}

fn level_up_cost(next_level: i32) -> i32 {
    let base_level_offset = 80.0_f32;
    let initial_level_up_cost = 0.1_f32;
    let initial_level_up_offset = 1.0_f32;
    let level_up_cost_increase = 0.02_f32;
    let level_up_increase_interval = 92.0_f32;

    let base_level = next_level as f32 + base_level_offset;
    let adjusted_level = 0.0_f32.max(base_level - level_up_increase_interval);
    let cost =
        base_level * base_level * (level_up_cost_increase * adjusted_level + initial_level_up_cost)
            + initial_level_up_offset;
    cost as i32
}

toggle_command!(NoRuneGain {
    is: { crate::scanned::NO_RUNE_GAIN.is() }
    set(state): { crate::scanned::NO_RUNE_GAIN.set(state) }
});

toggle_command!(NoRuneArcLoss {
    is: { crate::scanned::NO_RUNE_ARC_LOSS.is() }
    set(state): { crate::scanned::NO_RUNE_ARC_LOSS.set(state) }
});

static POSITIONS: std::sync::Mutex<[Option<Position>; 2]> = std::sync::Mutex::new([None; 2]);

/// Whether positions in two map blocks can be compared through [`absolute`]:
/// the tiles of one overworld can, any other block only with itself.
fn share_space(a: u32, b: u32) -> bool {
    a == b || a >> 24 == b >> 24 && matches!(a >> 24, 0x3c | 0x3d)
}

/// Map coordinates in a space shared by every tile of an overworld; legacy
/// areas keep their own coordinates.
fn absolute(map: [f32; 3], block: u32) -> [f32; 3] {
    const GRID: f32 = 256.;
    match (block >> 24) & 0xff {
        0x3c | 0x3d => [
            map[0] + GRID * ((block >> 16) & 0xff) as f32,
            map[1],
            map[2] + GRID * ((block >> 8) & 0xff) as f32,
        ],
        _ => map,
    }
}

/// Where the player stands.
pub fn here() -> anyhow::Result<Position> {
    crate::utils::player_loaded_check()?;
    let (block, at) = position()?;
    let angle = map_angle()?;
    Position { block, at, angle }.check()
}

fn save_position(slot: usize) -> anyhow::Result<()> {
    POSITIONS.lock().unwrap_or_else(|e| e.into_inner())[slot] = Some(here()?);
    Ok(())
}

/// Moves the player within the same area; anywhere else warps there, which
/// takes a loading screen.
pub fn go_to(saved: Position) -> anyhow::Result<()> {
    crate::utils::player_loaded_check()?;
    let saved = saved.check()?;
    let block = player()?.block_id()?;
    if !share_space(block, saved.block) {
        return crate::travel::warp_and_wait(saved.block as i32, saved.at, saved.angle);
    }
    let to = absolute(saved.at, saved.block);
    let from = absolute(map_coords()?, block);
    let delta = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let coords = body_coords()?;
    set_body_coords([
        coords[0] + delta[0],
        coords[1] + delta[1],
        coords[2] + delta[2],
    ])?;
    write(
        player()?.base + world_chr_man::player_ins_offsets::current_map_angle(),
        saved.angle,
    )?;
    Ok(())
}

fn restore_position(slot: usize) -> anyhow::Result<()> {
    let saved = POSITIONS.lock().unwrap_or_else(|e| e.into_inner())[slot];
    go_to(saved.context("No saved position")?)
}

unit_command!(SavePosition { save_position(0) });
unit_command!(RestorePosition { restore_position(0) });
unit_command!(SavePosition2 { save_position(1) });
unit_command!(RestorePosition2 { restore_position(1) });

#[cfg(test)]
mod tests {
    #[test]
    fn a_stat_never_takes_the_level_out_of_range() {
        use super::level_after;
        assert_eq!(level_after(9, 14, 15).unwrap(), 10);
        assert_eq!(level_after(9, 14, 6).unwrap(), 1);
        assert!(level_after(9, 14, 0).is_err());
        assert!(level_after(713, 98, 99).is_err());
        assert!(level_after(i32::MAX, 0, 99).is_err());
    }

    #[test]
    fn only_the_tiles_of_one_overworld_are_compared() {
        use super::share_space;
        assert!(share_space(0x3c2a_3600, 0x3c2b_3700));
        assert!(share_space(0x0a00_0000, 0x0a00_0000));
        assert!(
            !share_space(0x3c2a_3600, 0x3d2a_3600),
            "the DLC's overworld"
        );
        assert!(!share_space(0x1f00_0000, 0x1f01_0000), "another cave");
        assert!(!share_space(0x0a00_0000, 0x0a01_0000));
    }

    #[test]
    fn overworld_tiles_share_one_space() {
        let a = super::absolute([10., 5., 20.], 0x3c2a_3600);
        assert_eq!(a, [10. + 256. * 42., 5., 20. + 256. * 54.]);
        // Stormveil keeps its own coordinates.
        assert_eq!(super::absolute([10., 5., 20.], 0x0a00_0000), [10., 5., 20.]);
    }
}
