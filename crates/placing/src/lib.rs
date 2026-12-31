#![doc = include_str!("../README.md")]
mod history;
mod item;
mod received;

pub use history::History;
pub use item::Item;
pub use received::is_key;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use veyveytool_looks::{Number, Press, Switch};
use veyveytool_theme::Role;

/// Names have at most this many characters.
pub const NAME_LENGTH: usize = 40;
/// A control is as wide as this many at most.
pub const MOST_WIDE: u8 = 6;

/// A group as it is by default.
#[derive(Clone, Copy, Debug)]
pub struct Given<'a> {
    /// The pane it's in.
    pub pane: &'a str,
    pub key: &'a str,
    /// What's in it, in order.
    pub ids: &'a [&'a str],
}

/// A group as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub pane: String,
    pub key: String,
    /// The name somebody gave it.
    pub title: Option<String>,
    pub is_own: bool,
    pub items: Vec<Item>,
}

impl Group {
    /// The controls in it, by their ids.
    pub fn controls(&self) -> impl Iterator<Item = &str> {
        self.items.iter().filter_map(Item::control)
    }
}

/// What is different about a control.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Own {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Role>,
    /// As wide as this many controls, 0 for the usual width.
    #[serde(skip_serializing_if = "is_usual")]
    pub span: u8,
    /// How it's drawn, if not as the look of the page says. Only the one for
    /// its kind counts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switch: Option<Switch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub press: Option<Press>,
}

fn is_usual(span: &u8) -> bool {
    *span <= 1
}

/// What somebody did to a group.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Changed {
    /// The pane it's in, if it's one's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pane: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    /// What's in it: controls by their ids, `# text` for a heading and `---`
    /// for a space.
    #[serde(skip_serializing_if = "Option::is_none")]
    items: Option<Vec<Item>>,
}

/// Where the controls of a page are, as far as it's not the default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Placing {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    groups: BTreeMap<String, Changed>,
    /// Controls of the page that aren't on it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    without: Vec<String>,
    /// Controls that are different, by their ids.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    controls: BTreeMap<String, Own>,
}

const OWN: &str = "own-";

fn clean(name: &str) -> String {
    name.trim().chars().take(NAME_LENGTH).collect()
}

impl Placing {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The groups as they are now: the given ones in their order, and one's
    /// own after them. `is_known` says whether there's a control with an id.
    pub fn groups(&self, given: &[Given], is_known: impl Fn(&str) -> bool) -> Vec<Group> {
        let is_there = |id: &str| is_known(id) && !self.is_without(id);
        let mut listed: Vec<&str> = Vec::new();
        let items_of = |changed: Option<&'_ Changed>| -> Option<Vec<Item>> {
            let items = changed?.items.as_ref()?;
            let mut kept = Vec::with_capacity(items.len());
            for item in items {
                if let Some(id) = item.control()
                    && (!is_there(id) || kept.contains(item))
                {
                    continue;
                }
                kept.push(item.clone());
            }
            Some(kept)
        };
        // Every list first, as a control can be in one of a later group.
        let mut lists: Vec<(Group, bool)> = Vec::new();
        for group in given {
            let changed = self.groups.get(group.key);
            let items = items_of(changed);
            let has_list = items.is_some();
            lists.push((
                Group {
                    pane: group.pane.to_owned(),
                    key: group.key.to_owned(),
                    title: changed.and_then(|changed| changed.title.clone()),
                    is_own: false,
                    items: items.unwrap_or_default(),
                },
                has_list,
            ));
        }
        let is_given = |key: &str| given.iter().any(|group| group.key == key);
        for (key, changed) in self.groups.iter().filter(|(key, _)| !is_given(key)) {
            let Some(pane) = &changed.pane else {
                continue;
            };
            lists.push((
                Group {
                    pane: pane.clone(),
                    key: key.clone(),
                    title: changed.title.clone(),
                    is_own: true,
                    items: items_of(Some(changed)).unwrap_or_default(),
                },
                true,
            ));
        }
        // A control is where it's listed first.
        let mut seen: Vec<String> = Vec::new();
        for (group, _) in &mut lists {
            group.items.retain(|item| match item.control() {
                Some(id) if seen.iter().any(|other| other == id) => false,
                Some(id) => {
                    seen.push(id.to_owned());
                    true
                }
                None => true,
            });
        }
        listed.extend(seen.iter().map(String::as_str));
        for ((group, has_list), given) in lists.iter_mut().zip(given) {
            for (index, id) in given.ids.iter().enumerate() {
                if listed.contains(id) || self.is_without(id) {
                    continue;
                }
                let item = Item::Control((*id).to_owned());
                let at =
                    |id: &str| (group.items.iter()).position(|item| item.control() == Some(id));
                // A new one goes after the one it follows by default.
                let place = if *has_list {
                    let before = given.ids[..index].iter().rev().find_map(|id| at(id));
                    match before {
                        Some(before) => before + 1,
                        None if index == 0 => 0,
                        None => group.items.len(),
                    }
                } else {
                    group.items.len()
                };
                group.items.insert(place, item);
            }
        }
        lists.into_iter().map(|(group, _)| group).collect()
    }

    /// Whether a control of the page was taken off it.
    pub fn is_without(&self, id: &str) -> bool {
        self.without.iter().any(|other| other == id)
    }

    /// The controls that were taken off the page.
    pub fn without(&self) -> impl Iterator<Item = &str> {
        self.without.iter().map(String::as_str)
    }

    /// The same with nothing taken off the page.
    #[must_use]
    pub fn with_everything(&self) -> Self {
        Self {
            without: Vec::new(),
            ..self.clone()
        }
    }

    /// What is different about a control, if anything.
    pub fn own(&self, id: &str) -> Option<&Own> {
        self.controls.get(id)
    }

    pub fn set_own(&mut self, id: &str, own: Own) {
        let own = Own {
            name: own
                .name
                .map(|name| clean(&name))
                .filter(|name| !name.is_empty()),
            span: if own.span <= 1 {
                0
            } else {
                own.span.min(MOST_WIDE)
            },
            ..own
        };
        if own == Own::default() {
            self.controls.remove(id);
        } else {
            self.controls.insert(id.to_owned(), own);
        }
    }

    fn changed(&mut self, key: &str) -> &mut Changed {
        self.groups.entry(key.to_owned()).or_default()
    }

    fn write(&mut self, groups: &[Group], key: &str, items: Vec<Item>) {
        let own = groups.iter().find(|group| group.key == key && group.is_own);
        let pane = own.map(|group| group.pane.clone());
        let changed = self.changed(key);
        changed.items = Some(items);
        if changed.pane.is_none() {
            changed.pane = pane;
        }
    }

    /// Puts a control into a group, from wherever it is. `index` is its place
    /// among what is there without it.
    pub fn put(&mut self, groups: &[Group], id: &str, key: &str, index: usize) -> bool {
        let from = groups.iter().find_map(|group| {
            let index = (group.items.iter()).position(|item| item.control() == Some(id))?;
            Some((group.key.as_str(), index))
        });
        if let Some((from, at)) = from {
            return self.move_item(groups, (from, at), (key, index));
        }
        let Some(group) = groups.iter().find(|group| group.key == key) else {
            return false;
        };
        let mut items = group.items.clone();
        items.insert(index.min(items.len()), Item::Control(id.to_owned()));
        self.without.retain(|other| other != id);
        self.write(groups, key, items);
        true
    }

    /// Puts a control of the page back to where it was taken from.
    pub fn bring_back(&mut self, id: &str) -> bool {
        let count = self.without.len();
        self.without.retain(|other| other != id);
        self.without.len() < count
    }

    /// Adds a heading or a space.
    pub fn insert(&mut self, groups: &[Group], item: Item, key: &str, index: usize) -> bool {
        let Some(group) = groups.iter().find(|group| group.key == key) else {
            return false;
        };
        let mut items = group.items.clone();
        items.insert(index.min(items.len()), item);
        self.write(groups, key, items);
        true
    }

    /// Moves what's at a place of a group to another place. The last index is
    /// counted without what's moved. Returns whether that changed anything.
    pub fn move_item(
        &mut self,
        groups: &[Group],
        (from, at): (&str, usize),
        (to, index): (&str, usize),
    ) -> bool {
        let find = |key: &str| groups.iter().find(|group| group.key == key);
        let (Some(source), Some(target)) = (find(from), find(to)) else {
            return false;
        };
        let mut rest = source.items.clone();
        if at >= rest.len() || from == to && at == index.min(rest.len() - 1) {
            return false;
        }
        let item = rest.remove(at);
        if from == to {
            rest.insert(index.min(rest.len()), item);
            self.write(groups, from, rest);
        } else {
            let mut items = target.items.clone();
            items.insert(index.min(items.len()), item);
            self.write(groups, from, rest);
            self.write(groups, to, items);
        }
        true
    }

    /// Takes something out of a group: a control isn't on the page any more.
    /// `is_of_page` says whether it would come back by itself.
    pub fn remove(&mut self, groups: &[Group], (key, at): (&str, usize), is_of_page: bool) -> bool {
        let Some(group) = groups.iter().find(|group| group.key == key) else {
            return false;
        };
        let mut items = group.items.clone();
        if at >= items.len() {
            return false;
        }
        let item = items.remove(at);
        match item {
            Item::Control(id) if is_of_page => {
                if !self.is_without(&id) {
                    self.without.push(id);
                }
                // The others stay where they are, listed or not.
                if self.groups.get(key).is_some_and(|it| it.items.is_some()) {
                    self.write(groups, key, items);
                }
            }
            _ => self.write(groups, key, items),
        }
        true
    }

    /// Changes the text of a heading.
    pub fn set_heading(&mut self, groups: &[Group], (key, at): (&str, usize), text: &str) -> bool {
        let Some(group) = groups.iter().find(|group| group.key == key) else {
            return false;
        };
        let mut items = group.items.clone();
        let Some(item @ Item::Heading(_)) = items.get_mut(at) else {
            return false;
        };
        *item = Item::Heading(clean(text));
        self.write(groups, key, items);
        true
    }

    /// Adds an empty group to a pane and returns its key.
    pub fn add_group(&mut self, pane: &str, title: &str) -> String {
        let free = (1..).map(|number| format!("{OWN}{number}"));
        let mut free = free.filter(|key| !self.groups.contains_key(key));
        let key = free.next().unwrap_or_default();
        *self.changed(&key) = Changed {
            pane: Some(pane.to_owned()),
            title: Some(clean(title)),
            items: Some(Vec::new()),
        };
        key
    }

    /// Gives a group another name, or its usual one again.
    pub fn rename_group(&mut self, key: &str, title: &str) {
        let title = Some(clean(title)).filter(|title| !title.is_empty());
        let changed = self.changed(key);
        changed.title = title;
        if *changed == Changed::default() {
            self.groups.remove(key);
        }
    }

    /// Deletes a group of one's own. Its controls are back where they were,
    /// and those of other pages are gone.
    pub fn remove_group(&mut self, key: &str) -> bool {
        let is_own = (self.groups.get(key)).is_some_and(|changed| changed.pane.is_some());
        if is_own {
            self.groups.remove(key);
        }
        is_own
    }

    /// Puts everything of a group at the end of another one.
    pub fn merge(&mut self, groups: &[Group], from: &str, into: &str) -> bool {
        let find = |key: &str| groups.iter().find(|group| group.key == key);
        let (Some(source), Some(target)) = (find(from), find(into)) else {
            return false;
        };
        if from == into {
            return false;
        }
        let items = target.items.iter().chain(&source.items).cloned().collect();
        self.write(groups, into, items);
        if source.is_own {
            self.groups.remove(from);
        } else {
            self.write(groups, from, Vec::new());
        }
        true
    }

    /// Forgets lists that say no more than the default.
    pub fn tidy(&mut self, given: &[Given]) {
        for group in given {
            let Some(changed) = self.groups.get_mut(group.key) else {
                continue;
            };
            let is_default = changed.items.as_ref().is_some_and(|items| {
                let listed = items.iter().map(Item::control);
                listed.eq(group.ids.iter().map(|id| Some(*id)))
            });
            if is_default {
                changed.items = None;
            }
            if *changed == Changed::default() {
                self.groups.remove(group.key);
            }
        }
    }
}

#[cfg(test)]
mod tests;
