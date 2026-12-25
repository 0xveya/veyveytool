use {
    crate::{
        mem,
        offsets::{self, Offset},
    },
    veyveytool_game::{command::ValueCommand, toggle_command, unit_command, value_command},
    veyveytool_memory::{
        address::{ChainReadExt, Pointer},
        sys::{self, call::Arg, sys_error::SysResult},
    },
};

pub fn pointer() -> SysResult<Pointer> {
    mem::non_null(mem::non_null(sys::read_pointer(Offset::WorldChrMan.get()?)).read_ptr(0x68))
}

pub(crate) fn game_data() -> SysResult<Pointer> {
    pointer()?;
    mem::non_null(mem::non_null(sys::read_pointer(Offset::GameDataMan.get()?)).read_ptr(0x10))
}

pub(crate) fn physics() -> SysResult<Pointer> {
    mem::non_null(mem::non_null(pointer().read_ptr(offsets::low(0x68))).read_ptr(0x28))
}

macro_rules! debug_flag {
    ($name:ident, $offset:expr) => {
        toggle_command!($name {
            is: { sys::read::<u8>(Offset::DebugFlags.get()? + $offset as u64).map(|value| value != 0) }
            set(state): { Ok(sys::write(Offset::DebugFlags.get()? + $offset as u64, u8::from(state))?) }
        });
    };
}

debug_flag!(NoDeath, 0);
debug_flag!(OneShot, 1);
debug_flag!(InfiniteArrows, 4);
debug_flag!(InfiniteCasts, 5);
debug_flag!(Hidden, 6);
debug_flag!(Silent, 7);
debug_flag!(AllNoDeath, 8);
debug_flag!(AllNoDamage, 9);
debug_flag!(AllNoHit, 10);
debug_flag!(AllNoAttack, 11);
debug_flag!(AllNoMove, 12);
debug_flag!(DisableAi, 13);

macro_rules! chr_flag {
    ($name:ident, $offset:expr, $mask:expr) => {
        toggle_command!($name {
            is: { pointer().add_offset($offset).is_bit_set($mask) }
            set(state): { Ok(pointer().add_offset($offset).set_bit($mask, state)?) }
        });
    };
}

chr_flag!(NoDamage, offsets::high(0x524), 1 << 6);
chr_flag!(InfiniteStamina, offsets::high(0x525), 1 << 2);
chr_flag!(InfiniteConsumables, offsets::high(0x527), 1);
chr_flag!(InfinitePoise, offsets::low(0x2a6), 1);
chr_flag!(NoGravity, offsets::low(0x2a5), 1 << 5);

macro_rules! chr_value {
    ($name:ident, $offset:expr) => {
        value_command!($name, u32 {
            get: { pointer().add_offset($offset).read() }
            set(val): { Ok(pointer().add_offset($offset).write(val)?) }
        });
    };
}
chr_value!(Hp, offsets::high(0x3e8));
chr_value!(MaxHp, offsets::high(0x3ec));
chr_value!(Stamina, offsets::high(0x3f8));

value_command!(AnimationSpeed, f32 {
    get: { pointer().read_ptr(offsets::low(0x68)).read_ptr(0x18).add_offset(0xa8).read() }
    set(val): {
        anyhow::ensure!(val.is_finite() && val >= 0.0, "animation speed must be finite and nonnegative");
        Ok(pointer().read_ptr(offsets::low(0x68)).read_ptr(0x18).add_offset(0xa8).write(val)?)
    }
});

value_command!(Souls, u32 {
    get: { game_data().add_offset(0x94).read() }
    set(val): {
        anyhow::ensure!(val <= 999_999_999, "souls must be at most 999999999");
        let data = game_data()?;
        let old = sys::read::<u32>(data + 0x94u64)?;
        let total = sys::read::<u32>(data + 0x98u64)?;
        sys::write(data + 0x98u64, total.saturating_add(val.saturating_sub(old)))?;
        Ok(sys::write(data + 0x94u64, val)?)
    }
});

value_command!(Humanity, u32 {
    get: { game_data().add_offset(0x84).read() }
    set(val): {
        anyhow::ensure!(val <= 99, "humanity must be between 0 and 99");
        Ok(game_data().add_offset(0x84).write(val)?)
    }
});

value_command!(NewGame, u32 {
    get: { mem::non_null(sys::read_pointer(Offset::GameDataMan.get()?)).add_offset(0x78).read() }
    set(val): {
        anyhow::ensure!(val <= 99, "new game cycle must be between 0 and 99");
        Ok(mem::non_null(sys::read_pointer(Offset::GameDataMan.get()?)).add_offset(0x78).write(val)?)
    }
});

/// Applies a stat change through the game's level-up routine, recalculating derived stats.
pub fn set_stat(stat: Stat, value: u32) -> anyhow::Result<()> {
    mem::ensure_game()?;
    let offset = stat as u64;
    let index = STAT_OFFSETS
        .iter()
        .position(|candidate| *candidate == offset)
        .ok_or_else(|| anyhow::anyhow!("invalid player stat offset"))?;
    anyhow::ensure!((1..=99).contains(&value), "stats must be between 1 and 99");
    let data = game_data()?;
    let old = sys::read::<u32>(data + offset)?;
    if old == value {
        return Ok(());
    }
    let level = sys::read::<u32>(data + 0x90u64)?;
    let new_level = level
        .checked_add_signed(value as i32 - old as i32)
        .filter(|level| (1..=713).contains(level))
        .ok_or_else(|| anyhow::anyhow!("stat change would put soul level outside 1..713"))?;
    let souls = sys::read::<u32>(data + 0x94u64)?;
    let total = sys::read::<u32>(data + 0x98u64)?;
    let mut stats = [0u32; 9];
    for (slot, offset) in stats.iter_mut().zip(STAT_OFFSETS) {
        *slot = sys::read(data + offset)?;
    }
    stats[index] = value;
    mem::with_cave(|cave| {
        let block = cave + 0x1000u64;
        sys::write(block, [0u8; 0x300])?;
        sys::write(cave + 0x1400u64, stats)?;
        let shift = if offsets::old_layout() { 8 } else { 0 };
        sys::write(block + (0x294 - shift), new_level)?;
        sys::write(block + (0x29c - shift), 0u32)?;
        sys::write(block + (0x2a0 - shift), 9_999_999u32)?;
        sys::write(data + offset, value)?;
        let result = mem::call_with(
            cave,
            Offset::LevelUp.get()?,
            &[Arg::Ptr(block), Arg::Ptr(cave + 0x1400u64)],
        );
        if let Err(error) = &result
            && !sys::may_have_run(error)
        {
            sys::write(data + offset, old)?;
            return result;
        }
        sys::write(data + 0x94u64, souls)?;
        sys::write(
            data + 0x98u64,
            total.saturating_add(level_cost(level, new_level)),
        )?;
        result
    })
}

const STAT_OFFSETS: [u64; 9] = [0x40, 0x48, 0x50, 0x58, 0x60, 0x88, 0x68, 0x70, 0x84];

fn level_cost(from: u32, to: u32) -> u32 {
    const LOW: [u32; 12] = [0, 0, 673, 690, 707, 724, 741, 758, 775, 793, 811, 829];
    (from + 1..=to)
        .map(|level| {
            if level <= 11 {
                LOW[level as usize]
            } else {
                let level = level as f64;
                (0.02 * level.powi(3) + 3.06 * level.powi(2) + 105.6 * level - 895.0).round() as u32
            }
        })
        .sum()
}

#[repr(u64)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stat {
    Vitality = 0x40,
    Attunement = 0x48,
    Endurance = 0x50,
    Strength = 0x58,
    Dexterity = 0x60,
    Resistance = 0x88,
    Intelligence = 0x68,
    Faith = 0x70,
}

macro_rules! stat {
    ($name:ident, $offset:expr) => {
        value_command!($name, u32 {
            get: { game_data().add_offset($offset as u64).read() }
            set(val): { set_stat($offset, val) }
        });
    };
}
stat!(Vitality, Stat::Vitality);
stat!(Attunement, Stat::Attunement);
stat!(Endurance, Stat::Endurance);
stat!(Strength, Stat::Strength);
stat!(Dexterity, Stat::Dexterity);
stat!(Resistance, Stat::Resistance);
stat!(Intelligence, Stat::Intelligence);
stat!(Faith, Stat::Faith);

unit_command!(Heal { Hp.set(MaxHp.get()?) });
unit_command!(Die { Hp.set(0) });
unit_command!(Rtsr { Hp.set(MaxHp.get()?.saturating_mul(20).saturating_div(100).saturating_sub(1)) });
unit_command!(GiveSouls { Souls.set(Souls.get()?.saturating_add(10_000).min(999_999_999)) });
unit_command!(RestoreCasts {
    let data = mem::non_null(game_data().read_ptr(0x418))?;
    mem::call(Offset::RestoreCasts.get()?, &[Arg::Ptr(data)])
});

pub fn soul_level() -> SysResult<u32> {
    game_data().add_offset(0x90).read()
}

#[repr(u64)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeaponSlot {
    LeftHand1 = 0x324,
    RightHand1 = 0x328,
    LeftHand2 = 0x32c,
    RightHand2 = 0x330,
}

/// The id of the weapon in a slot, bare hands included.
pub fn equipped(slot: WeaponSlot) -> SysResult<u32> {
    game_data().add_offset(slot as u64).read()
}

/// Sets the selected equipped inventory entry's durability to zero.
pub fn break_weapon(slot: WeaponSlot) -> anyhow::Result<()> {
    let data = game_data()?;
    let weapon = sys::read::<u32>(data + slot as u64)?;
    anyhow::ensure!(weapon != u32::MAX, "weapon slot is empty");
    let equip = mem::non_null(sys::read_pointer(data + 0x430u64))?;
    mem::with_cave(|cave| {
        // Resolve the inventory index with the game's lookup, then validate it before writing.
        let mut code = vec![0x48, 0x83, 0xec, 0x28, 0x48, 0xb9];
        code.extend_from_slice(&equip.address.to_le_bytes());
        code.extend_from_slice(&[0x31, 0xd2, 0x41, 0xb8]);
        code.extend_from_slice(&weapon.to_le_bytes());
        code.extend_from_slice(&[0x48, 0xb8]);
        code.extend_from_slice(&Offset::InventoryIndex.get()?.address.to_le_bytes());
        code.extend_from_slice(&[0xff, 0xd0, 0x48, 0xa3]);
        code.extend_from_slice(&(cave + 0x1590u64).address.to_le_bytes());
        code.extend_from_slice(&[0x48, 0x83, 0xc4, 0x28, 0xc3]);
        mem::run_code(cave, &code)?;
        let index = sys::read::<i32>(cave + 0x1590u64)?;
        anyhow::ensure!(
            (0..4096).contains(&index),
            "equipped weapon is absent from inventory"
        );
        let entries = mem::non_null(sys::read_pointer(equip + 0x158u64))?;
        Ok(sys::write(entries + index as u64 * 0x1c + 0x14u64, 0u32)?)
    })
}

unit_command!(BreakRightHand1 { break_weapon(WeaponSlot::RightHand1) });
unit_command!(BreakRightHand2 { break_weapon(WeaponSlot::RightHand2) });
unit_command!(BreakLeftHand1 { break_weapon(WeaponSlot::LeftHand1) });
unit_command!(BreakLeftHand2 { break_weapon(WeaponSlot::LeftHand2) });
