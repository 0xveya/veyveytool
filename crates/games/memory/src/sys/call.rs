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
    // A 64-bit call takes the fifth from the stack.
    let mut values = [0; 5];
    ensure!(
        args.len() <= values.len(),
        "Expected at most five arguments"
    );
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
    let count = if attached::is_32() {
        args.len()
    } else {
        values.len()
    };
    for (name, value) in ["arg0", "arg1", "arg2", "arg3", "arg4"]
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
    super::write_args(path, bytes)?;
    let mut load = ASM64.get_function("load_library");
    load.patch::<POINTER>("path_loc", path.u64_address());
    load.patch::<POINTER>("load_library_w_loc", import.u64_address());
    Ok(load.bytes)
}

/// Pushes rbx, rbp, rsi, rdi and r12 to r15.
pub const SAVE_REGISTERS_64: &[u8] = &[
    0x53, 0x55, 0x56, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57,
];
const RESTORE_REGISTERS_64: &[u8] = &[
    0x41, 0x5f, 0x41, 0x5e, 0x41, 0x5d, 0x41, 0x5c, 0x5f, 0x5e, 0x5d, 0x5b, 0xc3,
];
/// The same for ebx, ebp, esi and edi.
const SAVE_REGISTERS_32: &[u8] = &[0x53, 0x55, 0x56, 0x57];
const RESTORE_REGISTERS_32: &[u8] = &[0x5f, 0x5e, 0x5d, 0x5b, 0xc3];

/// Wraps a template that a thread starts with, so that it gives back the
/// registers its caller expects unchanged. Leaves the stack as aligned as it was.
pub fn keep_registers(code: &[u8]) -> Result<Vec<u8>> {
    let (save, restore) = if attached::is_32() {
        (SAVE_REGISTERS_32, RESTORE_REGISTERS_32)
    } else {
        (SAVE_REGISTERS_64, RESTORE_REGISTERS_64)
    };
    let Some((0xc3, code)) = code.split_last() else {
        anyhow::bail!("The code doesn't end by returning");
    };
    Ok([save, code, restore].concat())
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        crate::{
            asm::AsmFolder,
            game_version::{DarkSouls2Version, DarkSouls3Version, GameVersion},
            testing::FakeGame,
        },
    };

    const FUNCTION: u64 = 0x1_4012_3450;

    fn at(code: &[u8], template: &str, asm: &AsmFolder, symbol: &'static str) -> u64 {
        let offset = asm.get_function(template).reloc(symbol) as usize;
        let mut value = [0; 8];
        let width = if std::ptr::eq(asm, &ASM32) { 4 } else { 8 };
        value[..width].copy_from_slice(&code[offset..offset + width]);
        u64::from_le_bytes(value)
    }

    /// Every argument and the function land in their own slots, whatever
    /// order the template lists them in.
    #[test]
    fn templates_stop_at_their_last_instruction() {
        // Object-format section padding must never reach the game.
        for (asm, name) in [(&ASM64, "practice"), (&ASM64, "load_library")] {
            assert_eq!(asm.get_function(name).bytes.last(), Some(&0xc3), "{name}");
        }
        for name in ["trigger_ng", "give_souls", "method2", "method3"] {
            assert_eq!(ASM32.get_function(name).bytes.last(), Some(&0xc3), "{name}");
        }
    }

    #[test]
    fn a_thread_gives_back_the_registers_it_uses() {
        let vanilla = GameVersion::DarkSouls2(DarkSouls2Version::Vanilla1_0_12);
        for (version, alignment) in [
            (
                GameVersion::DarkSouls3(DarkSouls3Version::Version1_15_2),
                16,
            ),
            (vanilla, 16),
        ] {
            FakeGame::new(version).run(|| {
                let width = if attached::is_32() { 4 } else { 8 };
                let kept = keep_registers(&[0x90, 0xc3]).unwrap();
                let at = kept.iter().position(|&byte| byte == 0x90).unwrap();
                // `41` only says that a register from r8 on follows.
                let registers = |code: &[u8]| -> Vec<u8> {
                    let mut high = 0;
                    let mut found = Vec::new();
                    for &byte in code {
                        if byte == 0x41 {
                            high = 8;
                        } else {
                            found.push((byte & 7) + high);
                            high = 0;
                        }
                    }
                    found
                };
                let pushed = registers(&kept[..at]);
                let mut popped = registers(&kept[at + 1..kept.len() - 1]);
                popped.reverse();
                assert_eq!(pushed, popped);
                assert_eq!(pushed.len() * width % alignment, 0);
                assert_eq!(kept.last(), Some(&0xc3));
                assert!(keep_registers(&[0x90]).is_err());
            });
        }
    }

    #[test]
    fn practice_calls_patch_every_slot() {
        let ds3 = FakeGame::new(GameVersion::DarkSouls3(DarkSouls3Version::Version1_15_2));
        ds3.run(|| {
            let args = [Arg::U32(1), Arg::U32(2), Arg::U64(3), Arg::I32(-1)];
            let code = practice_call(FUNCTION, &args, Convention::Cdecl).unwrap();
            assert_eq!(at(&code, "practice", &ASM64, "function"), FUNCTION);
            assert_eq!(at(&code, "practice", &ASM64, "arg0"), 1);
            assert_eq!(at(&code, "practice", &ASM64, "arg3"), 0xffff_ffff);
            assert_eq!(at(&code, "practice", &ASM64, "arg4"), 0, "not a leftover");
            let args = [1, 2, 3, 4, 5].map(Arg::U64);
            let code = practice_call(FUNCTION, &args, Convention::Cdecl).unwrap();
            assert_eq!(at(&code, "practice", &ASM64, "arg4"), 5);
            let args = [0; 6].map(Arg::U64);
            assert!(practice_call(FUNCTION, &args, Convention::Cdecl).is_err());
        });

        let ds2 = FakeGame::new(GameVersion::DarkSouls2(DarkSouls2Version::Vanilla1_0_12));
        ds2.run(|| {
            let function = 0x40_1000u64;
            let cases = [
                ("trigger_ng", Convention::Cdecl, 0),
                ("give_souls", Convention::Fastcall, 2),
                ("method2", Convention::Thiscall, 2),
                ("method3", Convention::Thiscall, 3),
            ];
            for (template, abi, count) in cases {
                let args: Vec<_> = (1..=count).map(Arg::U32).collect();
                let code = practice_call(function, &args, abi).unwrap();
                assert_eq!(
                    at(&code, template, &ASM32, "function"),
                    function,
                    "{template}"
                );
                for (i, symbol) in ["arg0", "arg1", "arg2"]
                    .into_iter()
                    .take(count as usize)
                    .enumerate()
                {
                    assert_eq!(
                        at(&code, template, &ASM32, symbol),
                        i as u64 + 1,
                        "{template}"
                    );
                }
            }
        });
    }
}
