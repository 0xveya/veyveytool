//! Incomplete shadPS4 support. Practice commands only.
pub mod attach;
pub mod chr_ins;
pub mod event;
mod game_state;
// pub mod item;
mod obj_refs;
mod offsets;
pub mod player;
mod pointer_cache;
pub mod resources;
pub mod target;
pub mod travel;
pub mod utility;
// pub mod utils;

use {
    crate::{
        game_state::GAME_STATE,
        obj_refs::{PLAYER, TARGET},
        offsets::code_cave::{event_cave, hook_cave, misc_cave},
        pointer_cache::pointer_cache,
    },
    veyveytool_game::command_registry::{CommandRegistration, CommandRegistry},
    std::sync::atomic::Ordering,
};
// use crate::{game_state::GAME_STATE, obj_refs::{PLAYER, TARGET}, pointer_cache::pointer_cache};
pub use {
    attach::attach,
    pointer_cache::{global_pointers, load_all_pointers, player_pointers, target_pointers},
};

pub fn cave_pointers() -> Vec<(String, u64)> {
    let mut pointers = Vec::new();
    pointers.extend(misc_cave::pointers());
    pointers.extend(hook_cave::pointers());
    pointers.extend(event_cave::pointers());
    pointers
}

mod mem {
    use {
        crate::{
            offsets::{
                code_cave::{hook_cave::HookCaveAddr, misc_cave::CaveAddr},
                module_offsets::Hook,
            },
            resources::ASM,
        },
        anyhow::bail,
        std::{
            thread,
            time::{Duration, Instant},
        },
        veyveytool_memory::{
            address::POINTER,
            attached,
            game_version::Game,
            sys::{
                install_hook_and_patch_return_offset, read,
                sys_error::{SysError, SysResult},
                write, write_bytes,
            },
        },
    };
    pub(crate) fn ensure_game() -> SysResult {
        match attached::game() {
            Ok(Game::Bloodborne) => Ok(()),
            _ => Err(SysError::InvalidGame {
                expected: Game::Bloodborne,
            }),
        }
    }

    pub fn crate_game() -> Game {
        Game::Bloodborne
    }

    pub fn run_custom_function(fun: veyveytool_memory::asm::AsmFunction) -> anyhow::Result<()> {
        write::<u8>(CaveAddr::CustomFunctionCompletionFlag, 0x0)?;
        write_bytes(CaveAddr::CustomFunction, &fun.bytes)?;

        let mut hook = ASM.get_function("trampoline");
        hook.patch::<POINTER>("fn_custom", CaveAddr::CustomFunction);
        hook.patch::<POINTER>(
            "completion_flag_loc",
            CaveAddr::CustomFunctionCompletionFlag,
        );
        hook.patch::<POINTER>("hook_loc", Hook::Trampoline);
        install_hook_and_patch_return_offset(hook, HookCaveAddr::Trampoline, Hook::Trampoline, 5)?;

        let start = Instant::now();
        let timeout = Duration::from_millis(100);
        loop {
            if read::<u8>(CaveAddr::CustomFunctionCompletionFlag)? == 0x0 {
                return Ok(());
            }
            if start.elapsed() > timeout {
                bail!("Custom function did not complete after {:?}", timeout)
            }
            thread::sleep(Duration::from_micros(200))
        }
    }
}

#[linkme::distributed_slice]
static BLOODBORNE_COMMANDS: [CommandRegistration];
pub const COMMAND_REGISTER: CommandRegistry = CommandRegistry::new(&BLOODBORNE_COMMANDS);

#[macro_export]
macro_rules! link_command {
    ($struct_path:expr, $struct_name:ident $(, $cli_name:expr)?) => {
        veyveytool_game::link_command!(BLOODBORNE_COMMANDS, $struct_path, $struct_name $(, $cli_name)?);
    };
}

pub fn init() {
    GAME_STATE.init();
    let _ = target::install_target_hook();
}

pub fn reset() {
    pointer_cache().clear_pointers();
    PLAYER.update();
}

pub fn update() {
    GAME_STATE.update();
    TARGET.update();
    player::player_game_data().read();
}

pub fn is_player_loaded() -> bool {
    GAME_STATE.loaded.load(Ordering::Relaxed)
}
