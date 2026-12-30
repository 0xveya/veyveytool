pub mod aow;
pub mod bosses;
pub mod buffs;
pub(crate) mod casts;
pub mod chr_names;
pub(crate) mod entity_ids;
pub mod graces;
pub mod items;
pub mod phases;
pub mod talk_commands;

use veyveytool_memory::asm::AsmFolder;

pub(crate) static ASM: AsmFolder = veyveytool_game_macros::asm_folder!("src/resources/asm");
