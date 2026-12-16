//! Typed game commands for frontends and user-defined shortcuts.
pub mod camera;

pub use veyveytool_bb as bloodborne;
pub use veyveytool_ds1 as darksouls1;
pub use veyveytool_ds2 as darksouls2;
pub use veyveytool_ds3 as darksouls3;
pub use veyveytool_er as eldenring;
pub use {
    veyveytool_game::{
        command::{Command, OptCmd, ValCmd},
        command_registry::{CommandAction, CommandRegistration, CommandRegistry},
    },
    veyveytool_memory::{attached, game_version::Game},
};

/// Games available to the command catalog.
pub const GAMES: [Game; 5] = [
    Game::DarkSouls1,
    Game::DarkSouls2,
    Game::DarkSouls3,
    Game::Bloodborne,
    Game::EldenRing,
];

/// Returns the registered commands for a game, including while detached.
///
/// Store the game and the registration name when saving a shortcut.
/// Run commands only after attaching to and initializing that game.
///
/// ```
/// use veyveytool_games::{Command, GAMES, commands};
///
/// for game in GAMES {
///     let registry = commands(game);
///     assert!(matches!(registry.get_command("no-death"), Some(Command::Toggle(_))));
///     assert!(registry.get_command("unknown-command").is_none());
/// }
/// ```
pub fn commands(game: Game) -> &'static CommandRegistry {
    match game {
        Game::DarkSouls1 => &darksouls1::COMMAND_REGISTER,
        Game::DarkSouls2 => &darksouls2::COMMAND_REGISTER,
        Game::DarkSouls3 => &darksouls3::COMMAND_REGISTER,
        Game::Bloodborne => &bloodborne::COMMAND_REGISTER,
        Game::EldenRing => &eldenring::COMMAND_REGISTER,
    }
}
