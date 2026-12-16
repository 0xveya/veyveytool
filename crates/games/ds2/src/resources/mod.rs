use {
    veyveytool_memory::asm::{AsmFolder, AsmFunction},
    std::sync::LazyLock,
    veyveytool_memory::attached::is_32,
};

pub mod bonfires;
pub mod bosses;
pub mod chr_names;
pub mod items;
pub mod map_ids;
pub mod menus;
pub mod scholar_patterns;
pub mod vanilla_patterns;


static SCHOLAR_ASM: AsmFolder =
    veyveytool_game_macros::asm_folder!("src/resources/asm_scholar");
static VANILLA_ASM: AsmFolder =
    veyveytool_game_macros::asm_folder!("src/resources/asm_vanilla", x86);

pub fn asm_function(name: &'static str) -> AsmFunction {
    if is_32() {
        VANILLA_ASM.get_function(name)
    } else {
        SCHOLAR_ASM.get_function(name)
    }
}

