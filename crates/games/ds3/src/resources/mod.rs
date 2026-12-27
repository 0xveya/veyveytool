pub mod bonfires;
pub mod bosses;
pub mod items;
pub mod phases;
pub mod talk_commands;

use veyveytool_memory::asm::AsmFolder;

pub(crate) static ASM: AsmFolder = veyveytool_game_macros::asm_folder!("src/resources/asm");
