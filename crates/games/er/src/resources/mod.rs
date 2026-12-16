pub mod aow;
pub mod bosses;
pub mod chr_names;
pub(crate) mod entity_ids;
pub mod graces;
pub mod items;
pub(crate) mod scan_patterns;
pub mod talk_commands;

use {
    veyveytool_memory::asm::AsmFolder,
    std::{env, sync::LazyLock},
};


pub(crate) static ASM: AsmFolder =
    veyveytool_game_macros::asm_folder!("src/resources/asm");
