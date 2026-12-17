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
    veyveytool_memory::{attached, frame, game_version::Game, sys::remote_reads},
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
    lifecycle(game).commands
}

/// The calls every game crate answers, for code that only holds a [`Game`].
///
/// Order after attaching: [`attach`], then `update` + `is_player_loaded` once
/// per poll (inside a [`frame::scope`]); `reset` drops cached pointers after a
/// restore or a load screen.
pub struct Lifecycle {
    /// Sets up global state without the game-side attach work (hotkey runs).
    pub init: fn(),
    /// Drops resolved pointers and object references.
    pub reset: fn(),
    /// Refreshes loaded state, pointer caches and the player/target refs.
    pub update: fn(),
    pub is_player_loaded: fn() -> bool,
    pub commands: &'static CommandRegistry,
}

macro_rules! lifecycle {
    ($game:ident) => {
        Lifecycle {
            init: $game::init,
            reset: $game::reset,
            update: $game::update,
            is_player_loaded: $game::is_player_loaded,
            commands: &$game::COMMAND_REGISTER,
        }
    };
}

static LIFECYCLES: [Lifecycle; 5] = [
    lifecycle!(darksouls1),
    lifecycle!(darksouls2),
    lifecycle!(darksouls3),
    lifecycle!(bloodborne),
    lifecycle!(eldenring),
];

pub fn lifecycle(game: Game) -> &'static Lifecycle {
    &LIFECYCLES[match game {
        Game::DarkSouls1 => 0,
        Game::DarkSouls2 => 1,
        Game::DarkSouls3 => 2,
        Game::Bloodborne => 3,
        Game::EldenRing => 4,
    }]
}

/// Game-side attach work for the process [`attached`] already points at:
/// resets cached state, waits for the game to boot, installs caves and hooks.
pub async fn attach(game: Game) -> anyhow::Result<()> {
    (lifecycle(game).reset)();
    match game {
        Game::DarkSouls1 => darksouls1::attach().await,
        Game::DarkSouls2 => darksouls2::attach().await,
        Game::DarkSouls3 => darksouls3::attach().await,
        Game::Bloodborne => bloodborne::attach().await,
        Game::EldenRing => eldenring::attach().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_table_matches_games() {
        for (game, expected) in [
            (Game::DarkSouls1, &darksouls1::COMMAND_REGISTER),
            (Game::DarkSouls2, &darksouls2::COMMAND_REGISTER),
            (Game::DarkSouls3, &darksouls3::COMMAND_REGISTER),
            (Game::Bloodborne, &bloodborne::COMMAND_REGISTER),
            (Game::EldenRing, &eldenring::COMMAND_REGISTER),
        ] {
            assert!(std::ptr::eq(commands(game).entries(), expected.entries()));
        }
    }

    /// Two commands with one name would make shortcuts and `agent run`
    /// ambiguous; the registry would silently pick one.
    #[test]
    fn command_names_are_unique_per_game() {
        for game in GAMES {
            let mut names: Vec<_> = commands(game).entries().iter().map(|r| r.name).collect();
            let total = names.len();
            names.sort_unstable();
            names.dedup();
            assert_eq!(
                names.len(),
                total,
                "{game:?} registers a command name twice"
            );
        }
    }
}
