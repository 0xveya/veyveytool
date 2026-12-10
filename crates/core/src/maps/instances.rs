//! Map instances: named sets of notes, manual marks and goals for one game.
//!
//! An instance is what a run "owns" on the map. Each one carries a
//! [`Scope`] (run, category, tags, and the games of a multi-game run), so the
//! future run/save subsystem can select the instance that belongs to the
//! active run without migrating the annotations. Static packs never change;
//! automatic observations stay separate and are never stored here.
use super::{AnnotationTarget, GameEdition, ProgressState};
use anyhow::Result;
use serde::{Deserialize, Serialize};
pub use veyveytool_workspaces::Scope;

/// Manual, user-owned state for one place, destination or free position.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaceNote {
    pub target: AnnotationTarget,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual: Option<ProgressState>,
    #[serde(default)]
    pub goal: bool,
}

impl PlaceNote {
    fn is_empty(&self) -> bool {
        self.note.trim().is_empty() && self.manual.is_none() && !self.goal
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapInstance {
    pub id: u64,
    pub name: String,
    pub game: GameEdition,
    #[serde(default)]
    pub scope: Scope,
    #[serde(default)]
    pub notes: Vec<PlaceNote>,
}

impl MapInstance {
    pub fn note(&self, target: &AnnotationTarget) -> Option<&PlaceNote> {
        self.notes.iter().find(|n| &n.target == target)
    }

    /// Edit the note for `target`, creating it on demand and dropping it again
    /// once it holds nothing.
    pub fn edit(&mut self, target: &AnnotationTarget, change: impl FnOnce(&mut PlaceNote)) {
        let index = match self.notes.iter().position(|n| &n.target == target) {
            Some(index) => index,
            None => {
                self.notes.push(PlaceNote {
                    target: target.clone(),
                    note: String::new(),
                    manual: None,
                    goal: false,
                });
                self.notes.len() - 1
            }
        };
        change(&mut self.notes[index]);
        if self.notes[index].is_empty() {
            self.notes.remove(index);
        }
    }

    /// "Name · Run · Category · #tag".
    pub fn label(&self) -> String {
        let scope = self.scope.label();
        if scope.is_empty() {
            self.name.clone()
        } else {
            format!("{} · {scope}", self.name)
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Active {
    game: GameEdition,
    id: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Instances {
    #[serde(default)]
    pub entries: Vec<MapInstance>,
    #[serde(default)]
    active: Vec<Active>,
    #[serde(default)]
    next_id: u64,
}

impl Instances {
    /// Stored in `data.sqlite`, one item per instance (earlier versions wrote
    /// `map-instances.toml`, which storage imports once).
    pub fn load() -> Result<Self> {
        veyveytool_storage::global()?.load_list(&veyveytool_storage::MAP_INSTANCES)
    }

    /// Blocks on the database; call it off the UI thread.
    pub fn save(&self) -> Result<()> {
        veyveytool_storage::global()?.save_list(&veyveytool_storage::MAP_INSTANCES, self)
    }

    pub fn for_game(&self, game: GameEdition) -> impl Iterator<Item = &MapInstance> {
        self.entries.iter().filter(move |i| i.game == game)
    }

    /// Create an instance for `game`, make it active and return its id.
    pub fn create(&mut self, game: GameEdition, name: String, scope: Scope) -> u64 {
        self.next_id = self
            .next_id
            .max(self.entries.iter().map(|i| i.id).max().unwrap_or(0))
            + 1;
        let id = self.next_id;
        self.entries.push(MapInstance {
            id,
            name,
            game,
            scope,
            notes: Vec::new(),
        });
        self.select(game, id);
        id
    }

    pub fn select(&mut self, game: GameEdition, id: u64) {
        self.active.retain(|a| a.game != game);
        self.active.push(Active { game, id });
    }

    pub fn remove(&mut self, id: u64) {
        self.entries.retain(|i| i.id != id);
        self.active.retain(|a| a.id != id);
    }

    fn active_id(&self, game: GameEdition) -> Option<u64> {
        self.active
            .iter()
            .find(|a| a.game == game)
            .map(|a| a.id)
            .filter(|id| self.entries.iter().any(|i| i.id == *id && i.game == game))
            .or_else(|| self.for_game(game).next().map(|i| i.id))
    }

    /// The selected instance for `game`, if any exists yet.
    pub fn active(&self, game: GameEdition) -> Option<&MapInstance> {
        let id = self.active_id(game)?;
        self.entries.iter().find(|i| i.id == id)
    }

    /// The selected instance for `game`, creating a "Default" one on demand.
    pub fn active_mut(&mut self, game: GameEdition) -> &mut MapInstance {
        let id = match self.active_id(game) {
            Some(id) => id,
            None => self.create(game, "Default".into(), Scope::default()),
        };
        self.entries
            .iter_mut()
            .find(|i| i.id == id)
            .expect("active instance exists")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::PlaceRef;

    #[test]
    fn instances_scope_notes_and_drop_empty_entries() {
        let mut all = Instances::default();
        let game = GameEdition::DarkSoulsRemastered;
        assert!(all.active(game).is_none());
        let target = AnnotationTarget::Place {
            place: PlaceRef {
                pack_id: "dsmap:ds1".into(),
                place_id: "boss-asylum-demon".into(),
            },
        };
        all.active_mut(game).edit(&target, |n| n.goal = true);
        assert_eq!(all.active(game).unwrap().name, "Default");
        let run = all.create(
            game,
            "Marathon".into(),
            Scope {
                games: vec!["dark-souls-1".into(), "dark-souls-2".into()],
                category: "All Bosses".into(),
                ..Scope::default()
            },
        );
        assert_eq!(all.active(game).unwrap().id, run);
        assert!(all.active(game).unwrap().note(&target).is_none());
        all.active_mut(game).edit(&target, |n| {
            n.manual = Some(ProgressState::Dead);
            n.note = "[[Taurus Demon]] next".into();
        });
        all.active_mut(game).edit(&target, |n| {
            n.manual = None;
            n.note.clear();
        });
        assert!(all.active(game).unwrap().notes.is_empty());
        let restored: Instances = toml::from_str(&toml::to_string(&all).unwrap()).unwrap();
        assert_eq!(
            restored.active(game).unwrap().label(),
            "Marathon · All Bosses"
        );
        assert_eq!(restored.entries.len(), 2);
    }
}
