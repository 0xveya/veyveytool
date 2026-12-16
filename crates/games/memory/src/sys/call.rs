//! Integer arguments used by the practice commands.
use super::{ASM32, ASM64};
use crate::{
    address::{Address, POINTER, Pointer},
    attached,
};
use anyhow::{Result, ensure};

pub enum Arg {
    Ptr(Pointer),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    I32(i32),
}

impl Arg {
    fn value(&self) -> u64 {
        match *self {
            Self::Ptr(p) => p.address,
            Self::U8(v) => v.into(),
            Self::U16(v) => v.into(),
            Self::U32(v) => v.into(),
            Self::U64(v) => v,
            Self::I32(v) => v as u32 as u64,
        }
    }
}

pub enum Convention {
    Cdecl,
    Fastcall,
    Thiscall,
}

pub fn practice_call(function: impl Address, args: &[Arg], abi: Convention) -> Result<Vec<u8>> {
    function.validate_game()?;
    ensure!(args.len() <= 4, "Expected at most four practice arguments");
    let mut values = [0; 4];
    for (out, arg) in values.iter_mut().zip(args) {
        *out = arg.value();
    }
    let mut call = if attached::is_32() {
        let template = match (abi, args.len()) {
            (Convention::Cdecl, 0) => "trigger_ng",
            (Convention::Fastcall, 2) => "give_souls",
            (Convention::Thiscall, 2) => "method2",
            (Convention::Thiscall, 3) => "method3",
            _ => anyhow::bail!("Unsupported vanilla DS2 call"),
        };
        ASM32.get_function(template)
    } else {
        ASM64.get_function("practice")
    };
    call.patch::<POINTER>("function", function.u64_address());
    let count = if attached::is_32() { args.len() } else { 4 };
    for (name, value) in ["arg0", "arg1", "arg2", "arg3"]
        .into_iter()
        .zip(values)
        .take(count)
    {
        call.patch::<POINTER>(name, value);
    }
    Ok(call.bytes)
}

pub fn overlay_loader(import: impl Address, path: impl Address, bytes: &[u8]) -> Result<Vec<u8>> {
    ensure!(!attached::is_32(), "The overlay needs a 64-bit game");
    ensure!(
        bytes.len() <= 0x208,
        "Overlay path exceeds 260 UTF-16 units"
    );
    super::write_bytes(path, bytes)?;
    let mut load = ASM64.get_function("load_library");
    load.patch::<POINTER>("path_loc", path.u64_address());
    load.patch::<POINTER>("load_library_w_loc", import.u64_address());
    Ok(load.bytes)
}
