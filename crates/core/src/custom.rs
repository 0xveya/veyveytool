//! User-built workspaces: free-form pane layouts that combine panes from any
//! feature and game, with a notes pane, a custom icon and share codes.

use crate::{
    domain::Section,
    route::game_id,
    workspace::{Context, Pane},
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use veyveytool_games::Game;

pub mod written;

/// Games in a stable order so slots can store a compact, `Copy` game index.
pub const GAMES: [Game; 5] = [
    Game::DarkSouls1,
    Game::DarkSouls2,
    Game::DarkSouls3,
    Game::Bloodborne,
    Game::EldenRing,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Slot {
    Pane {
        game: u8,
        section: Section,
        pane: Pane,
    },
    Notes,
    /// The save organizer, which has a game of its own open.
    Saves,
    /// The hit counter of the open game.
    Hits,
}

impl Slot {
    pub fn pane(context: Context, pane: Pane) -> Self {
        let game = GAMES.iter().position(|g| *g == context.game).unwrap_or(0) as u8;
        Self::Pane {
            game,
            section: context.section,
            pane,
        }
    }

    /// The feature and pane this slot shows, when it still exists.
    pub fn context(self) -> Option<(Context, Pane)> {
        match self {
            Self::Pane {
                game,
                section,
                pane,
            } => {
                let game = *GAMES.get(usize::from(game))?;
                section
                    .available(game)
                    .then_some((Context { game, section }, pane))
            }
            Self::Notes | Self::Saves | Self::Hits => None,
        }
    }

    pub fn label(self) -> String {
        match self.context() {
            Some((context, pane)) if context.section.label() == pane.label() => pane.label().into(),
            Some((context, pane)) => format!("{} · {}", context.section.label(), pane.label()),
            None if self == Self::Notes => "Notes".into(),
            None if self == Self::Saves => "Saves".into(),
            None if self == Self::Hits => "Hits".into(),
            None => "Unavailable pane".into(),
        }
    }
}

/// A user-built workspace whose panes come from any feature and game.
pub type CustomWorkspace = veyveytool_workspaces::CustomWorkspace<Slot>;
/// Canvas-mode settings of a workspace.
pub type Canvas = veyveytool_workspaces::Canvas<Slot>;
/// Where a pane sits on a canvas.
pub type Frame = veyveytool_workspaces::Frame<Slot>;
/// All custom workspaces, stored in `data.sqlite` (one item per workspace;
/// earlier versions wrote `workspaces.toml`, which storage imports once).
pub type Workspaces = veyveytool_workspaces::Workspaces<Slot>;

pub fn load() -> Result<Workspaces> {
    veyveytool_storage::global()?.load_list(&veyveytool_storage::WORKSPACES)
}

/// Blocks on the database; call it off the UI thread.
pub fn save(workspaces: &Workspaces) -> Result<()> {
    veyveytool_storage::global()?.save_list(
        &veyveytool_storage::WORKSPACES,
        &written::without(workspaces),
    )
}

/// Game scoping for workspaces, keyed by route ID.
pub trait WorkspaceGame {
    fn game(&self) -> Option<Game>;
    /// Whether it belongs to `game` (workspaces without a game always do).
    fn for_game(&self, game: Game) -> bool;
}

impl WorkspaceGame for CustomWorkspace {
    fn game(&self) -> Option<Game> {
        let id = self.game.as_deref()?;
        GAMES.into_iter().find(|game| game_id(*game) == id)
    }
    fn for_game(&self, game: Game) -> bool {
        self.game.is_none() || WorkspaceGame::game(self) == Some(game)
    }
}

/// Short human-readable game label for slot headers.
pub fn game_label(game: Game) -> &'static str {
    match game_id(game) {
        "dark-souls-1" => "DSR",
        "dark-souls-2" => "DS2",
        "dark-souls-3" => "DS3",
        "bloodborne" => "BB",
        _ => "ER",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::ControlPane;

    #[test]
    fn workspaces_mix_features_and_share() {
        let mut all = Workspaces::default();
        let id = all.create(Some(game_id(Game::EldenRing).into()));
        let stats = Slot::pane(
            Context {
                game: Game::EldenRing,
                section: Section::Player,
            },
            Pane::Control(ControlPane::Stats),
        );
        assert!(all.add(id, stats));
        assert!(!all.add(id, stats));
        assert!(all.add(id, Slot::Notes));
        all.get_mut(id).unwrap().notes = "Margit practice".into();
        let code = all.export(id).unwrap();
        let mut friend = Workspaces::default();
        let copy = friend.import(&code).unwrap();
        let shared = friend.get(copy).unwrap();
        assert_eq!(shared.notes, "Margit practice");
        assert!(shared.for_game(Game::EldenRing) && !shared.for_game(Game::DarkSouls3));
        assert_eq!(
            shared.layout.as_ref().unwrap().values(),
            vec![stats, Slot::Notes]
        );
        assert_eq!(stats.context().unwrap().0.section, Section::Player);
        all.remove_slot(id, stats);
        assert_eq!(
            all.get(id).unwrap().layout.as_ref().unwrap().values(),
            vec![Slot::Notes]
        );
        let restored: Workspaces = toml::from_str(&toml::to_string(&all).unwrap()).unwrap();
        assert_eq!(restored.entries.len(), 1);
    }
}
