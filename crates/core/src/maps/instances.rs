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
    /// The place's name when last seen on the map, so the note can follow
    /// the place if a map update gives it a new id.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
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
                    label: String::new(),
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

    /// Match `game`'s notes against the places on its map now (`targets`,
    /// each with the place's name): remember names of notes that still
    /// match, and move a note whose place got a new id to the one place with
    /// its remembered name. Notes that match nothing are kept as they are.
    /// Running it again changes nothing. Returns whether anything changed.
    pub fn reconcile(&mut self, game: GameEdition, targets: &[(AnnotationTarget, String)]) -> bool {
        let mut changed = false;
        for instance in self.entries.iter_mut().filter(|i| i.game == game) {
            for index in 0..instance.notes.len() {
                let note = &instance.notes[index];
                if matches!(note.target, AnnotationTarget::Position { .. }) {
                    continue;
                }
                if let Some((_, name)) = targets.iter().find(|(t, _)| *t == note.target) {
                    if instance.notes[index].label != *name {
                        instance.notes[index].label = name.clone();
                        changed = true;
                    }
                    continue;
                }
                if note.label.is_empty() {
                    continue;
                }
                let same_name: Vec<&AnnotationTarget> = targets
                    .iter()
                    .filter(|(_, name)| name.eq_ignore_ascii_case(&note.label))
                    .map(|(t, _)| t)
                    .collect();
                // Only an unambiguous move, and never onto another note.
                if let [target] = same_name[..]
                    && !instance.notes.iter().any(|n| n.target == *target)
                {
                    instance.notes[index].target = (*target).clone();
                    changed = true;
                }
            }
        }
        changed
    }

    /// `game`'s notes in `instance` whose place isn't on the map
    /// (`targets`) any more, by index.
    pub fn unplaced(&self, instance: u64, targets: &[(AnnotationTarget, String)]) -> Vec<usize> {
        self.entries
            .iter()
            .find(|i| i.id == instance)
            .map(|i| {
                i.notes
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| {
                        !matches!(n.target, AnnotationTarget::Position { .. })
                            && !targets.iter().any(|(t, _)| *t == n.target)
                    })
                    .map(|(index, _)| index)
                    .collect()
            })
            .unwrap_or_default()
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
                pack_id: "native:ds1".into(),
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

    #[test]
    fn notes_follow_renamed_places_and_unmatched_ones_are_kept() {
        let game = GameEdition::DarkSoulsRemastered;
        let place = |id: &str| AnnotationTarget::Place {
            place: PlaceRef {
                pack_id: "native:ds1".into(),
                place_id: id.into(),
            },
        };
        let mut all = Instances::default();
        all.active_mut(game)
            .edit(&place("old-asylum"), |n| n.note = "parry".into());
        all.active_mut(game).edit(&place("gone"), |n| n.goal = true);
        let before = vec![
            (place("old-asylum"), "Asylum Demon".to_string()),
            (place("gone"), "Removed place".to_string()),
        ];
        assert!(all.reconcile(game, &before), "names remembered");
        assert!(!all.reconcile(game, &before), "idempotent");
        // A map update renames one id and drops the other place.
        let after = vec![
            (place("boss-asylum-demon"), "Asylum Demon".to_string()),
            (place("boss-taurus"), "Taurus Demon".to_string()),
        ];
        assert!(all.reconcile(game, &after));
        let instance = all.active(game).unwrap();
        assert_eq!(
            instance.note(&place("boss-asylum-demon")).unwrap().note,
            "parry"
        );
        let id = instance.id;
        let unplaced = all.unplaced(id, &after);
        assert_eq!(unplaced.len(), 1);
        assert_eq!(
            all.active(game).unwrap().notes[unplaced[0]].label,
            "Removed place"
        );
        assert!(!all.reconcile(game, &after), "idempotent after moving");
        // Ambiguous names don't move.
        let mut twice = Instances::default();
        twice.active_mut(game).edit(&place("x"), |n| n.goal = true);
        twice.reconcile(game, &[(place("x"), "Bonfire".into())]);
        let ambiguous = [
            (place("a"), "Bonfire".to_string()),
            (place("b"), "bonfire".into()),
        ];
        assert!(!twice.reconcile(game, &ambiguous));
    }
}
