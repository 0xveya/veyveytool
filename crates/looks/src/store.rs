use super::{GIVEN, Look};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Names have at most this many characters.
pub const NAME_LENGTH: usize = 40;

/// Which look is used where, and one's own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Looks {
    /// The name of the look of every page, empty for the usual one.
    look: String,
    /// The pages with another one, by their game and name.
    pages: BTreeMap<String, String>,
    /// One's own looks by their names. What they lack is as in `Cards`.
    own: BTreeMap<String, Look>,
}

fn is_name(name: &str, other: &str) -> bool {
    fn letters(name: &str) -> impl Iterator<Item = char> {
        name.trim().chars().flat_map(char::to_lowercase)
    }
    letters(name).eq(letters(other))
}

impl Looks {
    /// Every look with its name, and whether it's one's own. One with the name
    /// of a given one stands in for it.
    pub fn all(&self) -> impl Iterator<Item = (&str, Look, bool)> {
        let is_replaced = |name: &str| self.own.keys().any(|own| is_name(own, name));
        let given = (GIVEN.iter()).filter(move |(name, _)| !is_replaced(name));
        let own = self.own.iter();
        (given.map(|(name, look)| (*name, *look, false)))
            .chain(own.map(|(name, look)| (name.as_str(), look.checked(), true)))
    }

    fn find(&self, name: &str) -> Option<(&str, Look, bool)> {
        self.all().find(|(other, ..)| is_name(other, name))
    }

    pub fn get(&self, name: &str) -> Option<Look> {
        self.find(name).map(|(_, look, _)| look)
    }

    pub fn is_own(&self, name: &str) -> bool {
        self.find(name).is_some_and(|(_, _, is_own)| is_own)
    }

    /// The name of the look of a page, or of all without one of their own.
    pub fn name_of(&self, page: Option<&str>) -> &str {
        let own = page.and_then(|page| self.pages.get(page));
        (own.into_iter().chain([&self.look]))
            .find_map(|name| self.find(name))
            .map_or(GIVEN[0].0, |(name, ..)| name)
    }

    /// The look of a page.
    pub fn of(&self, page: &str) -> Look {
        // As it's asked for in every frame, without going through all of them
        // when nothing was chosen.
        if self.look.is_empty() && self.own.is_empty() && !self.pages.contains_key(page) {
            return GIVEN[0].1;
        }
        self.get(self.name_of(Some(page))).unwrap_or_default()
    }

    /// Whether the page has a look of its own.
    pub fn is_chosen_for(&self, page: &str) -> bool {
        (self.pages.get(page)).is_some_and(|name| self.find(name).is_some())
    }

    /// Uses a look on a page, or on all without one of their own. No look
    /// means the one everything else has. Whether there's one with this name.
    pub fn choose(&mut self, page: Option<&str>, name: Option<&str>) -> bool {
        let name = match name {
            Some(name) => match self.find(name) {
                Some((name, ..)) => Some(name.to_owned()),
                None => return false,
            },
            None => None,
        };
        match (page, name) {
            (Some(page), Some(name)) => {
                self.pages.insert(page.to_owned(), name);
            }
            (Some(page), None) => {
                self.pages.remove(page);
            }
            (None, name) => self.look = name.unwrap_or_default(),
        }
        true
    }

    /// Goes back to one look on every page.
    pub fn choose_everywhere(&mut self, name: &str) -> bool {
        let is_known = self.choose(None, Some(name));
        if is_known {
            self.pages.clear();
        }
        is_known
    }

    /// The pages with a look of their own.
    pub fn pages(&self) -> impl Iterator<Item = (&str, &str)> {
        self.pages
            .iter()
            .map(|(page, name)| (page.as_str(), name.as_str()))
    }

    /// Adds a look, under another name if there's one with this already.
    /// Returns its name.
    pub fn add(&mut self, name: &str, look: Look) -> String {
        let name = match name.trim() {
            "" => "Look",
            name => name,
        };
        let mut names =
            std::iter::once(name.to_owned()).chain((2..).map(|count| format!("{name} {count}")));
        let free = names.find(|name| self.find(name).is_none());
        let name = free.unwrap_or_default();
        self.own.insert(name.clone(), look.checked());
        name
    }

    /// Makes a look from another one and returns its name.
    pub fn copy(&mut self, name: &str) -> Option<String> {
        let (name, look, is_own) = self.find(name)?;
        let name = if is_own {
            name.to_owned()
        } else {
            format!("My {name}")
        };
        Some(self.add(&name, look))
    }

    /// Changes a look. A given one stays, and a copy of it takes its place
    /// wherever it was used. Returns the name of the one that was changed.
    pub fn edit(&mut self, name: &str, look: Look) -> Option<String> {
        let (name, _, is_own) = self.find(name)?;
        let name = name.to_owned();
        if is_own {
            self.own.insert(name.clone(), look.checked());
            return Some(name);
        }
        let new = self.add(&format!("My {name}"), look);
        self.replace(&name, &new);
        Some(new)
    }

    /// Uses `new` wherever `old` was.
    fn replace(&mut self, old: &str, new: &str) {
        let is_old = |name: &str| is_name(name, old) || name.is_empty() && is_name(old, GIVEN[0].0);
        if is_old(&self.look) {
            new.clone_into(&mut self.look);
        }
        for name in self.pages.values_mut().filter(|name| is_old(name)) {
            new.clone_into(name);
        }
    }

    /// Nothing happens to a given one, or with a name another one has.
    pub fn rename(&mut self, name: &str, new: &str) -> bool {
        let new = new.trim();
        let Some((name, look, true)) = self.find(name) else {
            return false;
        };
        let is_taken = (self.all()).any(|(other, ..)| other != name && is_name(other, new));
        if new.is_empty() || new.chars().count() > NAME_LENGTH || is_taken {
            return false;
        }
        let name = name.to_owned();
        self.own.remove(&name);
        self.own.insert(new.to_owned(), look);
        self.replace(&name, new);
        true
    }

    /// Deletes one of one's own. Where it was used, it's the usual one again.
    pub fn remove(&mut self, name: &str) -> bool {
        let Some((name, _, true)) = self.find(name) else {
            return false;
        };
        let name = name.to_owned();
        self.own.remove(&name);
        self.pages.retain(|_, used| !is_name(used, &name));
        if is_name(&self.look, &name) {
            self.look.clear();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Switch;

    const PLAYER: &str = "elden-ring/Player";
    const EVENTS: &str = "elden-ring/Events";

    #[test]
    fn a_page_has_its_own_look_or_the_one_of_all() {
        let mut looks = Looks::default();
        assert_eq!(looks.name_of(Some(PLAYER)), "Cards");
        assert!(looks.choose(None, Some("switches")));
        assert!(looks.choose(Some(EVENTS), Some("Compact")));
        assert!(!looks.choose(None, Some("Levers")));
        assert_eq!(looks.name_of(Some(PLAYER)), "Switches");
        assert_eq!(looks.name_of(Some(EVENTS)), "Compact");
        assert!(looks.is_chosen_for(EVENTS) && !looks.is_chosen_for(PLAYER));
        assert!(looks.choose(Some(EVENTS), None));
        assert_eq!(looks.name_of(Some(EVENTS)), "Switches");
        looks.choose(Some(EVENTS), Some("Compact"));
        assert!(looks.choose_everywhere("Buttons"));
        assert_eq!(looks.name_of(Some(EVENTS)), "Buttons");
    }

    #[test]
    fn changing_a_given_look_makes_a_copy_that_is_used_instead() {
        let mut looks = Looks::default();
        looks.choose(Some(EVENTS), Some("Switches"));
        let mut look = looks.of(PLAYER);
        look.columns = 2;
        let name = looks.edit("Cards", look).unwrap();
        assert_eq!(name, "My Cards");
        assert_eq!(looks.of(PLAYER).columns, 2);
        assert_eq!(looks.get("Cards").unwrap().columns, 0);
        assert_eq!(looks.name_of(Some(EVENTS)), "Switches");
        look.columns = 3;
        assert_eq!(looks.edit(&name, look).unwrap(), name);
        assert_eq!(looks.of(PLAYER).columns, 3);
    }

    #[test]
    fn own_looks_are_copied_renamed_and_deleted() {
        let mut looks = Looks::default();
        let name = looks.copy("Switches").unwrap();
        assert_eq!(name, "My Switches");
        assert_eq!(looks.copy(&name).unwrap(), "My Switches 2");
        looks.choose(None, Some(&name));
        looks.choose(Some(EVENTS), Some(&name));
        assert!(!looks.rename(&name, "cards") && !looks.rename("Cards", "Mine"));
        assert!(looks.rename(&name, " Calm "));
        assert_eq!(looks.name_of(None), "Calm");
        assert_eq!(looks.name_of(Some(EVENTS)), "Calm");
        // Only its letters get bigger.
        assert!(looks.rename("Calm", "CALM"));
        assert_eq!(looks.of(PLAYER).switch, Switch::Right);
        assert!(looks.remove("calm") && !looks.remove("Cards"));
        assert_eq!(looks.name_of(Some(EVENTS)), "Cards");
    }

    #[test]
    fn a_file_is_read_with_names_that_are_gone() {
        let text = "look = 'Mine'\n[pages]\n'elden-ring/Player' = 'Gone'\n\
                    [own.Mine]\nswitch = 'checkbox'\nheight = 9";
        let looks: Looks = toml::from_str(text).unwrap();
        assert_eq!(looks.of(PLAYER).switch, Switch::Checkbox);
        assert_eq!(looks.of(PLAYER).height, 22);
        assert!(!looks.is_chosen_for(PLAYER));
        let again: Looks = toml::from_str(&toml::to_string(&looks).unwrap()).unwrap();
        assert_eq!(again, looks);
    }
}
