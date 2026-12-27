//! Incomplete shadPS4 support. Practice commands only.
pub mod attach;
pub mod chr_ins;
pub mod event;
mod game_state;
mod obj_refs;
mod offsets;
pub mod phases;
pub mod player;
mod pointer_cache;
pub mod resources;
pub mod target;
#[cfg(test)]
mod tests;
pub mod travel;
pub mod utility;

pub use attach::attach;
use {
    crate::{
        game_state::GAME_STATE,
        obj_refs::{PLAYER, TARGET},
        pointer_cache::pointer_cache,
    },
    std::sync::atomic::Ordering,
    veyveytool_game::command_registry::{CommandRegistration, CommandRegistry},
};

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

    /// Event and warp calls follow objects that exist only in the world.
    pub fn player_loaded_check() -> anyhow::Result<()> {
        ensure_game()?;
        anyhow::ensure!(crate::is_player_loaded(), "Player not loaded");
        Ok(())
    }

    pub fn crate_game() -> Game {
        Game::Bloodborne
    }

    /// What the trampoline writes to the completion flag.
    const RUNNING: u8 = 2;
    const DONE: u8 = 1;

    /// Fails while the game runs a call nobody waits for any more. Its code
    /// and arguments must stay as they are.
    pub fn ensure_no_late_call() -> SysResult {
        if read::<u8>(CaveAddr::CustomFunctionCompletionFlag)? == RUNNING {
            return Err(SysError::RemoteCallRunning);
        }
        Ok(())
    }

    /// What the trampoline's hook replaces, and puts back once it ran.
    const TRAMPOLINE_ORIGINAL: [u8; 5] = [0x48, 0x89, 0xe5, 0x41, 0x57];

    pub fn run_custom_function(fun: veyveytool_memory::asm::AsmFunction) -> anyhow::Result<()> {
        ensure_no_late_call()?;
        write::<u8>(CaveAddr::CustomFunctionCompletionFlag, 0x0)?;
        write_bytes(CaveAddr::CustomFunction, &fun.bytes)?;

        let mut hook = ASM.get_function("trampoline");
        hook.patch::<POINTER>(
            "completion_flag_loc",
            CaveAddr::CustomFunctionCompletionFlag,
        );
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
            veyveytool_memory::frame::invalidate();
            if read::<u8>(CaveAddr::CustomFunctionCompletionFlag)? == DONE {
                veyveytool_memory::frame::invalidate();
                return Ok(());
            }
            if start.elapsed() > timeout {
                // Not later, when nobody expects it anymore.
                write_bytes(Hook::Trampoline, &TRAMPOLINE_ORIGINAL)?;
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
}

pub fn reset() {
    pointer_cache().clear_pointers();
    PLAYER.update();
}

pub fn update() {
    GAME_STATE.update();
    TARGET.update();
}

pub fn is_player_loaded() -> bool {
    GAME_STATE.loaded.load(Ordering::Relaxed)
}
