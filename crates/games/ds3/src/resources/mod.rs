pub mod bonfires;
pub mod bosses;
pub(crate) mod chr_names;
pub mod items;
pub(crate) mod scan_patterns;
pub mod talk_commands;

use {
    veyveytool_memory::asm::AsmFolder,
    std::{env, sync::LazyLock},
};


pub(crate) static ASM: AsmFolder =
    veyveytool_game_macros::asm_folder!("src/resources/asm");
