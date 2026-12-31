//! Which screen Home is, and what was used last, to go on with it.
use crate::{
    config,
    custom::Workspaces,
    maps::{AnnotationTarget, GameEdition},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const FILE: &str = "home.toml";

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Screen {
    /// A run to pick, with everything set up for it.
    #[default]
    Runs,
    /// What was used last.
    Recent,
    /// A workspace.
    Workspace,
    /// A boss to pick, with everything there is for it.
    Bosses,
    /// Everything in one list, for the keyboard.
    Launcher,
}

impl Screen {
    pub const ALL: [Self; 5] = [
        Self::Runs,
        Self::Recent,
        Self::Workspace,
        Self::Bosses,
        Self::Launcher,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Runs => "Runs",
            Self::Recent => "Carry on",
            Self::Workspace => "Workspace",
            Self::Bosses => "Bosses",
            Self::Launcher => "Launcher",
        }
    }
}

/// A workspace by its number, which the app writes, or by its name.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum Chosen {
    Number(u64),
    Name(String),
}

impl Chosen {
    /// The id of the workspace, for `game` if several have the name.
    pub fn find(&self, workspaces: &Workspaces, game: &str) -> Option<u64> {
        let name = match self {
            Self::Number(id) => return workspaces.get(*id).map(|workspace| workspace.id),
            Self::Name(name) => name,
        };
        let named = || workspaces.entries.iter().filter(|it| it.name == *name);
        let own = named().find(|it| it.game.as_deref() == Some(game));
        own.or_else(|| named().next()).map(|it| it.id)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case")]
pub struct Home {
    pub screen: Screen,
    /// Setting up a run loads the save of its split.
    pub loads_save: bool,
    /// The workspaces that are Home, by the id of the game.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[schemars(schema_with = "crate::settings::by_game::<Chosen>")]
    pub workspaces: BTreeMap<String, Chosen>,
    /// What is always at the top of the launcher.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<Thing>,
}

impl Default for Home {
    fn default() -> Self {
        Self {
            screen: Screen::default(),
            loads_save: true,
            workspaces: BTreeMap::new(),
            pinned: Vec::new(),
        }
    }
}

impl Home {
    pub fn load() -> anyhow::Result<Self> {
        config::load(FILE)
    }

    pub fn save(&self) -> anyhow::Result<()> {
        config::save(FILE, self)
    }

    fn name_workspaces(&mut self, all: &Workspaces) {
        (self.workspaces).retain(|game, chosen| {
            let Chosen::Number(id) = *chosen else {
                return true;
            };
            // One that's gone is none.
            let Some(workspace) = all.get(id) else {
                return false;
            };
            let named = Chosen::Name(workspace.name.clone());
            if named.find(all, game) == Some(id) {
                *chosen = named;
            }
            true
        });
    }

    pub fn toggle_pin(&mut self, thing: Thing) {
        let before = self.pinned.len();
        self.pinned.retain(|pinned| *pinned != thing);
        if self.pinned.len() == before {
            self.pinned.push(thing);
        }
    }
}

/// With the names of the workspaces, where they mean the same one.
pub(crate) fn to_export() -> anyhow::Result<toml::Table> {
    let mut home = Home::load()?;
    if !home.workspaces.is_empty() {
        home.name_workspaces(&crate::custom::load()?);
    }
    Ok(toml::Table::try_from(home)?)
}

/// A save by where it is, as its number is another one after a restart.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
pub struct SavePlace {
    /// Id of the game.
    pub game: String,
    pub profile: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Note {
    Workspace(u64),
    /// In a game, by the note's number.
    Strategy(String, u64),
    /// On a map, in the notes with this number.
    Place(GameEdition, u64, AnnotationTarget),
    Save(SavePlace),
    Split {
        run: String,
        split: String,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Thing {
    Run(String),
    Workspace(u64),
    Save(SavePlace),
    Note(Note),
    Boss {
        /// Id of the game.
        game: String,
        /// Tells it from others with its name.
        key: String,
        name: String,
    },
}

impl Thing {
    fn is_like(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Used {
    pub thing: Thing,
    /// Unix time in milliseconds.
    pub at_ms: u64,
}

/// What was used, the last first.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Recent(Vec<Used>);

/// How many of a kind are remembered.
const KEPT: usize = 8;

impl Recent {
    /// Notes that `thing` is used now. `false` if it already was the last one
    /// of its kind that was used.
    pub fn add(&mut self, thing: Thing, at_ms: u64) -> bool {
        let is_news = self.last(&thing) != Some(&thing);
        self.0.retain(|used| used.thing != thing);
        self.0.insert(0, Used { thing, at_ms });
        let mut before: Vec<Used> = Vec::new();
        for used in std::mem::take(&mut self.0) {
            let alike = before.iter().filter(|one| one.thing.is_like(&used.thing));
            if alike.count() < KEPT {
                before.push(used);
            }
        }
        self.0 = before;
        is_news
    }

    /// The last thing of the same kind.
    fn last(&self, like: &Thing) -> Option<&Thing> {
        let mut things = self.0.iter().map(|used| &used.thing);
        things.find(|thing| thing.is_like(like))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Used> {
        self.0.iter()
    }
}

/// How long ago something was, in as few words as possible.
pub fn ago(at_ms: u64, now_ms: u64) -> String {
    let minutes = now_ms.saturating_sub(at_ms) / 60_000;
    let (count, unit) = match minutes {
        0 => return "just now".into(),
        1..60 => (minutes, "minute"),
        60..1440 => (minutes / 60, "hour"),
        1440..2880 => return "yesterday".into(),
        _ => (minutes / 1440, "day"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_used_again_comes_first_once() {
        let mut recent = Recent::default();
        assert!(recent.add(Thing::Workspace(1), 1));
        assert!(recent.add(Thing::Workspace(2), 2));
        assert!(!recent.add(Thing::Workspace(2), 3));
        assert!(recent.add(Thing::Run("any%".into()), 4));
        assert!(recent.add(Thing::Workspace(1), 5));
        let things: Vec<_> = recent.iter().map(|used| &used.thing).collect();
        assert_eq!(
            things,
            [
                &Thing::Workspace(1),
                &Thing::Run("any%".into()),
                &Thing::Workspace(2)
            ]
        );
    }

    #[test]
    fn many_of_a_kind_do_not_push_out_the_others() {
        let mut recent = Recent::default();
        recent.add(Thing::Run("any%".into()), 0);
        for id in 0..50 {
            recent.add(Thing::Workspace(id), id);
        }
        assert_eq!(recent.iter().count(), KEPT + 1);
        assert_eq!(
            recent.iter().last().map(|used| &used.thing),
            Some(&Thing::Run("any%".into()))
        );
    }

    #[test]
    fn times_are_told_in_one_unit() {
        let minute = 60_000;
        assert_eq!(ago(5, 10), "just now");
        assert_eq!(ago(10, 5), "just now");
        assert_eq!(ago(0, minute), "1 minute ago");
        assert_eq!(ago(0, 59 * minute), "59 minutes ago");
        assert_eq!(ago(0, 125 * minute), "2 hours ago");
        assert_eq!(ago(0, 30 * 60 * minute), "yesterday");
        assert_eq!(ago(0, 24 * 60 * 9 * minute), "9 days ago");
    }

    #[test]
    fn an_older_file_keeps_the_defaults_for_the_rest() {
        let mut home: Home = toml::from_str("screen = \"launcher\"").unwrap();
        assert_eq!(home.screen, Screen::Launcher);
        assert!(home.loads_save);
        home.toggle_pin(Thing::Run("any%".into()));
        home.toggle_pin(Thing::Boss {
            game: "er".into(),
            key: "c2120:Malenia".into(),
            name: "Malenia".into(),
        });
        home.toggle_pin(Thing::Workspace(3));
        home.toggle_pin(Thing::Run("any%".into()));
        assert_eq!(home.pinned.len(), 2);
        home.workspaces.insert("er".into(), Chosen::Number(3));
        home.workspaces
            .insert("ds3".into(), Chosen::Name("Main".into()));
        let again: Home = toml::from_str(&toml::to_string(&home).unwrap()).unwrap();
        assert_eq!(again, home);
    }

    #[test]
    fn workspaces_are_written_by_name_where_it_says_which() {
        let mut all = Workspaces::default();
        let ids = [Some("er"), Some("ds3"), Some("er"), None].map(|game| {
            let id = all.create(game.map(str::to_owned));
            all.get_mut(id).unwrap().name = "Main".into();
            id
        });
        let name = Chosen::Name("Main".into());
        assert_eq!(name.find(&all, "ds3"), Some(ids[1]));
        assert_eq!(name.find(&all, "bb"), Some(ids[0]));
        let mut home = Home::default();
        for (game, id) in [("er", ids[0]), ("ds3", ids[1]), ("bb", ids[3]), ("ds2", 99)] {
            home.workspaces.insert(game.into(), Chosen::Number(id));
        }
        home.workspaces
            .insert("ds1".into(), Chosen::Name("From Lua".into()));
        home.name_workspaces(&all);
        let left: Vec<_> = home.workspaces.into_iter().collect();
        let expected = [
            ("bb", Chosen::Number(ids[3])),
            ("ds1", Chosen::Name("From Lua".into())),
            ("ds3", name.clone()),
            ("er", name),
        ];
        assert_eq!(
            left,
            expected.map(|(game, chosen)| (game.to_owned(), chosen))
        );
    }
}
