use {
    serde::{Deserialize, Serialize},
    std::fmt::Display,
};

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum GameVersion {
    DarkSouls1(DarkSouls1Version),
    DarkSouls2(DarkSouls2Version),
    DarkSouls3(DarkSouls3Version),
    Bloodborne(BloodborneVersion),
    EldenRing(EldenRingVersion),
}

impl GameVersion {
    pub fn game(&self) -> Game {
        match self {
            Self::DarkSouls1(_) => Game::DarkSouls1,
            Self::DarkSouls2(_) => Game::DarkSouls2,
            Self::DarkSouls3(_) => Game::DarkSouls3,
            Self::Bloodborne(_) => Game::Bloodborne,
            Self::EldenRing(_) => Game::EldenRing,
        }
    }
}

pub trait Version: Copy + Sized {
    fn from_game_version(game_version: &GameVersion) -> Option<Self>;
}

#[derive(PartialEq, Clone, Copy, Serialize, Deserialize, Debug)]
pub enum Game {
    DarkSouls2,
    DarkSouls3,
    Bloodborne,
    EldenRing,
    DarkSouls1,
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy, Debug)]
pub enum DarkSouls1Version {
    Version1_0_1_0,
    Version1_0_1_1,
    Version1_0_1_2,
    Version1_0_3_0,
    Version1_0_3_1,
}

impl Version for DarkSouls1Version {
    fn from_game_version(game_version: &GameVersion) -> Option<Self> {
        match game_version {
            GameVersion::DarkSouls1(version) => Some(*version),
            _ => None,
        }
    }
}

impl Display for DarkSouls1Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Self::Version1_0_1_0 => "v1.01.0",
            Self::Version1_0_1_1 => "v1.01.1",
            Self::Version1_0_1_2 => "v1.01.2",
            Self::Version1_0_3_0 => "v1.03.0",
            Self::Version1_0_3_1 => "v1.03.1",
        })
    }
}

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum DarkSouls2Version {
    Vanilla1_0_3,
    Vanilla1_0_4,
    Vanilla1_0_5,
    Vanilla1_0_6,
    Vanilla1_0_7,
    Vanilla1_0_10,
    Vanilla1_0_11,
    Vanilla1_0_12,
    Scholar1_0_1,
    Scholar1_0_2,
    Scholar1_0_3,
}

impl Version for DarkSouls2Version {
    fn from_game_version(game_version: &GameVersion) -> Option<Self> {
        match game_version {
            GameVersion::DarkSouls2(version) => Some(*version),
            _ => None,
        }
    }
}

impl Display for DarkSouls2Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let name = match self {
            Self::Vanilla1_0_3 => "v1.0.3",
            Self::Vanilla1_0_4 => "v1.0.4",
            Self::Vanilla1_0_5 => "v1.0.5",
            Self::Vanilla1_0_6 => "v1.0.6",
            Self::Vanilla1_0_7 => "v1.0.7",
            Self::Vanilla1_0_10 => "v1.0.10",
            Self::Vanilla1_0_11 => "v1.0.11",
            Self::Vanilla1_0_12 => "v1.0.12",
            Self::Scholar1_0_1 => "SOTFS v1.0.1",
            Self::Scholar1_0_2 => "SOTFS v1.0.2",
            Self::Scholar1_0_3 => "SOTFS v1.0.3",
        };
        write!(f, "{}", name)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy, Debug)]
pub enum DarkSouls3Version {
    Version1_1_1,
    Version1_3_1,
    Version1_3_2,
    Version1_4_1,
    Version1_4_2,
    Version1_4_3,
    Version1_5_0,
    Version1_5_1,
    Version1_6_0,
    Version1_7_0,
    Version1_8_0,
    Version1_9_0,
    Version1_10_0,
    Version1_11_0,
    Version1_12_0,
    Version1_13_0,
    Version1_14_0,
    Version1_15_0,
    Version1_15_1,
    Version1_15_2,
}

impl Version for DarkSouls3Version {
    fn from_game_version(game_version: &GameVersion) -> Option<Self> {
        match game_version {
            GameVersion::DarkSouls3(version) => Some(*version),
            _ => None,
        }
    }
}

impl Display for DarkSouls3Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let name = match self {
            Self::Version1_1_1 => "v1.01",
            Self::Version1_3_1 => "v1.03",
            Self::Version1_3_2 => "v1.03.1",
            Self::Version1_4_1 => "v1.04",
            Self::Version1_4_2 => "v1.04.1",
            Self::Version1_4_3 => "v1.04.2",
            Self::Version1_5_0 => "v1.05",
            Self::Version1_5_1 => "v1.05.1",
            Self::Version1_6_0 => "v1.06",
            Self::Version1_7_0 => "v1.07",
            Self::Version1_8_0 => "v1.08",
            Self::Version1_9_0 => "v1.09",
            Self::Version1_10_0 => "v1.10",
            Self::Version1_11_0 => "v1.11",
            Self::Version1_12_0 => "v1.12",
            Self::Version1_13_0 => "v1.13",
            Self::Version1_14_0 => "v1.14",
            Self::Version1_15_0 => "v1.15",
            Self::Version1_15_1 => "v1.15.1",
            Self::Version1_15_2 => "v1.15.2",
        };
        write!(f, "{}", name)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy, Debug)]
pub enum BloodborneVersion {
    Version1_09,
}

impl Version for BloodborneVersion {
    fn from_game_version(game_version: &GameVersion) -> Option<Self> {
        match game_version {
            GameVersion::Bloodborne(version) => Some(*version),
            _ => None,
        }
    }
}

impl Display for BloodborneVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let name = match self {
            Self::Version1_09 => "ver. 9",
        };
        write!(f, "{}", name)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy, Debug, Default)]
pub enum EldenRingVersion {
    Version1_2_0,
    Version1_2_1,
    Version1_2_2,
    Version1_2_3,
    Version1_3_0,
    Version1_3_1,
    Version1_3_2,
    Version1_4_0,
    Version1_4_1,
    Version1_5_0,
    Version1_6_0,
    Version1_7_0,
    Version1_8_0,
    Version1_8_1,
    Version1_9_0,
    Version1_9_1,
    Version2_0_0,
    Version2_0_1,
    Version2_2_0,
    Version2_2_3,
    Version2_3_0,
    Version2_4_0,
    Version2_5_0,
    Version2_6_0,
    Version2_6_1,
    Version2_6_2,
    Version2_7_0,
    Version2_7_1,
    #[default]
    Version2_7_2,
}

impl Version for EldenRingVersion {
    fn from_game_version(game_version: &GameVersion) -> Option<Self> {
        match game_version {
            GameVersion::EldenRing(version) => Some(*version),
            _ => None,
        }
    }
}

impl Display for EldenRingVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let name = match self {
            Self::Version1_2_0 => "v1.02",
            Self::Version1_2_1 => "v1.02.1",
            Self::Version1_2_2 => "v1.02.2",
            Self::Version1_2_3 => "v1.02.3",
            Self::Version1_3_0 => "v1.03",
            Self::Version1_3_1 => "v1.03.1",
            Self::Version1_3_2 => "v1.03.2",
            Self::Version1_4_0 => "v1.04",
            Self::Version1_4_1 => "v1.04.1",
            Self::Version1_5_0 => "v1.05",
            Self::Version1_6_0 => "v1.06",
            Self::Version1_7_0 => "v1.07",
            Self::Version1_8_0 => "v1.08",
            Self::Version1_8_1 => "v1.08.1",
            Self::Version1_9_0 => "v1.09",
            Self::Version1_9_1 => "v1.09.1",
            Self::Version2_0_0 => "v1.10",
            Self::Version2_0_1 => "v1.10.1",
            Self::Version2_2_0 => "v1.12",
            Self::Version2_2_3 => "v1.12.3",
            Self::Version2_3_0 => "v1.13",
            Self::Version2_4_0 => "v1.14",
            Self::Version2_5_0 => "v1.15",
            Self::Version2_6_0 => "v1.16",
            Self::Version2_6_1 => "v1.16.1",
            Self::Version2_6_2 => "v1.16.2",
            Self::Version2_7_0 => "v1.17",
            Self::Version2_7_1 => "v1.17.1",
            Self::Version2_7_2 => "v1.17.2",
        };
        write!(f, "{}", name)
    }
}

impl Display for Game {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::DarkSouls1 => write!(f, "Dark Souls Remastered"),
            Self::DarkSouls2 => write!(f, "Dark Souls II"),
            Self::DarkSouls3 => write!(f, "Dark Souls III"),
            Self::Bloodborne => write!(f, "Bloodborne"),
            Self::EldenRing => write!(f, "Elden Ring"),
        }
    }
}

impl Display for GameVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let game_str = self.game();
        match self {
            Self::DarkSouls1(version) => write!(f, "{game_str} {version}"),
            Self::DarkSouls2(version) => write!(f, "{game_str} {version}"),
            Self::DarkSouls3(version) => write!(f, "{game_str} {version}"),
            Self::Bloodborne(version) => write!(f, "{game_str} {version}"),
            Self::EldenRing(version) => write!(f, "{game_str} {version}"),
        }
    }
}
