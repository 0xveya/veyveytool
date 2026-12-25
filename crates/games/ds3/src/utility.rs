use {
    crate::{
        offsets::{
            code_cave::CaveAddr,
            module_offsets::{BasePointer, Data, Hook, Patch},
        },
        pointer_cache::ResolvedPtr,
        resources::ASM,
        utils::found,
    },
    veyveytool_game::{
        code_switch::{NumberSwitch, ensure_known},
        toggle_command, unit_command, value_command,
    },
    veyveytool_memory::{
        address::{ChainReadExt, Pointer},
        sys::{install_hook, read, read_pointer, sys_error::SysResult, write, write_bytes},
    },
};

pub(crate) fn disable_logos() -> SysResult {
    let code = ASM.get_function("logo_patch");
    write_bytes(Patch::DisableLogos, &code.bytes)
}

unit_command!(Quitout {
    Ok(ResolvedPtr::MenuMan.get()
        .add_offset(0x250)
        .write::<u8>(0x1)?)
});

toggle_command!(DisableCameraFollow {
    is: {
        read::<u8>(Patch::CameraRotation)
            .map(|val| val ==  0x90)
    }

    set(state): {
        let bytes = match state {
            true => [0x90; 8],
            false => [0x66, 0x0f, 0x7f, 0xa6, 0x40, 0x01, 0x00, 0x00],
        };

        Ok(write::<[u8; 8]>(Patch::CameraRotation, bytes)?)
    }
});

toggle_command!(StutterFix {
    is: { steam_input().read::<u8>().map(|val| val != 0) }
    set(state): { Ok(steam_input().write::<u8>(state as u8)?) }
});

fn steam_input() -> SysResult<Pointer> {
    read_pointer(BasePointer::UserInputManager).add_offset(0x24b)
}

value_command!(ClearCount, u32 {
    get: {
        ResolvedPtr::GameDataMan
            .get()
            .add_offset(0x78)
            .read::<u32>()
    }

    set(val): {
        Ok(ResolvedPtr::GameDataMan
            .get()
            .add_offset(0x78)
            .write::<u32>(val)?)
    }
});

/// The character's play time in milliseconds.
pub fn play_time() -> SysResult<u32> {
    (ResolvedPtr::GameDataMan.get())
        .add_offset(0xa4)
        .read::<u32>()
}

value_command!(GameSpeed, f32 {
    get: {
        read::<f32>(Patch::GameSpeed)
    }

    set(val): {
        anyhow::ensure!(val.is_finite() && val >= 0.0, "The game speed can't be negative");
        Ok(write::<f32>(Patch::GameSpeed, val)?)
    }
});

value_command!(FpsCap, f32 {
    get: {
        let unlocked = ResolvedPtr::SprjFlipperImp
            .get()
            .add_offset(0x358)
            .read::<u8>()
            .map(|val| val != 0)?;

        if !unlocked {
            return Ok(60_f32)
        }

        ResolvedPtr::SprjFlipperImp
            .get()
            .add_offset(0x354)
            .read::<f32>()
    }

    set(val): {
        anyhow::ensure!(val.is_finite() && val > 0.0, "Enter an FPS cap above 0");
        ResolvedPtr::SprjFlipperImp
            .get()
            .add_offset(0x358)
            .write::<u8>(1)?;
        ResolvedPtr::SprjFlipperImp
            .get()
            .add_offset(0x354)
            .write::<f32>(val)?;
        Ok(())
    }
});

toggle_command!(AccessFullShops {
    is: {
        read::<[u8; 2]>(Patch::FullShop)
            .map(|val| val != [0x74, 0x14])
    }

    set(state): {
        let bytes = match state {
            true => [0x90; 2],
            false => [0x74, 0x14],
        };

        Ok(write::<[u8; 2]>(Patch::FullShop, bytes)?)
    }
});

/// Whether a hook of ours is at a place, which starts with `original` else.
pub(crate) fn is_hooked(site: Pointer) -> SysResult<bool> {
    Ok(read::<u8>(site)? == 0xe9)
}

const LOT_CHANCE_ORIGINAL: [u8; 5] = [0x45, 0x0f, 0xb7, 0x41, 0x40];
toggle_command!(GuaranteedDrop {
    is: { is_hooked(found(Hook::ItemLotBase, "Guaranteed drops")?) }

    set(state): {
        let site = found(Hook::ItemLotBase, "Guaranteed drops")?;
        if is_hooked(site)? == state {
            return Ok(());
        }
        if !state {
            return Ok(write_bytes(site, &LOT_CHANCE_ORIGINAL)?);
        }
        ensure_known(site, &[&LOT_CHANCE_ORIGINAL])?;
        let code = ASM.get_function("guaranteed_drop");
        Ok(install_hook(&code.bytes, CaveAddr::GuaranteedDropHook, site, 5)?)
    }
});

const NO_ROLL: NumberSwitch = NumberSwitch {
    opcode: &[0xc6, 0x83],
    at: &[0x6, 0x15],
    original: 1,
    changed: 0,
};
toggle_command!(DisableRoll {
    is: { NO_ROLL.is(found(Patch::NoRoll, "No roll")?) }
    set(state): { NO_ROLL.set(found(Patch::NoRoll, "No roll")?, state) }
});

const WORLD_PAUSED: NumberSwitch = NumberSwitch {
    opcode: &[0x80, 0xbb],
    at: &[6],
    original: 0,
    changed: 1,
};
toggle_command!(FreezeWorld {
    is: { WORLD_PAUSED.is(found(Patch::IsWorldPaused, "Freezing the world")?) }
    set(state): { WORLD_PAUSED.set(found(Patch::IsWorldPaused, "Freezing the world")?, state) }
});

/// What the game shows, in the order it keeps it.
#[derive(Clone, Copy)]
enum Shown {
    Map,
    Objects,
    Characters,
    Effects,
}

fn shown(what: Shown) -> SysResult<Pointer> {
    Ok(found(Data::GroupMask, "Hiding things")? + what as u64)
}

macro_rules! impl_hide_command {
    ($struct_name:ident, $what:path) => {
        toggle_command!($struct_name {
            is: { read::<u8>(shown($what)?).map(|shown| shown == 0) }
            set(state): { Ok(write::<u8>(shown($what)?, u8::from(!state))?) }
        });
    };
}

impl_hide_command!(HideMap, Shown::Map);
impl_hide_command!(HideObjects, Shown::Objects);
impl_hide_command!(HideCharacters, Shown::Characters);
impl_hide_command!(HideEffects, Shown::Effects);
