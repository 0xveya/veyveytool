pub mod bonfires;
pub mod bosses;
pub mod chr_names;

use {
    veyveytool_memory::asm::AsmFolder,
    std::{env, sync::LazyLock},
};


pub(crate) static ASM: AsmFolder =
    veyveytool_game_macros::asm_folder!("src/resources/asm");

