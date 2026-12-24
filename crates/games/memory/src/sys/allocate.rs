//! Memory of our own in the game, for code that doesn't fit its gaps.
use {
    super::{ASM32, ASM64, read, write},
    crate::{
        address::{Address, POINTER},
        asm::{AsmFunction, DWORD},
        attached,
        pe::PeParser,
    },
    anyhow::{Context, Result, ensure},
};

/// How far below the module code can still jump to all of it.
const REACH: u64 = 0x4000_0000;
/// Windows hands out address space in steps of this.
const STEP: u64 = 0x1_0000;

/// Reserves `size` executable bytes close enough to the game's code to jump
/// there and back. `run` runs code in the game. `result` is a free 8-byte slot
/// in the game that receives the address, and keeps it.
pub fn allocate(
    size: u32,
    result: impl Address,
    run: impl FnOnce(AsmFunction) -> Result<()>,
) -> Result<u64> {
    let base = attached::module_base();
    let import = PeParser::new(attached::path()?)?
        .import("kernel32.dll", "VirtualAlloc")?
        .context("The game doesn't use VirtualAlloc")?;
    let mut code = if attached::is_32() {
        ASM32.get_function("allocate")
    } else {
        let mut code = ASM64.get_function("allocate");
        code.patch::<POINTER>("first_place", base.saturating_sub(STEP));
        code.patch::<POINTER>("last_place", base.saturating_sub(REACH).max(STEP));
        code
    };
    code.patch::<DWORD>("block_size", size);
    code.patch::<POINTER>("virtual_alloc", base + u64::from(import));
    code.patch::<POINTER>("result_place", result.u64_address());
    write::<u64>(result, 0)?;
    run(code)?;
    crate::frame::invalidate();
    let address = read::<u64>(result)?;
    ensure!(address != 0, "The game has no memory left near its code");
    Ok(address)
}
