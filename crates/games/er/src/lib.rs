mod ai;
pub mod attach;
pub mod camera;
pub mod chr_ins;
pub mod emevd;
pub mod event;
pub mod game_state;
pub mod item;
mod obj_refs;
mod offsets;
mod phase_transition;
pub mod player;
mod pointer_cache;
pub mod resources;
pub mod target;
pub mod travel;
pub mod utility;
pub mod utils;

use {
    crate::{
        game_state::{GAME_STATE, STATE_FLAGS},
        obj_refs::{PLAYER, TARGET, TORRENT},
        pointer_cache::pointer_cache,
    },
    std::sync::atomic::Ordering,
    veyveytool_game::command_registry::{CommandRegistration, CommandRegistry},
};
pub use {
    attach::attach,
    offsets::code_cave::pointers as cave_pointers,
    pointer_cache::{
        global_pointers, load_all_pointers, player_pointers, target_pointers, torrent_pointers,
    },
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
    STATE_FLAGS.update();
}

pub fn reset() {
    pointer_cache().clear_pointers();
    PLAYER.update();
    TORRENT.update();
    STATE_FLAGS.reset();
}

pub fn update() {
    STATE_FLAGS.update();
    GAME_STATE.update();
    TARGET.update();
    player::player_game_data().read();
}

pub fn is_player_loaded() -> bool {
    GAME_STATE.loaded.load(Ordering::Relaxed)
}

pub fn is_dlc_available() -> bool {
    GAME_STATE.dlc.load(Ordering::Relaxed)
}
