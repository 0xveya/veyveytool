//! How a page was rearranged: where its controls are, the order of its groups,
//! and what is hidden. Where its panes are is their layout.
use crate::{
    config, controls,
    presets::key,
    workspace::{Context, Pane},
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use veyveytool_placing::{Placing, is_key};

pub const FILE: &str = "pages.toml";

/// More groups than any page has.
const MOST_GROUPS: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Arrangement {
    /// Groups in the user's order. Those it doesn't name stay behind the one
    /// they come after by default.
    order: Vec<String>,
    hidden: Vec<String>,
    /// Hidden panes.
    panes: Vec<Pane>,
    /// Its panes have heights set by hand, instead of those of their contents.
    pub sized: bool,
    /// Which controls are in its groups, and what is different about them.
    #[serde(skip_serializing_if = "Placing::is_empty")]
    pub controls: Placing,
}

impl Arrangement {
    /// Takes what a page has out of what somebody passed on, and leaves out
    /// the rest. `panes` are those of the page.
    pub fn received(value: &Value, context: Context, panes: &[Pane]) -> Self {
        let texts = |name: &str| {
            let texts = value[name].as_array().into_iter().flatten();
            let texts = texts.filter_map(Value::as_str).filter(|text| is_key(text));
            texts.take(MOST_GROUPS).map(str::to_owned).collect()
        };
        let hidden = |pane: &&Pane| {
            let hidden = value["panes"].as_array().into_iter().flatten();
            let mut hidden = hidden.filter_map(|other| Pane::deserialize(other).ok());
            hidden.any(|other| other == **pane)
        };
        Self {
            order: texts("order"),
            hidden: texts("hidden"),
            panes: panes.iter().filter(hidden).copied().collect(),
            sized: value["sized"].as_bool().unwrap_or_default(),
            controls: Placing::received(&value["controls"], |id| {
                controls::find(context, id).is_some()
            }),
        }
    }

    pub fn is_hidden(&self, group: &str) -> bool {
        self.hidden.iter().any(|other| other == group)
    }

    pub fn hidden_groups(&self) -> impl Iterator<Item = &str> {
        self.hidden.iter().map(String::as_str)
    }

    pub fn hidden_panes(&self) -> &[Pane] {
        &self.panes
    }

    pub fn show_group(&mut self, group: &str, shown: bool) {
        self.hidden.retain(|other| other != group);
        if !shown {
            self.hidden.push(group.into());
        }
    }

    pub fn show_pane(&mut self, pane: Pane, shown: bool) {
        self.panes.retain(|other| *other != pane);
        if !shown {
            self.panes.push(pane);
        }
    }

    /// Whether somebody put a group where it is.
    pub fn is_placed(&self, group: &str) -> bool {
        self.order.iter().any(|other| other == group)
    }

    /// Puts `groups`, which come in their default order, in the user's.
    pub fn sort<T>(&self, mut groups: Vec<T>, name: impl Fn(&T) -> &str) -> Vec<T> {
        let places: Vec<usize> = {
            let names: Vec<_> = groups.iter().map(&name).collect();
            let order = self.ordered(&names);
            let place = |name: &&str| order.iter().position(|other| other == name);
            (names.iter())
                .map(|name| place(name).unwrap_or(usize::MAX))
                .collect()
        };
        let mut placed: Vec<_> = places.into_iter().zip(groups.drain(..)).collect();
        placed.sort_by_key(|(place, _)| *place);
        placed.into_iter().map(|(_, group)| group).collect()
    }

    fn ordered<'a>(&self, names: &[&'a str]) -> Vec<&'a str> {
        let mut order: Vec<&str> = (self.order.iter())
            .filter_map(|known| names.iter().copied().find(|name| name == known))
            .collect();
        for (index, name) in names.iter().enumerate() {
            if order.contains(name) {
                continue;
            }
            let after = (index.checked_sub(1).and_then(|before| names.get(before)))
                .and_then(|before| order.iter().position(|other| other == before));
            order.insert(after.map_or(0, |after| after + 1), name);
        }
        order
    }

    /// Moves a group next to another one of `names`, the groups beside each
    /// other in their default order. Returns whether that changed anything.
    pub fn move_group(&mut self, names: &[&str], group: &str, target: &str, before: bool) -> bool {
        let old = self.ordered(names);
        let mut new = old.clone();
        let Some(from) = new.iter().position(|name| *name == group) else {
            return false;
        };
        let moved = new.remove(from);
        let Some(to) = new.iter().position(|name| *name == target) else {
            return false;
        };
        new.insert(if before { to } else { to + 1 }, moved);
        if new == old {
            return false;
        }
        // Groups of the page's other panes stay known.
        self.order.retain(|other| !names.contains(&other.as_str()));
        self.order.extend(new.into_iter().map(String::from));
        true
    }
}

/// The arrangement of every page that isn't as it comes.
#[derive(Clone, Debug, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Arrangements {
    pages: BTreeMap<String, Arrangement>,
}

impl Arrangements {
    pub fn load() -> Result<Self> {
        config::load(FILE)
    }

    pub fn save(&self) -> Result<()> {
        config::save(FILE, self)
    }

    /// How a page is, if it isn't as it comes.
    pub fn get(&self, context: Context) -> Option<&Arrangement> {
        self.pages.get(&key(context))
    }

    pub fn page(&self, context: Context) -> Arrangement {
        self.get(context).cloned().unwrap_or_default()
    }

    pub fn set(&mut self, context: Context, page: Arrangement) {
        if page == Arrangement::default() {
            self.pages.remove(&key(context));
        } else {
            self.pages.insert(key(context), page);
        }
    }

    pub fn edit<T>(&mut self, context: Context, edit: impl FnOnce(&mut Arrangement) -> T) -> T {
        let mut page = self.page(context);
        let result = edit(&mut page);
        self.set(context, page);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::{Arrangement, Arrangements, Context, Pane};
    use crate::{domain::Section, workspace::ControlPane};
    use veyveytool_games::Game;

    const NAMES: [&str; 4] = ["Survive", "Infinite", "Stealth", "Damage"];

    fn sorted(page: &Arrangement, names: &[&'static str]) -> Vec<&'static str> {
        page.sort(names.to_vec(), |name| name)
    }

    #[test]
    fn a_group_goes_next_to_the_one_it_is_dropped_at() {
        let mut page = Arrangement::default();
        assert_eq!(sorted(&page, &NAMES), NAMES);
        assert!(page.move_group(&NAMES, "Damage", "Infinite", true));
        assert_eq!(
            sorted(&page, &NAMES),
            ["Survive", "Damage", "Infinite", "Stealth"]
        );
        assert!(!page.move_group(&NAMES, "Damage", "Survive", false));
        assert!(!page.move_group(&NAMES, "Damage", "Damage", false));
        assert!(!page.move_group(&NAMES, "Damage", "Torrent", false));
        assert!(page.move_group(&NAMES, "Survive", "Stealth", false));
        assert_eq!(
            sorted(&page, &NAMES),
            ["Damage", "Infinite", "Stealth", "Survive"]
        );
    }

    #[test]
    fn groups_of_a_later_version_come_after_their_neighbor() {
        let mut page = Arrangement::default();
        page.move_group(&NAMES, "Damage", "Survive", true);
        let now = ["New", "Survive", "Infinite", "Newer", "Stealth", "Damage"];
        assert_eq!(
            sorted(&page, &now),
            ["New", "Damage", "Survive", "Infinite", "Newer", "Stealth"]
        );
        // Moving those of one pane keeps the order in the others.
        page.move_group(&["Heal", "Position"], "Position", "Heal", true);
        assert_eq!(sorted(&page, &["Heal", "Position"]), ["Position", "Heal"]);
        assert_eq!(sorted(&page, &NAMES)[0], "Damage");
    }

    #[test]
    fn pages_are_kept_only_while_they_differ() {
        let context = Context {
            game: Game::EldenRing,
            section: Section::Player,
        };
        let stats = Pane::Control(ControlPane::Stats);
        let mut pages = Arrangements::default();
        pages.edit(context, |page| {
            page.show_group("Torrent", false);
            page.show_pane(stats, false);
        });
        let text = toml::to_string(&pages).unwrap();
        let read: Arrangements = toml::from_str(&text).unwrap();
        assert!(read.page(context).is_hidden("Torrent"));
        assert_eq!(read.page(context).hidden_panes(), [stats]);
        pages.edit(context, |page| {
            page.show_group("Torrent", true);
            page.show_pane(stats, true);
        });
        assert!(pages.pages.is_empty());
    }
}
