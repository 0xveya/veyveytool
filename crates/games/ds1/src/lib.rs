//! Dark Souls Remastered commands for native frontends and shortcuts.

use std::time::{Duration, Instant};
use veyveytool_game::command_registry::{CommandRegistration, CommandRegistry};

pub mod camera;
pub mod debug_draw;
pub mod effect;
pub mod event;
pub mod hits;
pub mod item;
mod mem;
pub use mem::load_overlay;
pub mod menu;
pub mod noclip;
mod offsets;
pub mod phases;
pub mod player;
pub mod practice;
mod repeat_act;
pub mod resources;
mod script;
pub mod skin;
pub mod state;
pub mod target;
pub mod travel;
pub mod utility;

#[linkme::distributed_slice]
static DARK_SOULS_1_COMMANDS: [CommandRegistration];
pub const COMMAND_REGISTER: CommandRegistry = CommandRegistry::new(&DARK_SOULS_1_COMMANDS);

#[macro_export]
macro_rules! link_command {
    ($struct_path:expr, $struct_name:ident $(, $cli_name:expr)?) => {
        veyveytool_game::link_command!(DARK_SOULS_1_COMMANDS, $struct_path, $struct_name $(, $cli_name)?);
    };
}

/// Initializes lazily; game memory is changed only by commands.
pub fn init() {}

pub fn reset() {
    travel::clear_saved_positions();
}

/// Command reads resolve live memory, so no periodic refresh is required.
pub fn update() {}

pub fn is_player_loaded() -> bool {
    player::pointer().is_ok_and(|pointer| pointer.address != 0)
}

pub async fn attach() -> anyhow::Result<()> {
    attach_with_options(None).await
}

pub async fn attach_with_options(skip_logos: Option<bool>) -> anyhow::Result<()> {
    mem::ensure_game()?;
    init();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !mem::is_started() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    if skip_logos == Some(true) {
        let _ = utility::try_disable_logos_early();
    }
    veyveytool_game::command::ToggleCommand::set(&target::SaveTargetHook, true)?;
    Ok(())
}
