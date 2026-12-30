//! Typed game commands for frontends and user-defined shortcuts.
pub mod camera;

pub use veyveytool_bb as bloodborne;
pub use veyveytool_ds1 as darksouls1;
pub use veyveytool_ds2 as darksouls2;
pub use veyveytool_ds3 as darksouls3;
pub use veyveytool_er as eldenring;
use veyveytool_memory::sys::sys_error::SysResult;
pub use {
    veyveytool_game::{
        command::{Command, OptCmd, ValCmd},
        command_registry::{CommandAction, CommandRegistration, CommandRegistry},
        hits::{Counts, HitCounter},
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
    /// Counts hits on the player, in the games where that can be done.
    pub hits: Option<&'static HitCounter>,
    /// The loaded character's play time in milliseconds, in the games where
    /// it's known.
    pub play_time: Option<fn() -> SysResult<u32>>,
}

macro_rules! lifecycle {
    ($game:ident, $hits:expr, $play_time:expr) => {
        Lifecycle {
            init: $game::init,
            reset: $game::reset,
            update: $game::update,
            is_player_loaded: $game::is_player_loaded,
            commands: &$game::COMMAND_REGISTER,
            hits: $hits,
            play_time: $play_time,
        }
    };
}

static LIFECYCLES: [Lifecycle; 5] = [
    lifecycle!(
        darksouls1,
        Some(&darksouls1::hits::HITS),
        Some(darksouls1::state::play_time)
    ),
    lifecycle!(darksouls2, Some(&darksouls2::hits::HITS), None),
    lifecycle!(
        darksouls3,
        Some(&darksouls3::hits::HITS),
        Some(darksouls3::utility::play_time)
    ),
    lifecycle!(bloodborne, None, None),
    lifecycle!(
        eldenring,
        Some(&eldenring::hits::HITS),
        Some(eldenring::utility::play_time)
    ),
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

/// Options controlling game-side attach work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AttachOptions {
    /// Override whether intro/title logos should be skipped on attach:
    /// `Some(true)` forces early skip, `Some(false)` leaves logos untouched,
    /// `None` keeps each game's existing attach behavior.
    pub skip_logos: Option<bool>,
}

/// Non-blocking single attempt to apply the game's intro-logo skip patch right
/// after process discovery, before full boot hooks are installed.
pub fn try_skip_logos_early(game: Game) -> bool {
    match game {
        Game::DarkSouls1 => darksouls1::utility::try_disable_logos_early(),
        Game::DarkSouls2 => darksouls2::try_skip_logos_early(),
        Game::DarkSouls3 => darksouls3::try_skip_logos_early(),
        Game::EldenRing => eldenring::try_skip_logos_early(),
        Game::Bloodborne => false,
    }
}

/// Game-side attach work for the process [`attached`] already points at:
/// resets cached state, waits for the game to boot, installs caves and hooks.
pub async fn attach(game: Game) -> anyhow::Result<()> {
    attach_with_options(game, AttachOptions::default()).await
}

/// Like [`attach`], honoring launch-time [`AttachOptions`].
pub async fn attach_with_options(game: Game, options: AttachOptions) -> anyhow::Result<()> {
    (lifecycle(game).reset)();
    match game {
        Game::DarkSouls1 => darksouls1::attach_with_options(options.skip_logos).await,
        Game::DarkSouls2 => darksouls2::attach_with_options(options.skip_logos).await,
        Game::DarkSouls3 => darksouls3::attach_with_options(options.skip_logos).await,
        Game::Bloodborne => bloodborne::attach().await,
        Game::EldenRing => eldenring::attach_with_options(options.skip_logos).await,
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
