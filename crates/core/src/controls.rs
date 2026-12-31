//! The controls of the pages by ids that stay the same, and where each one is
//! after somebody rearranged a page.
use crate::{
    arrangement::Arrangement,
    catalog, custom,
    domain::Section,
    groups::{self, grouped},
    route::game_id,
    workspace::{Context, ControlPane},
};
use std::sync::{Arc, OnceLock};
use veyveytool_games::{Command, Game};
use veyveytool_icons::Thing;
use veyveytool_placing::{Given, Item, Own};

/// The pages with controls.
pub const PAGES: [Section; 5] = [
    Section::Player,
    Section::Target,
    Section::Utility,
    Section::Events,
    Section::AttachOptions,
];

/// The page a key of [`crate::presets::key`] is of, if it has controls.
pub fn page_of(key: &str) -> Option<Context> {
    let pages = custom::GAMES.into_iter().flat_map(|game| {
        let page = move |section| Context { game, section };
        PAGES.into_iter().map(page)
    });
    pages
        .filter(|page| !catalog::controls(page.game, page.section).is_empty())
        .find(|page| crate::presets::key(*page) == key)
}

/// The groups of numbers have no title of their own.
pub const ATTRIBUTES: &str = "Attributes";
pub const VALUES: &str = "Values";

/// A control of a game.
pub struct Known {
    pub section: Section,
    /// Its place on its page.
    pub index: usize,
    pub command: &'static Command,
    /// What it's called in files, the same in every version.
    id: String,
    /// The same on another page.
    path: String,
    /// What it's called on its page, and on others.
    names: [Arc<str>; 2],
    /// What its icon belongs to.
    pub thing: Thing,
}

impl Known {
    /// Whether it's the other one, or the same found again.
    pub fn is(&self, other: &Self) -> bool {
        (self.section, self.index) == (other.section, other.index)
    }

    /// Its id on a page: with the name of its own page, if that's another one.
    pub fn id_on(&self, page: Section) -> &str {
        if page == self.section {
            &self.id
        } else {
            &self.path
        }
    }

    pub fn is_switch(&self) -> bool {
        matches!(self.command, Command::Toggle(_))
    }

    /// Whether it happens once.
    pub fn is_press(&self) -> bool {
        matches!(self.command, Command::Unit(_))
    }

    pub fn is_number(&self) -> bool {
        !self.is_switch() && !self.is_press()
    }

    /// What it's called on a page: whole, if that's another one than its own.
    pub fn name_on(&self, page: Section) -> &Arc<str> {
        let [here, elsewhere] = &self.names;
        if page == self.section {
            here
        } else {
            elsewhere
        }
    }
}

/// What a control is called on its page and on others.
fn names(section: Section, command: &Command) -> [Arc<str>; 2] {
    let name = command.to_string();
    if section != Section::Target {
        let elsewhere = groups::plain_name(&name).map_or_else(|| spaced(&name), str::to_owned);
        return [name.into(), elsewhere.into()];
    }
    // On the target's page they are all the target's.
    let short = name.strip_prefix("Target ").unwrap_or(&name);
    [short.into(), format!("Target {short}").into()]
}

/// With a space before the number at its end.
fn spaced(name: &str) -> String {
    let text = name.trim_end_matches(|letter: char| letter.is_ascii_digit());
    let number = &name[text.len()..];
    if number.is_empty() || !text.ends_with(char::is_alphabetic) {
        return name.to_owned();
    }
    format!("{text} {number}")
}

fn slug(name: &str) -> String {
    let words = name.split(|letter: char| !letter.is_ascii_alphanumeric());
    let words: Vec<_> = (words.filter(|word| !word.is_empty()))
        .map(str::to_lowercase)
        .collect();
    words.join("-")
}

/// Whether a control of one page can be on the other. What happens on attaching
/// is only for its own page.
fn can_be_on(known: &Known, page: Section) -> bool {
    let is_apart = |section| section == Section::AttachOptions;
    known.section == page || !is_apart(known.section) && !is_apart(page)
}

/// Every control of a game.
pub fn all(game: Game) -> &'static [Known] {
    static ALL: [OnceLock<Vec<Known>>; custom::GAMES.len()] =
        [const { OnceLock::new() }; custom::GAMES.len()];
    let place = custom::GAMES.iter().position(|other| *other == game);
    let Some(known) = place.and_then(|place| ALL.get(place)) else {
        return &[];
    };
    known.get_or_init(|| {
        let of = |section: Section| {
            let controls = catalog::controls(game, section).iter().enumerate();
            controls.map(move |(index, command)| {
                let id = command
                    .key()
                    .map_or_else(|| slug(&command.to_string()), str::to_owned);
                let path = format!("{}/{id}", slug(section.label()));
                Known {
                    names: names(section, command),
                    thing: Thing::new("control", format_args!("{}/{path}", game_id(game))),
                    section,
                    index,
                    command,
                    id,
                    path,
                }
            })
        };
        PAGES.into_iter().flat_map(of).collect()
    })
}

/// The control with an id on a page.
pub fn find(context: Context, id: &str) -> Option<&'static Known> {
    all(context.game)
        .iter()
        .find(|known| known.id_on(context.section) == id && can_be_on(known, context.section))
}

/// Which panes of a page are shown together. What has no pane of its own is in
/// another one, so nothing is out of reach in older layouts and workspaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Beside {
    pub values: bool,
    pub actions: bool,
}

/// The panes with controls, in the order a page has them.
pub const PANES: [ControlPane; 4] = [
    ControlPane::Modifiers,
    ControlPane::Actions,
    ControlPane::Values,
    ControlPane::Stats,
];

fn pane_name(pane: ControlPane) -> &'static str {
    match pane {
        ControlPane::Actions => "actions",
        ControlPane::Values => "values",
        ControlPane::Stats => "stats",
        _ => "switches",
    }
}

/// The pane a group of one's own is in, or the one that stands in for it.
fn pane_named(name: &str, beside: Beside) -> ControlPane {
    match PANES.into_iter().find(|pane| pane_name(*pane) == name) {
        Some(ControlPane::Values) if !beside.values => pane_named("actions", beside),
        Some(ControlPane::Actions) if !beside.actions => ControlPane::Modifiers,
        pane => pane.unwrap_or(ControlPane::Modifiers),
    }
}

/// The pane a command is in, if there's one for it.
pub fn pane_of(command: &Command, section: Section, beside: Beside) -> Option<ControlPane> {
    let actions = beside.actions.then_some(ControlPane::Actions);
    match command {
        Command::Toggle(_) => Some(ControlPane::Modifiers),
        Command::Stat(_) => Some(ControlPane::Stats),
        // The buttons of a boss stand with its switches.
        Command::Unit(_) if section == Section::Events => {
            Some(actions.unwrap_or(ControlPane::Modifiers))
        }
        Command::Unit(_) => actions,
        _ if beside.values => Some(ControlPane::Values),
        _ => actions,
    }
}

/// A group as it is on a page nobody touched.
struct Default {
    pane: ControlPane,
    key: &'static str,
    controls: Vec<(&'static Known, Arc<str>)>,
}

fn defaults(context: Context, beside: Beside) -> Vec<Default> {
    let known = all(context.game).iter();
    let known: Vec<_> = known
        .filter(|known| known.section == context.section)
        .collect();
    let mut groups: Vec<Default> = Vec::new();
    for pane in PANES {
        let shown = (known.iter().copied())
            .filter(|known| pane_of(known.command, context.section, beside) == Some(pane));
        let (numbers, others): (Vec<_>, Vec<_>) = shown.partition(|known| known.is_number());
        let named = others.iter().map(|known| (known.index, known.command));
        for (key, placed) in grouped(context.section, named) {
            let controls = placed.into_iter().filter_map(|control| {
                let known = others.iter().find(|known| known.index == control.index)?;
                Some((*known, control.name.into()))
            });
            let controls = controls.collect();
            groups.push(Default {
                pane,
                key,
                controls,
            });
        }
        if !numbers.is_empty() {
            let is_stat = matches!(numbers[0].command, Command::Stat(_));
            groups.push(Default {
                pane,
                key: if is_stat { ATTRIBUTES } else { VALUES },
                controls: (numbers.into_iter())
                    .map(|known| (known, known.name_on(context.section).clone()))
                    .collect(),
            });
        }
    }
    groups
}

/// A group of a page.
#[derive(Clone)]
pub struct Group {
    pub pane: ControlPane,
    pub key: Arc<str>,
    /// What it's called, empty if it needs no name.
    pub title: Arc<str>,
    /// Somebody made it.
    pub is_own: bool,
    pub items: Vec<Shown>,
}

#[derive(Clone)]
pub enum Shown {
    Control(Placed),
    Heading(Arc<str>),
    Space,
}

#[derive(Clone)]
pub struct Placed {
    pub known: &'static Known,
    /// What it's called where it is.
    pub name: Arc<str>,
    pub own: Own,
}

/// What the page has in its groups by default, to change it.
fn with_given<T>(defaults: &[Default], page: Section, run: impl FnOnce(&[Given]) -> T) -> T {
    let ids: Vec<Vec<&str>> = (defaults.iter())
        .map(|group| {
            let controls = group.controls.iter();
            controls.map(|(known, _)| known.id_on(page)).collect()
        })
        .collect();
    let given: Vec<_> = (defaults.iter().zip(&ids))
        .map(|(group, ids)| Given {
            pane: pane_name(group.pane),
            key: group.key,
            ids,
        })
        .collect();
    run(&given)
}

/// Changes where the controls of a page are. `change` gets the groups as they
/// are now.
pub fn edit<T>(
    context: Context,
    page: &mut Arrangement,
    beside: Beside,
    change: impl FnOnce(&mut veyveytool_placing::Placing, &[veyveytool_placing::Group]) -> T,
) -> T {
    let defaults = defaults(context, beside);
    with_given(&defaults, context.section, |given| {
        let groups = (page.controls).groups(given, |id| find(context, id).is_some());
        let result = change(&mut page.controls, &groups);
        page.controls.tidy(given);
        result
    })
}

/// The name of a pane in the arrangement of a page, for a group in it.
pub fn name_of_pane(pane: ControlPane) -> &'static str {
    pane_name(pane)
}

/// The groups of a page with what's in them, in the user's order and with those
/// that are hidden.
pub fn groups(context: Context, page: &Arrangement, beside: Beside) -> Vec<Group> {
    let defaults = defaults(context, beside);
    let groups = with_given(&defaults, context.section, |given| {
        (page.controls).groups(given, |id| find(context, id).is_some())
    });
    let short = |key: &str, id: &str| {
        let group = defaults.iter().find(|group| group.key == key)?;
        let mut controls = group.controls.iter();
        controls
            .find(|(known, _)| known.id_on(context.section) == id)
            .map(|(_, name)| name.clone())
    };
    let shown = |key: &str, item: Item| {
        Some(match item {
            Item::Heading(text) => Shown::Heading(text.into()),
            Item::Space => Shown::Space,
            Item::Control(id) => {
                let known = find(context, &id)?;
                let own = page.controls.own(&id).cloned().unwrap_or_default();
                // Beside other controls it needs its whole name.
                let name = (own.name.as_deref().map(Arc::from))
                    .or_else(|| short(key, &id))
                    .unwrap_or_else(|| known.name_on(context.section).clone());
                Shown::Control(Placed { known, name, own })
            }
        })
    };
    let groups = groups.into_iter().map(|group| {
        let items = (group.items.into_iter())
            .filter_map(|item| shown(&group.key, item))
            .collect();
        let title = group.title.unwrap_or_else(|| {
            if group.is_own || is_quiet(&group.key) {
                String::new()
            } else {
                group.key.clone()
            }
        });
        Group {
            pane: pane_named(&group.pane, beside),
            title: title.into(),
            is_own: group.is_own,
            items,
            key: group.key.into(),
        }
    });
    let mut left: Vec<Group> = groups.collect();
    let mut sorted = Vec::with_capacity(left.len());
    for pane in PANES {
        let (of_pane, rest) = left.into_iter().partition(|group| group.pane == pane);
        left = rest;
        let mut of_pane: Vec<Group> = page.sort(of_pane, |group| &group.key);
        // Numbers stay below what they came after, until somebody moves them.
        let quiet =
            (of_pane.iter()).position(|group| is_quiet(&group.key) && !page.is_placed(&group.key));
        if let Some(quiet) = quiet {
            let group = of_pane.remove(quiet);
            let end = of_pane.iter().rposition(|group| !group.is_own);
            of_pane.insert(end.map_or(0, |end| end + 1), group);
        }
        sorted.append(&mut of_pane);
    }
    sorted
}

/// Whether a group needs no title: its numbers say what they are.
fn is_quiet(key: &str) -> bool {
    [ATTRIBUTES, VALUES].contains(&key)
}

/// The group a control of a page is in as it comes.
pub fn home_of(context: Context, known: &Known, beside: Beside) -> Option<&'static str> {
    let groups = defaults(context, beside);
    let has_it = |group: &Default| group.controls.iter().any(|(other, _)| other.is(known));
    groups
        .iter()
        .find(|group| has_it(group))
        .map(|group| group.key)
}

/// The controls that a page with these groups doesn't have.
pub fn absent_from(context: Context, groups: &[Group]) -> Vec<&'static Known> {
    let is_there = |known: &Known| {
        (groups.iter().flat_map(|group| &group.items))
            .any(|item| matches!(item, Shown::Control(placed) if placed.known.is(known)))
    };
    (all(context.game).iter())
        .filter(|known| can_be_on(known, context.section) && !is_there(known))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const ALL_PANES: Beside = Beside {
        values: true,
        actions: true,
    };

    fn contexts() -> impl Iterator<Item = Context> {
        (custom::GAMES.into_iter()).flat_map(|game| PAGES.map(|section| Context { game, section }))
    }

    fn named(context: Context, page: &Arrangement, key: &str) -> Vec<String> {
        let groups = groups(context, page, ALL_PANES);
        let group = groups.iter().find(|group| &*group.key == key);
        (group.into_iter().flat_map(|group| &group.items))
            .map(|item| match item {
                Shown::Control(placed) => placed.name.to_string(),
                Shown::Heading(text) => format!("# {text}"),
                Shown::Space => "---".into(),
            })
            .collect()
    }

    #[test]
    fn every_control_has_an_id_of_its_own() {
        for context in contexts() {
            let mut ids = HashSet::new();
            for known in all(context.game) {
                if !can_be_on(known, context.section) {
                    continue;
                }
                let id = known.id_on(context.section);
                assert!(ids.insert(id), "{:?}: {id} is there twice", context);
                assert!(!id.starts_with(['#', '-']) && !id.contains(' '), "{id}");
                assert!(std::ptr::eq(find(context, id).unwrap(), known));
            }
        }
    }

    #[test]
    fn every_control_is_in_one_group_whatever_is_open_beside_it() {
        for context in contexts() {
            let count = catalog::controls(context.game, context.section).len();
            for (values, actions) in [(true, true), (true, false), (false, true)] {
                let beside = Beside { values, actions };
                // There, buttons are beside switches of the same name.
                if actions && context.section == Section::Events {
                    continue;
                }
                let groups = defaults(context, beside);
                let keys: HashSet<_> = groups.iter().map(|group| group.key).collect();
                assert_eq!(
                    keys.len(),
                    groups.len(),
                    "{context:?}: a title is there twice"
                );
                let shown: usize = groups.iter().map(|group| group.controls.len()).sum();
                let without_pane = (catalog::controls(context.game, context.section).iter())
                    .filter(|command| pane_of(command, context.section, beside).is_none())
                    .count();
                assert_eq!(shown + without_pane, count, "{context:?}");
                assert!(context.section != Section::Events || without_pane == 0);
            }
        }
    }

    #[test]
    fn numbers_stay_below_the_groups_of_their_pane() {
        let context = Context {
            game: Game::EldenRing,
            section: Section::Utility,
        };
        let beside = Beside {
            values: false,
            actions: true,
        };
        let order = |page: &Arrangement| -> Vec<Arc<str>> {
            let groups = groups(context, page, beside).into_iter();
            let actions = groups.filter(|group| group.pane == ControlPane::Actions);
            actions.map(|group| group.key).collect()
        };
        let mut page = Arrangement::default();
        let before = order(&page);
        assert_eq!(&**before.last().unwrap(), VALUES);
        // As an earlier version kept it, which knew nothing of numbers.
        let known: Vec<&str> = before[..before.len() - 1]
            .iter()
            .map(|key| &**key)
            .collect();
        if let [first, .., last] = known[..] {
            page.move_group(&known, last, first, true);
        }
        assert_eq!(&**order(&page).last().unwrap(), VALUES);
        let all = order(&page);
        let all: Vec<&str> = all.iter().map(|key| &**key).collect();
        page.move_group(&all, VALUES, all[0], true);
        assert_eq!(&*order(&page)[0], VALUES);
    }

    #[test]
    fn a_control_has_its_whole_name_in_another_group() {
        let context = Context {
            game: Game::EldenRing,
            section: Section::Player,
        };
        let mut page = Arrangement::default();
        assert_eq!(named(context, &page, "Infinite")[0], "Stamina");
        let own = edit(context, &mut page, ALL_PANES, |placing, _| {
            placing.add_group("switches", "Mine")
        });
        let id = all(context.game)
            .iter()
            .find(|known| &**known.name_on(Section::Player) == "Infinite Stamina");
        let id = id.unwrap().id_on(context.section);
        let freeze = all(context.game)
            .iter()
            .find(|known| &**known.name_on(Section::Utility) == "Freeze World");
        let freeze = freeze.unwrap().id_on(context.section);
        assert!(freeze.starts_with("utility/"), "{freeze}");
        for id in [id, freeze] {
            edit(context, &mut page, ALL_PANES, |placing, groups| {
                assert!(placing.put(groups, id, &own, 0));
            });
        }
        assert_eq!(
            named(context, &page, &own),
            ["Freeze World", "Infinite Stamina"]
        );
        let absent = absent_from(context, &groups(context, &page, ALL_PANES));
        assert!(
            absent
                .iter()
                .all(|known| &**known.name_on(Section::Utility) != "Freeze World")
        );
        assert!(absent.iter().all(|known| known.section != Section::Player));
        // Everything is kept, and read again.
        let text = toml::to_string(&page).unwrap();
        let again: Arrangement = toml::from_str(&text).unwrap();
        assert_eq!(again, page);
        assert_eq!(
            named(context, &again, &own),
            ["Freeze World", "Infinite Stamina"]
        );
    }

    #[test]
    fn names_on_other_pages_read_well() {
        let name = |here: &str| {
            let mut known = all(Game::DarkSouls1).iter();
            let known = known.find(|known| &**known.name_on(known.section) == here);
            known.map(|known| known.name_on(Section::Events).to_string())
        };
        assert_eq!(name("Rtsr").as_deref(), Some("RTSR"));
        assert_eq!(
            name("Break Right Hand1").as_deref(),
            Some("Break Right Hand 1")
        );
        assert_eq!(spaced("Rune Arc"), "Rune Arc");
        assert_eq!(spaced("7"), "7");
    }
}
