pub mod bonfires;
pub mod bosses;
pub mod chr_names;

use {
    assemble::AsmFolder,
    std::{env, sync::LazyLock},
};

static ASM_LIB_BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/bloodborne.bin"));

pub(crate) static ASM: LazyLock<AsmFolder> =
    LazyLock::new(|| bincode::deserialize(ASM_LIB_BYTES).unwrap());

pub fn print_asm_sizes() {
    ASM.print_function_sizes();
}
