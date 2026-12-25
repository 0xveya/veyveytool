pub use crate::repeat_act::{RepeatAct, repeat_act, repeating_act};
use {
    crate::{
        mem,
        offsets::{self, Offset},
    },
    veyveytool_game::{command::ValueCommand, toggle_command, unit_command, value_command},
    veyveytool_memory::{
        address::{ChainReadExt, Pointer},
        slice_ops::read_from_slice,
        sys::{self, sys_error::SysResult},
    },
};

const TARGET: u64 = 0x2000;
const CODE: u64 = 0x2020;

pub fn pointer() -> anyhow::Result<Pointer> {
    crate::player::pointer()?;
    let cave = mem::read_cave()?;
    let saved = mem::non_null(sys::read_pointer(cave + TARGET))?;
    // Validate against the live character list before following a captured pointer.
    if mem::characters()?.contains(&saved) {
        return Ok(saved);
    }
    anyhow::bail!("saved target is no longer loaded")
}

fn checked() -> SysResult<Pointer> {
    pointer().map_err(
        |_| veyveytool_memory::sys::sys_error::SysError::NullPointer { pointer_type: None },
    )
}

toggle_command!(SaveTargetHook {
    is: { Ok(sys::read::<u8>(Offset::LockedTarget.get()?)? == 0xe9) }
    set(state): {
        mem::with_cave(|cave| {
            let hook = Offset::LockedTarget.get()?;
            let code = cave + CODE;
            let original = [0x48, 0x8b, 0xd7, 0x48, 0x8b, 0xcb];
            let active = sys::read::<u8>(hook)? == 0xe9;
            let mut bytes = include!("resources/LockedTarget.rs").to_vec();
            mem::relocate(&mut bytes, code, &[
                (8, 12, Offset::WorldChrMan.get()?),
                (24, 28, cave + TARGET),
                (34, 38, hook + 6u64),
            ])?;
            if state && !active { sys::write(cave + TARGET, 0u64)?; }
            mem::set_hook(code, hook, &original, &bytes, state)?;
            if !state { sys::write(cave + TARGET, 0u64)?; }
            Ok(())
        })
    }
});

macro_rules! target_value {
    ($name:ident, $t:tt, $offset:expr) => {
        value_command!($name, $t {
            get: { checked().add_offset($offset).read() }
            set(val): { Ok(sys::write(pointer()? + $offset, val)?) }
        });
    };
}

target_value!(TargetHp, u32, offsets::high(0x3e8));
target_value!(TargetMaxHp, u32, offsets::high(0x3ec));
target_value!(TargetPoise, f32, offsets::low(0x250));
target_value!(TargetPoiseTimer, f32, offsets::low(0x25c));
target_value!(TargetPoison, u32, offsets::high(0x418));
target_value!(TargetToxic, u32, offsets::high(0x41c));
target_value!(TargetBleed, u32, offsets::high(0x420));

value_command!(TargetSpeed, f32 {
    get: { checked().read_ptr(offsets::low(0x68)).read_ptr(0x18).add_offset(0xa8).read() }
    set(val): {
        anyhow::ensure!(val.is_finite() && val >= 0.0, "target speed must be finite and nonnegative");
        Ok(Ok(pointer()?).read_ptr(offsets::low(0x68)).read_ptr(0x18).add_offset(0xa8).write(val)?)
    }
});

macro_rules! target_flag {
    ($name:ident, $offset:expr, $mask:expr) => {
        toggle_command!($name {
            is: { checked().add_offset($offset).is_bit_set($mask) }
            set(state): { Ok(sys::set_bit(pointer()? + $offset, $mask, state)?) }
        });
    };
}
target_flag!(TargetNoDamage, offsets::high(0x524), 1 << 6);
target_flag!(TargetNoDeath, offsets::high(0x524), 1 << 5);
target_flag!(TargetNoHit, offsets::high(0x524), 1 << 7);
target_flag!(TargetDisableAi, offsets::high(0x525), 1 << 7);

unit_command!(TargetHeal { TargetHp.set(TargetMaxHp.get()?) });
unit_command!(TargetKill { TargetHp.set(0) });

veyveytool_game::value_command_set!(RepeatAction, u32 (cli_name = "target-repeat-action") {
    set(val): { repeat_act((val != 0).then_some(val)) }
});

#[derive(Debug, Clone, Copy)]
pub struct Resistance {
    pub current: f32,
    pub max: f32,
    pub immune: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Resistances {
    pub poise: Resistance,
    pub poise_timer: f32,
    pub poison: Resistance,
    pub toxic: Resistance,
    pub bleed: Resistance,
}

/// Whether an enemy can't be poisoned, made to bleed or poisoned by toxic. Its
/// effect is numbered 9PBTC, with a 1 for everything that works on it.
fn immunities(effect: u32) -> [bool; 3] {
    [1000, 100, 10]
        .map(|digit| (90000..=91111).contains(&effect) && (effect / digit).is_multiple_of(10))
}

pub fn resistances() -> anyhow::Result<Resistances> {
    let target = pointer()?;
    let param = mem::non_null(Ok(target).read_ptr(offsets::high(0x580)).read_ptr(8))?;
    let immunity = sys::read::<u32>(param + 0x50u64)?;
    let [poison, bleed, toxic] = immunities(immunity);
    let meter = |current, max, immune| -> SysResult<Resistance> {
        Ok(Resistance {
            current: sys::read::<u32>(target + offsets::high(current))? as f32,
            max: sys::read::<u32>(target + offsets::high(max))? as f32,
            immune,
        })
    };
    Ok(Resistances {
        poise: Resistance {
            current: sys::read(target + offsets::low(0x250))?,
            max: sys::read(target + offsets::low(0x254))?,
            immune: false,
        },
        poise_timer: sys::read(target + offsets::low(0x25c))?,
        poison: meter(0x418, 0x428, poison)?,
        toxic: meter(0x41c, 0x42c, toxic)?,
        bleed: meter(0x420, 0x430, bleed)?,
    })
}

/// The number of its model, like 2240 for `c2240`, 0 for a human.
pub fn chr_id() -> anyhow::Result<u32> {
    let parameters = sys::read(pointer()? + offsets::low(0xc8))?;
    Ok(model_of(parameters))
}

/// The model of the character with this row of parameters: the second Bell
/// Gargoyle, 535001, is a c5350. Humans have shorter numbers.
fn model_of(parameters: u32) -> u32 {
    if parameters < 100_000 {
        0
    } else {
        parameters / 100
    }
}

pub fn position() -> anyhow::Result<[f32; 3]> {
    Ok(sys::read(pointer()? + offsets::low(0x2c0))?)
}

/// The angle it faces, as [`crate::camera::player`] gives yours.
pub fn facing() -> anyhow::Result<f32> {
    let controls = mem::non_null(Ok(pointer()?).read_ptr(offsets::low(0x68)));
    let physics = mem::non_null(controls.read_ptr(0x28))?;
    Ok(sys::read(physics + 4u64)?)
}

/// The animation it plays, which DSR-Gadget knows where to find.
pub fn animation() -> anyhow::Result<i32> {
    let controls = mem::non_null(Ok(pointer()?).read_ptr(offsets::low(0x68)));
    let actions = mem::non_null(controls.read_ptr(0x48))?;
    Ok(sys::read(actions + 0x80u64)?)
}

pub fn battle_id() -> anyhow::Result<u32> {
    Ok(Ok(pointer()?)
        .read_ptr(if offsets::old_layout() { 0xa60 } else { 0xad0 })
        .read_ptr(0xc0)
        .add_offset(4)
        .read()?)
}

/// The number of a battle goal's act function, like 3 for `Goal120000_Act03`.
fn act_of(function: &str, battle: u32) -> Option<u32> {
    let (goal, act) = function.split_once("_Act")?;
    // Compared as a whole, or 20000 would have the acts of 120000.
    let digits = goal.rsplit(|c: char| !c.is_ascii_digit()).next()?;
    (digits.parse() == Ok(battle)).then(|| act.parse().ok())?
}

/// Sorted Lua Act labels for the captured target's battle goal.
pub fn available_acts() -> anyhow::Result<Vec<u32>> {
    let id = battle_id()?;
    let lua = mem::non_null(sys::read_pointer(Offset::WorldAiMan.get()?))
        .read_ptr(0x17e8)
        .read_ptr(8)
        .read_ptr(0x28)
        .read_ptr(0x78)?;
    let size = sys::read::<u8>(lua + 0xbu64)?;
    anyhow::ensure!(size <= 20, "invalid Lua global table size");
    let nodes = mem::non_null(sys::read_pointer(lua + 0x20u64))?;
    let mut acts = Vec::new();
    let mut strings = Vec::new();
    mem::each_record(nodes, 1 << size, 40, |node| {
        if read_from_slice::<u32>(node, 0)? == 4 {
            strings.push(mem::ptr(read_from_slice(node, 8)?));
        }
        Ok(())
    })?;
    for string in strings.into_iter().filter(|string| !string.is_null()) {
        let len = sys::read::<u32>(string + 0x10u64)?;
        if len == 0 || len > 200 {
            continue;
        }
        let bytes = mem::read_bytes(string + 0x18u64, len as usize)?;
        if let Ok(name) = std::str::from_utf8(&bytes)
            && let Some(act) = act_of(name, id)
        {
            acts.push(act);
        }
    }
    acts.sort_unstable();
    acts.dedup();
    Ok(acts)
}

#[cfg(test)]
mod tests {
    use super::{act_of, immunities, model_of};

    #[test]
    fn acts_belong_to_exactly_one_battle_goal() {
        assert_eq!(act_of("Goal120000_Act03", 120000), Some(3));
        assert_eq!(act_of("Nata2_224000_Act12", 224000), Some(12));
        assert_eq!(act_of("Goal120000_Act03", 20000), None);
        assert_eq!(act_of("Goal120000_ActRate", 120000), None);
    }

    #[test]
    fn the_parameters_tell_the_model() {
        assert_eq!(model_of(535001), 5350);
        assert_eq!(model_of(224000), 2240);
        assert_eq!(model_of(6540), 0);
    }

    #[test]
    fn a_zero_in_the_effect_is_an_immunity() {
        assert_eq!(immunities(90000), [true; 3]);
        assert_eq!(immunities(91111), [false; 3]);
        assert_eq!(immunities(90011), [true, true, false]);
        assert_eq!(immunities(90101), [true, false, true]);
        assert_eq!(immunities(91001), [false, true, true]);
        assert_eq!(immunities(0), [false; 3]);
    }
}
