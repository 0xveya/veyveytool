#![doc = include_str!("../README.md")]
mod picture;

pub use picture::PictureId;

use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fmt::Display};

/// What an icon belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Thing(String);

impl Thing {
    /// The thing with this id among those of its kind.
    pub fn new(kind: &str, id: impl Display) -> Self {
        Self(format!("{kind}:{id}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Its id, if it's a thing of this kind.
    pub fn id(&self, kind: &str) -> Option<&str> {
        self.0.strip_prefix(kind)?.strip_prefix(':')
    }
}

/// What's shown for a thing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Icon {
    /// One that comes with the app, by its name.
    BuiltIn(String),
    Picture {
        id: PictureId,
        name: String,
    },
}

/// An icon, or what a newer version saved as one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
enum Kept {
    Known(Icon),
    Unknown(serde_json::Value),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    key: Thing,
    icon: Kept,
}

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    entries: Vec<Entry>,
}

/// The icon of everything that has one.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(from = "Stored", into = "Stored")]
pub struct Icons {
    /// The one that was chosen last comes last.
    entries: Vec<Entry>,
    places: HashMap<Thing, usize>,
}

impl From<Stored> for Icons {
    fn from(stored: Stored) -> Self {
        let mut icons = Self {
            entries: stored.entries,
            places: HashMap::new(),
        };
        icons.find_places();
        icons
    }
}

impl From<Icons> for Stored {
    fn from(icons: Icons) -> Self {
        Self {
            entries: icons.entries,
        }
    }
}

impl Icons {
    fn find_places(&mut self) {
        self.places = (self.entries.iter().enumerate())
            .map(|(place, entry)| (entry.key.clone(), place))
            .collect();
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn has(&self, thing: &Thing) -> bool {
        self.places.contains_key(thing)
    }

    /// What has an icon.
    pub fn things(&self) -> impl Iterator<Item = &Thing> {
        self.entries.iter().map(|entry| &entry.key)
    }

    pub fn get(&self, thing: &Thing) -> Option<&Icon> {
        match &self.entries[*self.places.get(thing)?].icon {
            Kept::Known(icon) => Some(icon),
            Kept::Unknown(_) => None,
        }
    }

    /// Gives these things an icon, or takes theirs. Whether that changed
    /// anything.
    pub fn set(&mut self, things: &[Thing], icon: Option<&Icon>) -> bool {
        if icon.is_none() && !things.iter().any(|thing| self.places.contains_key(thing)) {
            return false;
        }
        self.entries.retain(|entry| !things.contains(&entry.key));
        if let Some(icon) = icon {
            self.entries.extend(things.iter().map(|thing| Entry {
                key: thing.clone(),
                icon: Kept::Known(icon.clone()),
            }));
        }
        self.find_places();
        true
    }

    /// The things that are gone need no icons anymore.
    pub fn remove(&mut self, things: &[Thing]) -> bool {
        self.set(things, None)
    }

    /// These things are known by another id now.
    pub fn rename(&mut self, renamed: &HashMap<Thing, Thing>) -> bool {
        let mut changed = false;
        for (old, new) in renamed {
            // What had the new name before is another thing that's gone.
            if old != new && self.places.contains_key(old) && !renamed.contains_key(new) {
                changed |= self.remove(std::slice::from_ref(new));
            }
        }
        for entry in &mut self.entries {
            if let Some(new) = renamed.get(&entry.key).filter(|new| **new != entry.key) {
                entry.key = new.clone();
                changed = true;
            }
        }
        if changed {
            self.find_places();
        }
        changed
    }

    /// The pictures in use, the one that was chosen last first.
    pub fn pictures(&self) -> Vec<(&PictureId, &str)> {
        let mut used: Vec<(&PictureId, &str)> = Vec::new();
        for entry in self.entries.iter().rev() {
            if let Kept::Known(Icon::Picture { id, name }) = &entry.icon
                && !used.iter().any(|(other, _)| *other == id)
            {
                used.push((id, name));
            }
        }
        used
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thing(id: u32) -> Thing {
        Thing::new("save", id)
    }

    fn emote(id: &str, name: &str) -> Icon {
        Icon::Picture {
            id: PictureId::emote(id).unwrap(),
            name: name.into(),
        }
    }

    const CAT: &str = "01F6MQ33FG000FFJ97ZB8MWV52";
    const DOG: &str = "60ae7316f7c927fad14e6ca2";

    #[test]
    fn icons_belong_to_things_and_go_with_them() {
        let mut icons = Icons::default();
        let (cat, dog) = (emote(CAT, "catJAM"), emote(DOG, "dogJAM"));
        assert!(icons.set(&[thing(1), thing(2)], Some(&cat)));
        assert!(icons.set(&[thing(2)], Some(&dog)));
        assert!(icons.set(&[thing(3)], Some(&Icon::BuiltIn("target".into()))));
        assert_eq!(icons.get(&thing(1)), Some(&cat));
        assert_eq!(icons.get(&thing(2)), Some(&dog));
        let names: Vec<_> = icons.pictures().iter().map(|(_, name)| *name).collect();
        assert_eq!(names, ["dogJAM", "catJAM"]);
        assert!(icons.remove(&[thing(2)]));
        assert!(!icons.remove(&[thing(2)]));
        assert_eq!(icons.get(&thing(2)), None);
        assert_eq!(icons.pictures().len(), 1);
    }

    #[test]
    fn renamed_things_keep_theirs_even_if_they_swap_names() {
        let mut icons = Icons::default();
        let (cat, dog) = (emote(CAT, "catJAM"), emote(DOG, "dogJAM"));
        icons.set(&[thing(1)], Some(&cat));
        icons.set(&[thing(2)], Some(&dog));
        let swapped = [(thing(1), thing(2)), (thing(2), thing(1))].into();
        assert!(icons.rename(&swapped));
        assert_eq!(icons.get(&thing(1)), Some(&dog));
        assert_eq!(icons.get(&thing(2)), Some(&cat));
        assert!(!icons.rename(&[(thing(7), thing(8))].into()));
        // An icon left from something else with that name doesn't stay.
        assert!(icons.rename(&[(thing(1), thing(2))].into()));
        assert_eq!(icons.get(&thing(1)), None);
        assert_eq!(icons.get(&thing(2)), Some(&dog));
        assert_eq!(icons.entries.len(), 1);
    }

    #[test]
    fn what_a_newer_version_saved_is_kept() {
        let text = format!(
            r#"{{"entries":[
                {{"key":"save:1","icon":{{"hologram":{{"spin":3}}}}}},
                {{"key":"save:2","icon":{{"picture":{{"id":"{CAT}","name":"catJAM"}}}}}},
                {{"key":"run:a","icon":{{"built-in":"target"}}}}
            ]}}"#
        );
        let icons: Icons = serde_json::from_str(&text).unwrap();
        assert_eq!(icons.get(&thing(1)), None);
        assert_eq!(icons.get(&thing(2)), Some(&emote(CAT, "catJAM")));
        let run = Thing::new("run", "a");
        assert_eq!((run.id("run"), run.id("ru")), (Some("a"), None));
        assert_eq!(icons.get(&run), Some(&Icon::BuiltIn("target".into())));
        let before: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(serde_json::to_value(&icons).unwrap(), before);
    }
}
