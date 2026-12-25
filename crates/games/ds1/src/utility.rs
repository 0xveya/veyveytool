use {
    crate::{mem, offsets::Offset},
    veyveytool_game::{toggle_command, unit_command, value_command},
    veyveytool_memory::{
        address::{ChainReadExt, Pointer},
        aob_scanner::{
            cached_scan,
            pattern::{AddressingMode, AobScan},
        },
        game_version::Game,
        sys::{
            self,
            sys_error::{SysError, SysResult},
        },
    },
};

pub(crate) fn menu() -> SysResult<Pointer> {
    mem::non_null(sys::read_pointer(Offset::MenuMan.get()?))
}

unit_command!(Quitout { Ok(menu().add_offset(0x24c).write(1u32)?) });
unit_command!(BottomlessBox { Ok(menu().add_offset(0x98).write(1u32)?) });
unit_command!(BonfireMenu { Ok(menu().add_offset(0xc0).write(2u32)?) });
unit_command!(LevelUpMenu { Ok(menu().add_offset(0x8c).write(1u32)?) });
unit_command!(FeedMenu { Ok(menu().add_offset(0x130).write(1u32)?) });

toggle_command!(DeathCam {
    is: { mem::non_null(sys::read_pointer(Offset::WorldChrMan.get()?)).add_offset(0x70).read::<u8>().map(|value| value != 0) }
    set(state): { Ok(mem::non_null(sys::read_pointer(Offset::WorldChrMan.get()?)).add_offset(0x70).write(u8::from(state))?) }
});

toggle_command!(InfiniteDurability {
    is: { Ok(sys::read::<u8>(Offset::InfiniteDurability.get()? + 1u64)? == 0x89) }
    set(state): {
        let address = Offset::InfiniteDurability.get()? + 1u64;
        let old = sys::read::<u8>(address)?;
        anyhow::ensure!(old == 0x88 || old == 0x89, "unexpected durability instruction");
        Ok(sys::write(address, if state { 0x89u8 } else { 0x88u8 })?)
    }
});

toggle_command!(NoRoll {
    is: { Ok(sys::read::<u8>(Offset::NoRoll.get()? + 6u64)? == 0) }
    set(state): {
        let addresses = [Offset::NoRoll.get()? + 6u64, Offset::NoRoll.get()? + 13u64, Offset::NoBackstep.get()? + 6u64, Offset::NoBackstep.get()? + 13u64];
        for address in addresses { anyhow::ensure!(sys::read::<u8>(address)? <= 1, "unexpected roll instruction"); }
        for address in addresses { sys::write(address, u8::from(!state))?; }
        Ok(())
    }
});

fn bkh_lot() -> SysResult<Pointer> {
    mem::non_null(sys::read_pointer(Offset::SoloParamMan.get()?))
        .read_ptr(0x570)
        .read_ptr(0x38)
        .add_offset(0x32c30)
}

toggle_command!(GuaranteedBkhDrop {
    is: { Ok(bkh_lot().add_offset(0x42).read::<u8>()? == 100) }
    set(state): {
        let lot = bkh_lot()?;
        sys::write(lot + 0x40u64, if state { 0u8 } else { 75u8 })?;
        sys::write(lot + 0x42u64, if state { 100u8 } else { 20u8 })?;
        sys::write(lot + 0x44u64, if state { 0u8 } else { 5u8 })?;
        set_bkh_indicator(state)
    }
});

pub(crate) fn render() -> SysResult<Pointer> {
    mem::non_null(mem::non_null(sys::read_pointer(Offset::FieldArea.get()?)).read_ptr(0x28))
}

toggle_command!(FilterOverride {
    is: { render().add_offset(0x34d).read::<u8>().map(|value| value != 0) }
    set(state): { Ok(render().add_offset(0x34d).write(u8::from(state))?) }
});

value_command!(Brightness, f32 {
    get: { render().add_offset(0x350).read() }
    set(val): {
        anyhow::ensure!(val.is_finite() && val >= 0.0, "brightness must be finite and nonnegative");
        Ok(render().add_offset(0x350).write([val; 3])?)
    }
});

value_command!(GameSpeed, f32 {
    get: {
        crate::camera::game_speed().map_err(|error| {
            let unsupported = SysError::UnsupportedFeature { feature: "Game speed" };
            error.downcast().unwrap_or(unsupported)
        })
    }
    set(val): { crate::camera::set_game_speed(val) }
});

toggle_command!(StopFourKings {
    is: { Ok(sys::read::<u8>(Offset::FourKingsGenerator.get()?)? == 0xe9) }
    set(state): {
        mem::with_cave(|cave| {
            let hook = Offset::FourKingsGenerator.get()?;
            let code = cave + 0x2100u64;
            let original = [0x48, 0x89, 0x6c, 0x24, 0x10];
            let mut bytes = include!("resources/DisableFourKingsGenerator.rs").to_vec();
            mem::relocate(&mut bytes, code, &[(0x17, 0x1b, hook + 5u64)])?;
            mem::set_hook(code, hook, &original, &bytes, state)?;
            Ok(())
        })?;
        if crate::travel::position()?.block == 0x10000000 {
            let mut region = vec![0u8; 4];
            region.extend_from_slice(&1603300i32.to_le_bytes());
            if crate::script::emevd(11, 2, &region)? == Some(true) {
                let mut args = 1603000i32.to_le_bytes().to_vec();
                args.push(u8::from(!state));
                crate::script::emevd(2003, 3, &args)?;
            }
        }
        Ok(())
    }
});

toggle_command!(FastQuitout {
    is: { sys::read::<u8>(Offset::Quitout.get()?).map(|value| value != 0) }
    set(state): {
        let address = Offset::Quitout.get()?;
        anyhow::ensure!(sys::read::<u8>(address)? <= 1, "unexpected fast quitout instruction");
        Ok(sys::write(address, u8::from(state))?)
    }
});

toggle_command!(WarpHomePose {
    is: { sys::read::<u8>(Offset::WarpHomePose.get()?).map(|value| value == 0xe9) }
    set(state): {
        mem::with_cave(|cave| {
            let code = cave + 0x2700u64;
            let hook = Offset::WarpHomePose.get()?;
            let mut bytes = include!("resources/WarpHomePose.rs").to_vec();
            bytes[7..15].copy_from_slice(&Offset::EnemyVtable.get()?.address.to_le_bytes());
            mem::relocate(&mut bytes, code, &[(0x49,0x4d,hook+6u64)])?;
            mem::set_hook(code,hook,&[0xff,0x90,0x28,0x06,0,0],&bytes,state)
        })
    }
});

pub fn has_temporal_anti_aliasing() -> SysResult<bool> {
    mem::non_null(sys::read_pointer(Offset::GameDataMan.get()?))
        .read_ptr(0x68)
        .add_offset(0xf0)
        .read::<u32>()
        .map(|mode| mode == 3)
}

/// Applies the visible Tomb of the Giants preset from SilkySouls.
pub fn set_visible_dark_areas(state: bool) -> anyhow::Result<()> {
    use veyveytool_game::command::{ToggleCommand, ValueCommand};
    FilterOverride.set(state)?;
    Brightness.set(if state { 5.0 } else { 1.0 })
}

// SilkySouls marks the BKH practice mode with the Lordvessel icon on Estus.
fn set_bkh_indicator(state: bool) -> anyhow::Result<()> {
    let manager = mem::non_null(sys::read_pointer(Offset::SoloParamMan.get()?))?;
    let table = manager + 3u64 * 0x48;
    anyhow::ensure!(
        sys::read::<u32>(table + 0x10u64)? > 0,
        "goods parameter table is not loaded"
    );
    let entry = mem::non_null(sys::read_pointer(table + 0x18u64))?;
    let header = mem::non_null(sys::read_pointer(entry + 0x38u64))?;
    anyhow::ensure!(
        sys::read::<u16>(header + 0xau64)? > 32,
        "goods parameter row is absent"
    );
    let row = header + sys::read::<u32>(header + 0x34u64 + 32u64 * 12)? as u64;
    mem::with_cave(|cave| {
        let saved = cave + 0x24e0u64;
        if sys::read::<u32>(saved + 4u64)? == 0 {
            sys::write(saved, sys::read::<u32>(row + 0x2cu64)?)?;
            sys::write(saved + 4u64, 1u32)?;
        }
        Ok(sys::write(
            row + 0x2cu64,
            if state {
                2085u32
            } else {
                sys::read::<u32>(saved)?
            },
        )?)
    })
}

/// Where the game compares the first of the bytes that say what it shows.
static SHOWN: AobScan = AobScan {
    name: "Hiding things",
    pattern: "80 3D ?? ?? ?? ?? 00 BE 00 00 00 80",
    scan_origin: 0,
    offset: 2,
    scan_mode: AddressingMode::Relative {
        bytes_to_next_instr: 5,
    },
};

/// What the game shows, in the order it keeps it.
#[derive(Clone, Copy)]
enum Shown {
    Map,
    Objects,
    Characters,
    Effects,
}

impl Shown {
    fn pointer(self) -> SysResult<Pointer> {
        mem::ensure_game()?;
        let feature = SHOWN.name;
        let first = cached_scan(&SHOWN).map_err(|_| SysError::UnsupportedFeature { feature })?;
        Ok(Pointer::new(first + self as u64, Some(Game::DarkSouls1)))
    }
}

macro_rules! hide_command {
    ($name:ident, $what:path) => {
        toggle_command!($name {
            is: { sys::read::<u8>($what.pointer()?).map(|shown| shown == 0) }
            set(state): { Ok(sys::write($what.pointer()?, u8::from(!state))?) }
        });
    };
}
hide_command!(HideMap, Shown::Map);
hide_command!(HideObjects, Shown::Objects);
hide_command!(HideCharacters, Shown::Characters);
hide_command!(HideEffects, Shown::Effects);
