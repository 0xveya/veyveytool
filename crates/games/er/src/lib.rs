mod ai;
pub mod attach;
pub mod camera;
pub mod casts;
pub mod chr_ins;
pub mod damage;
mod dialogue;
mod effects;
pub mod emevd;
pub mod encounter;
pub mod event;
mod ez_state;
pub mod fight;
pub mod flask;
pub mod game_state;
pub mod hits;
pub mod item;
mod melina;
pub mod motion;
mod obj_refs;
mod offsets;
pub mod phases;
pub mod player;
mod pointer_cache;
pub mod resources;
mod scanned;
pub mod target;
pub mod travel;
pub mod utility;
pub mod utils;

pub use attach::{attach, attach_with_options, try_skip_logos_early};
use {
    crate::{
        game_state::{GAME_STATE, STATE_FLAGS, StateFlag, is_flag},
        obj_refs::{PLAYER, TARGET, TORRENT},
        pointer_cache::pointer_cache,
    },
    std::sync::atomic::Ordering,
    veyveytool_game::command_registry::{CommandRegistration, CommandRegistry},
};

mod mem {
    veyveytool_memory::declare_game_memory!(EldenRing);
    veyveytool_memory::declare_practice_calls!();
}

pub use mem::load_overlay;

#[linkme::distributed_slice]
static ELDEN_RING_COMMANDS: [CommandRegistration];
pub const COMMAND_REGISTER: CommandRegistry = CommandRegistry::new(&ELDEN_RING_COMMANDS);

#[macro_export]
macro_rules! link_command {
    ($struct_path:expr, $struct_name:ident $(, $cli_name:expr)?) => {
        veyveytool_game::link_command!(ELDEN_RING_COMMANDS, $struct_path, $struct_name $(, $cli_name)?);
    };
}

pub fn init() {
    GAME_STATE.init();
    // Unread flags count as off until the next update reads them.
    let _ = STATE_FLAGS.update();
}

pub fn reset() {
    pointer_cache().clear_pointers();
    PLAYER.update();
    TORRENT.update();
    STATE_FLAGS.reset();
    melina::forget();
}

pub fn update() {
    GAME_STATE.update();
    TARGET.update();
    if is_player_loaded() && is_flag(StateFlag::HideMelina) {
        // She may be just going, and the next update looks again.
        let _ = melina::hide();
    }
}

pub fn is_player_loaded() -> bool {
    GAME_STATE.loaded.load(Ordering::Relaxed)
}

pub fn is_dlc_available() -> bool {
    GAME_STATE.dlc.load(Ordering::Relaxed)
}
