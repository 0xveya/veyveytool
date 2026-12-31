//! Catalog of games veyveytool knows how to discover and launch.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;
use veyveytool_games::Game;

/// Every PC game veyveytool can discover and start.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum LaunchGame {
    DarkSoulsRemastered,
    DarkSoulsPtde,
    DarkSouls2,
    DarkSouls2Scholar,
    DarkSouls3,
    Sekiro,
    EldenRing,
    EldenRingNightreign,
    ArmoredCore6,
}

impl LaunchGame {
    pub const ALL: [Self; 9] = [
        Self::DarkSoulsRemastered,
        Self::DarkSoulsPtde,
        Self::DarkSouls2,
        Self::DarkSouls2Scholar,
        Self::DarkSouls3,
        Self::Sekiro,
        Self::EldenRing,
        Self::EldenRingNightreign,
        Self::ArmoredCore6,
    ];

    /// Stable CLI/config identifier (matches `veyveytool-core::route::game_id`
    /// for practice games).
    pub const fn id(self) -> &'static str {
        match self {
            Self::DarkSoulsRemastered => "dark-souls-1",
            Self::DarkSoulsPtde => "dark-souls-ptde",
            Self::DarkSouls2 => "dark-souls-2-vanilla",
            Self::DarkSouls2Scholar => "dark-souls-2",
            Self::DarkSouls3 => "dark-souls-3",
            Self::Sekiro => "sekiro",
            Self::EldenRing => "elden-ring",
            Self::EldenRingNightreign => "nightreign",
            Self::ArmoredCore6 => "armored-core-6",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::DarkSoulsRemastered => "Dark Souls Remastered",
            Self::DarkSoulsPtde => "Dark Souls: Prepare to Die",
            Self::DarkSouls2 => "Dark Souls II",
            Self::DarkSouls2Scholar => "Dark Souls II: SotFS",
            Self::DarkSouls3 => "Dark Souls III",
            Self::Sekiro => "Sekiro",
            Self::EldenRing => "Elden Ring",
            Self::EldenRingNightreign => "Elden Ring Nightreign",
            Self::ArmoredCore6 => "Armored Core VI",
        }
    }

    pub const fn short(self) -> &'static str {
        match self {
            Self::DarkSoulsRemastered => "DSR",
            Self::DarkSoulsPtde => "PTDE",
            Self::DarkSouls2 => "DS2",
            Self::DarkSouls2Scholar => "DS2 SotFS",
            Self::DarkSouls3 => "DS3",
            Self::Sekiro => "Sekiro",
            Self::EldenRing => "Elden Ring",
            Self::EldenRingNightreign => "Nightreign",
            Self::ArmoredCore6 => "AC6",
        }
    }

    pub const fn steam_appid(self) -> u32 {
        match self {
            Self::DarkSoulsRemastered => 570940,
            Self::DarkSoulsPtde => 211420,
            Self::DarkSouls2 => 236430,
            Self::DarkSouls2Scholar => 335300,
            Self::DarkSouls3 => 374320,
            Self::Sekiro => 814380,
            Self::EldenRing => 1245620,
            Self::EldenRingNightreign => 2622380,
            Self::ArmoredCore6 => 1888160,
        }
    }

    /// Main game executable (without EAC wrapper).
    pub const fn exe_name(self) -> &'static str {
        match self {
            Self::DarkSoulsRemastered => "DarkSoulsRemastered.exe",
            Self::DarkSoulsPtde => "DARKSOULS.exe",
            Self::DarkSouls2 | Self::DarkSouls2Scholar => "DarkSoulsII.exe",
            Self::DarkSouls3 => "DarkSoulsIII.exe",
            Self::Sekiro => "sekiro.exe",
            Self::EldenRing => "eldenring.exe",
            Self::EldenRingNightreign => "nightreign.exe",
            Self::ArmoredCore6 => "armoredcore6.exe",
        }
    }

    /// Easy Anti-Cheat launcher executable, when the game uses EAC.
    pub const fn eac_exe_name(self) -> Option<&'static str> {
        match self {
            Self::EldenRing | Self::EldenRingNightreign | Self::ArmoredCore6 => {
                Some("start_protected_game.exe")
            }
            _ => None,
        }
    }

    /// Whether the game ships with Easy Anti-Cheat.
    pub const fn has_eac(self) -> bool {
        self.eac_exe_name().is_some()
    }

    /// Relative subdirectory inside the Steam install folder (`installdir`)
    /// where the game executable lives.
    pub const fn exe_subdir(self) -> &'static str {
        match self {
            Self::DarkSoulsRemastered | Self::Sekiro => "",
            Self::DarkSoulsPtde => "DATA",
            Self::DarkSouls2
            | Self::DarkSouls2Scholar
            | Self::DarkSouls3
            | Self::EldenRing
            | Self::EldenRingNightreign
            | Self::ArmoredCore6 => "Game",
        }
    }

    /// Default Steam `steamapps/common` install directory name when no
    /// `appmanifest_<id>.acf` is available.
    pub const fn default_steam_dir(self) -> &'static str {
        match self {
            Self::DarkSoulsRemastered => "DARK SOULS REMASTERED",
            Self::DarkSoulsPtde => "Dark Souls Prepare to Die Edition",
            Self::DarkSouls2 => "Dark Souls II",
            Self::DarkSouls2Scholar => "Dark Souls II Scholar of the First Sin",
            Self::DarkSouls3 => "DARK SOULS III",
            Self::Sekiro => "Sekiro",
            Self::EldenRing => "ELDEN RING",
            Self::EldenRingNightreign => "ELDEN RING NIGHTREIGN",
            Self::ArmoredCore6 => "ARMORED CORE VI FIRES OF RUBICON",
        }
    }

    /// Corresponding veyveytool practice game when memory attachment is supported.
    pub const fn practice_game(self) -> Option<Game> {
        match self {
            Self::DarkSoulsRemastered => Some(Game::DarkSouls1),
            Self::DarkSouls2 | Self::DarkSouls2Scholar => Some(Game::DarkSouls2),
            Self::DarkSouls3 => Some(Game::DarkSouls3),
            Self::EldenRing => Some(Game::EldenRing),
            Self::DarkSoulsPtde | Self::Sekiro | Self::EldenRingNightreign | Self::ArmoredCore6 => {
                None
            }
        }
    }

    /// Default launch target for a practice `Game`.
    pub const fn from_practice_game(game: Game) -> Option<Self> {
        match game {
            Game::DarkSouls1 => Some(Self::DarkSoulsRemastered),
            Game::DarkSouls2 => Some(Self::DarkSouls2Scholar),
            Game::DarkSouls3 => Some(Self::DarkSouls3),
            Game::EldenRing => Some(Self::EldenRing),
            Game::Bloodborne => None,
        }
    }

    /// Whether veyveytool has an in-memory intro/title logo skip patch for this game.
    pub const fn supports_logo_skip(self) -> bool {
        matches!(
            self,
            Self::DarkSoulsRemastered
                | Self::DarkSouls2
                | Self::DarkSouls2Scholar
                | Self::DarkSouls3
                | Self::EldenRing
        )
    }

    /// Parse a game id, short alias, or display name.
    pub fn parse(text: &str) -> Option<Self> {
        let key: String = text
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        match key.as_str() {
            "darksouls1" | "ds1" | "dsr" | "darksoulsremastered" => Some(Self::DarkSoulsRemastered),
            "darksoulsptde" | "ptde" | "darksoulspreparetodie" => Some(Self::DarkSoulsPtde),
            "darksouls2vanilla" | "ds2vanilla" | "darksoulsii" => Some(Self::DarkSouls2),
            "darksouls2" | "ds2" | "sotfs" | "ds2sotfs" | "darksouls2sotfs"
            | "darksoulsiisotfs" => Some(Self::DarkSouls2Scholar),
            "darksouls3" | "ds3" | "darksoulsiii" => Some(Self::DarkSouls3),
            "sekiro" | "ssdt" | "sekiroshadowsdietwice" => Some(Self::Sekiro),
            "eldenring" | "er" => Some(Self::EldenRing),
            "nightreign" | "eldenringnightreign" | "nr" => Some(Self::EldenRingNightreign),
            "armoredcore6" | "ac6" | "armoredcorevi" => Some(Self::ArmoredCore6),
            _ => None,
        }
    }

    /// Search keywords for Ctrl+K and filter inputs.
    pub const fn search_terms(self) -> &'static str {
        match self {
            Self::DarkSoulsRemastered => "ds1 dsr dark souls 1 remastered",
            Self::DarkSoulsPtde => "ptde dark souls prepare to die",
            Self::DarkSouls2 => "ds2 dark souls 2 vanilla",
            Self::DarkSouls2Scholar => "ds2 sotfs dark souls 2 scholar",
            Self::DarkSouls3 => "ds3 dark souls 3",
            Self::Sekiro => "sekiro ssdt shadows die twice",
            Self::EldenRing => "er elden ring",
            Self::EldenRingNightreign => "nr nightreign elden ring nightreign",
            Self::ArmoredCore6 => "ac6 armored core 6 vi",
        }
    }
}

impl fmt::Display for LaunchGame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_aliases_round_trip() {
        for game in LaunchGame::ALL {
            assert_eq!(LaunchGame::parse(game.id()), Some(game));
            assert_eq!(LaunchGame::parse(game.label()), Some(game));
        }
        assert_eq!(
            LaunchGame::parse("dsr"),
            Some(LaunchGame::DarkSoulsRemastered)
        );
        assert_eq!(LaunchGame::parse("er"), Some(LaunchGame::EldenRing));
        assert_eq!(LaunchGame::parse("ac6"), Some(LaunchGame::ArmoredCore6));
        assert_eq!(LaunchGame::parse("unknown"), None);
    }
}
