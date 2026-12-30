pub mod attach;
pub mod bonfire;
pub mod camera;
pub mod chr_ctrl;
mod code_switch;
pub mod covenant;
mod enemy;
pub mod event;
pub mod game_state;
mod health;
pub mod hits;
pub mod item;
pub mod menu;
mod obj_refs;
mod offsets;
pub mod phases;
mod place;
pub mod player;
mod pointer_cache;
pub mod resources;
mod speffect;
pub mod target;
pub mod travel;
pub mod utility;
pub mod utils;

#[cfg(test)]
mod tests;

pub use attach::{attach, attach_with_options, try_skip_logos_early};
use {
    crate::{
        game_state::{GAME_STATE, STATE_FLAGS},
        obj_refs::{PLAYER, TARGET},
        pointer_cache::pointer_cache,
    },
    std::sync::atomic::Ordering,
    veyveytool_game::command_registry::{CommandRegistration, CommandRegistry},
};

mod mem {
    veyveytool_memory::declare_game_memory!(DarkSouls2);
    veyveytool_memory::declare_practice_calls!(abi);
}

pub use mem::load_overlay;

#[linkme::distributed_slice]
static DARK_SOULS_2_COMMANDS: [CommandRegistration];
pub const COMMAND_REGISTER: CommandRegistry = CommandRegistry::new(&DARK_SOULS_2_COMMANDS);

#[macro_export]
macro_rules! link_command {
    ($struct_path:expr, $struct_name:ident $(, $cli_name:expr)?) => {
        veyveytool_game::link_command!(DARK_SOULS_2_COMMANDS, $struct_path, $struct_name $(, $cli_name)?);
    };
}

pub fn init() {
    GAME_STATE.init();
    // The log starts over with every game.
    *enemy::act_logger() = Default::default();
    // Unread flags count as off until the next update reads them.
    let _ = STATE_FLAGS.update();
}

pub fn reset() {
    pointer_cache().clear_pointers();
    PLAYER.update();
    STATE_FLAGS.reset();
}

pub fn update() {
    GAME_STATE.update();
    let _ = enemy::act_logger().update();
    TARGET.update();
    menu::update();
}

pub fn is_player_loaded() -> bool {
    GAME_STATE.loaded.load(Ordering::Relaxed)
}
