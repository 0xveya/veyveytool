//! Workspace routes shared by the CLI and desktop presentation.
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use veyveytool_games::Game;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, ValueEnum)]
pub enum Tab {
    #[default]
    Home,
    Practice,
    Saves,
    Hits,
    #[cfg(feature = "unpacker")]
    Unpack,
    Settings,
}

impl Tab {
    /// As they are listed.
    pub const ALL: [Self; Self::Settings as usize + 1] = [
        Self::Home,
        Self::Practice,
        Self::Saves,
        Self::Hits,
        #[cfg(feature = "unpacker")]
        Self::Unpack,
        Self::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Practice => "Practice",
            Self::Saves => "Saves",
            Self::Hits => "Hits",
            #[cfg(feature = "unpacker")]
            Self::Unpack => "Unpack",
            Self::Settings => "Settings",
        }
    }
}

#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Hash,
    ValueEnum,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Section {
    #[default]
    Player,
    Target,
    Travel,
    Map,
    Camera,
    Inspector,
    Fights,
    Items,
    Events,
    Utility,
    AttachOptions,
    Diagnostics,
    Help,
}

impl Section {
    pub const ALL: [Self; 13] = [
        Self::Player,
        Self::Target,
        Self::Travel,
        Self::Map,
        Self::Camera,
        Self::Inspector,
        Self::Fights,
        Self::Items,
        Self::Events,
        Self::Utility,
        Self::AttachOptions,
        Self::Diagnostics,
        Self::Help,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Player => "Player",
            Self::Target => "Target",
            Self::Travel => "Travel",
            Self::Map => "Map",
            Self::Camera => "Camera",
            Self::Inspector => "Bosses & AI",
            Self::Fights => "Boss stats",
            Self::Items => "Items",
            Self::Events => "Events",
            Self::Utility => "Utility",
            Self::AttachOptions => "Attach options",
            Self::Diagnostics => "Diagnostics",
            Self::Help => "Help",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Player => "Stats and modifiers",
            Self::Target => "Inspect the locked-on target",
            Self::Travel => "Bosses and checkpoints",
            Self::Map => "Bonfires, bosses, items and routes",
            Self::Camera => "Free camera, saved shots and keyframe paths",
            Self::Inspector => "Boss AI flowcharts, attack timelines and strategy notes",
            Self::Fights => "Recorded boss fights and attempts",
            Self::Items => "Catalog and spawn options",
            Self::Events => "Flags and event log",
            Self::Utility => "Menus and game settings",
            Self::AttachOptions => "Options applied when attaching",
            Self::Diagnostics => "Process and connection information",
            Self::Help => "Keyboard shortcuts",
        }
    }

    pub fn available(self, game: Game) -> bool {
        match self {
            Self::Camera => crate::camera::supported(game),
            Self::Items => game != Game::Bloodborne,
            Self::AttachOptions => !crate::catalog::attach_options(game).is_empty(),
            Self::Inspector => cfg!(feature = "inspector") && game != Game::Bloodborne,
            Self::Fights => game == Game::EldenRing,
            _ => true,
        }
    }
}
