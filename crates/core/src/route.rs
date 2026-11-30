use clap::ValueEnum;
use gubtool_bindings::Game;

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum GameArg {
    #[value(name = "dark-souls-1", aliases = ["darksouls1", "dark-souls1", "dsr"])]
    DarkSouls1,
    #[value(name = "dark-souls-2", aliases = ["darksouls2", "dark-souls2"])]
    DarkSouls2,
    #[value(name = "dark-souls-3", aliases = ["darksouls3", "dark-souls3"])]
    DarkSouls3,
    Bloodborne,
    #[value(alias = "eldenring")]
    EldenRing,
}

impl From<GameArg> for Game {
    fn from(game: GameArg) -> Self {
        match game {
            GameArg::DarkSouls1 => Self::DarkSouls1,
            GameArg::DarkSouls2 => Self::DarkSouls2,
            GameArg::DarkSouls3 => Self::DarkSouls3,
            GameArg::Bloodborne => Self::Bloodborne,
            GameArg::EldenRing => Self::EldenRing,
        }
    }
}

pub fn game_id(game: Game) -> &'static str {
    match game {
        Game::DarkSouls1 => "dark-souls-1",
        Game::DarkSouls2 => "dark-souls-2",
        Game::DarkSouls3 => "dark-souls-3",
        Game::Bloodborne => "bloodborne",
        Game::EldenRing => "elden-ring",
    }
}
