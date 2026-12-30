//! Workspaces from `init.lua`, by their names.
use super::{CustomWorkspace, GAMES, Slot, Workspaces};
use crate::{
    config,
    domain::Section,
    route::game_id,
    settings::Part,
    workspace::{Context, Feature},
};
use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::OnceLock};
use veyveytool_games::Game;
use veyveytool_workspaces::{Canvas, GIVEN, layout::Layout};

pub const PART: Part = Part::without_file::<BTreeMap<String, Written>>("workspaces").checked(check);

/// A workspace as it's in Lua, where the name is before it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Written {
    /// A share code, for everything that isn't set besides it.
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<String>,
    /// The game it's for, or every one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "crate::settings::game")]
    game: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    run: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    /// The name of an icon.
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    /// What its notes start with. They're yours once you change them.
    #[serde(skip_serializing_if = "Option::is_none")]
    notes: Option<String>,
    /// Its columns from left to right, each with panes from top to bottom.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schemars(schema_with = "columns")]
    panes: Vec<Vec<String>>,
}

/// Every pane by its name, like `player/stats` or, for a game that isn't the
/// one of the workspace, `elden-ring/player/stats`.
fn panes() -> &'static [(String, Option<Game>, Slot)] {
    static PANES: OnceLock<Vec<(String, Option<Game>, Slot)>> = OnceLock::new();
    PANES.get_or_init(|| {
        let mut all = vec![
            ("notes".to_owned(), None, Slot::Notes),
            ("saves".to_owned(), None, Slot::Saves),
            ("hits".to_owned(), None, Slot::Hits),
        ];
        for game in GAMES {
            for section in Section::ALL {
                let is_page = !matches!(section, Section::Help | Section::Diagnostics);
                if !is_page || !section.available(game) {
                    continue;
                }
                let context = Context { game, section };
                for pane in Feature::new(context).default_layout().values() {
                    let name = format!("{}/{}", word(section.label()), word(pane.label()));
                    all.push((name, Some(game), Slot::pane(context, pane)));
                }
            }
        }
        all
    })
}

/// `Bosses & AI` as `bosses-ai`.
fn word(label: &str) -> String {
    let words = label.split(|c: char| !c.is_alphanumeric());
    let words = words.filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join("-").to_lowercase()
}

fn columns(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let mut names: Vec<_> = panes().iter().map(|(name, ..)| name.clone()).collect();
    let with_game = panes().iter().filter_map(|(name, game, _)| {
        let game = game_id((*game)?);
        Some(format!("{game}/{name}"))
    });
    names.extend(with_game);
    let mut seen = std::collections::HashSet::new();
    names.retain(|name| seen.insert(name.clone()));
    let column = schemars::json_schema!({
        "type": "array", "items": { "type": "string", "enum": names }
    });
    schemars::json_schema!({ "type": "array", "items": column })
}

/// The pane with this name in a workspace for `game`.
fn slot(name: &str, game: Option<&str>) -> Result<Slot> {
    let (of, own) = GAMES
        .into_iter()
        .find_map(|game| Some((game, name.strip_prefix(game_id(game))?.strip_prefix('/')?)))
        .map_or((None, name), |(game, name)| (Some(game), name));
    let game = of.or_else(|| GAMES.into_iter().find(|of| Some(game_id(*of)) == game));
    let mut named = panes().iter().filter(|(known, ..)| known == own).peekable();
    ensure!(named.peek().is_some(), "There's no pane {name:?}");
    let found = named.find(|(_, of, _)| of.is_none() || *of == game);
    let slot = found.map(|(.., slot)| *slot);
    slot.ok_or_else(|| match game {
        Some(game) => anyhow!("{game} has no pane {own:?}"),
        None => anyhow!("{name:?} needs a game before it, like \"elden-ring/{name}\""),
    })
}

/// Next to each other, or below each other, all as big.
fn in_a_row(horizontal: bool, parts: Vec<Layout<Slot>>) -> Option<Layout<Slot>> {
    let mut parts = parts.into_iter().rev();
    let last = parts.next()?;
    Some(parts.zip(2_u8..).fold(last, |b, (a, count)| Layout::Split {
        horizontal,
        ratio: 1. / f32::from(count),
        a: Box::new(a),
        b: Box::new(b),
    }))
}

/// The same for the same name, so that what's kept for it stays with it.
fn id(name: &str) -> u64 {
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    GIVEN + hash % GIVEN
}

impl Written {
    fn read(&self, name: &str) -> Result<CustomWorkspace> {
        let mut one = Workspaces::default();
        let at = match &self.code {
            Some(code) => one.import(code)?,
            None => one.create(None),
        };
        let Some(mut workspace) = one.entries.into_iter().find(|entry| entry.id == at) else {
            return Err(anyhow!("There's nothing in it"));
        };
        workspace.id = id(name);
        name.clone_into(&mut workspace.name);
        if self.game.is_some() {
            workspace.game.clone_from(&self.game);
        }
        if !self.tags.is_empty() {
            workspace.tags.clone_from(&self.tags);
        }
        if self.icon.is_some() {
            workspace.glyph.clone_from(&self.icon);
        }
        for (kept, set) in [
            (&mut workspace.run, &self.run),
            (&mut workspace.category, &self.category),
            (&mut workspace.notes, &self.notes),
        ] {
            if let Some(set) = set {
                kept.clone_from(set);
            }
        }
        if !self.panes.is_empty() {
            let game = workspace.game.as_deref();
            let columns = self.panes.iter().map(|names| {
                let panes = names.iter().map(|name| {
                    let value = slot(name, game)?;
                    Ok(Layout::Pane { value })
                });
                Ok(in_a_row(true, panes.collect::<Result<_>>()?))
            });
            let columns: Vec<_> = columns.collect::<Result<_>>()?;
            let layout = in_a_row(false, columns.into_iter().flatten().collect());
            if let Some(layout) = &layout {
                layout.validate()?;
            }
            workspace.layout = layout;
            workspace.canvas = Canvas::default();
        }
        Ok(workspace)
    }
}

/// What's wrong with workspaces in Lua, if anything.
fn check(workspaces: toml::Table) -> Result<(), String> {
    let workspaces: BTreeMap<String, Written> =
        (workspaces.try_into()).map_err(|error: toml::de::Error| error.message().to_owned())?;
    for (name, workspace) in workspaces {
        workspace.read(&name).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// The workspaces of a layer.
fn written(layer: &config::Layer) -> Vec<CustomWorkspace> {
    let workspaces = layer.part(PART.name()).cloned().unwrap_or_default();
    let workspaces: BTreeMap<String, Written> = workspaces.try_into().unwrap_or_default();
    let workspaces = workspaces.iter().map(|(name, it)| it.read(name));
    workspaces.filter_map(Result::ok).collect()
}

/// Where a workspace is set, if it is.
pub fn place(id: u64) -> Option<String> {
    if id < GIVEN {
        return None;
    }
    let layer = config::layer();
    let mut names = layer.part(PART.name())?.keys();
    let name = names.find(|name| self::id(name) == id)?;
    let place = layer.place(&format!("{}.{name}", PART.name()));
    place.map(str::to_owned)
}

/// Puts the workspaces in Lua among the others, instead of those there were
/// `before`. Notes that were changed in the app stay.
pub fn add(workspaces: &mut Workspaces, before: &config::Layer) {
    let before = written(before);
    let own = |entry: &CustomWorkspace| {
        let was = before.iter().find(|was| was.id == entry.id);
        was.is_none_or(|was| has_own_notes(entry, was))
    };
    let layer = config::layer();
    let now = written(&layer);
    (workspaces.entries).retain(|entry| own(entry) || now.iter().any(|now| now.id == entry.id));
    for mut now in now {
        match workspaces.get_mut(now.id) {
            Some(entry) => {
                let was = before.iter().find(|was| was.id == now.id);
                if was.map_or(!entry.notes.is_empty(), |was| has_own_notes(entry, was)) {
                    now.notes = std::mem::take(&mut entry.notes);
                }
                now.image = entry.image.take();
                *entry = now;
            }
            None => workspaces.entries.push(now),
        }
    }
}

fn has_own_notes(entry: &CustomWorkspace, written: &CustomWorkspace) -> bool {
    !entry.notes.is_empty() && entry.notes != written.notes
}

/// Leaves out what will be read from Lua again.
pub(super) fn without(workspaces: &Workspaces) -> Workspaces {
    let written = written(&config::layer());
    let mut workspaces = workspaces.clone();
    workspaces.entries.retain(|entry| {
        let written = written.iter().find(|written| written.id == entry.id);
        written.is_none_or(|written| has_own_notes(entry, written) || entry.image.is_some())
    });
    workspaces
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<CustomWorkspace> {
        toml::from_str::<Written>(text).unwrap().read("Mine")
    }

    #[test]
    fn columns_have_panes_of_the_game_and_others() {
        let workspace = read(
            "game = 'elden-ring'\n\
             panes = [['player/stats', 'notes'], ['dark-souls-3/target/target-health']]",
        )
        .unwrap();
        let layout = workspace.layout.unwrap();
        let labels: Vec<_> = layout.values().into_iter().map(Slot::label).collect();
        assert_eq!(
            labels,
            ["Player · Stats", "Notes", "Target · Target health"]
        );
        let games = layout.values().into_iter().filter_map(Slot::context);
        let games: Vec<_> = games.map(|(context, _)| context.game).collect();
        assert_eq!(games, [Game::EldenRing, Game::DarkSouls3]);
        assert!(matches!(
            layout,
            Layout::Split {
                horizontal: false,
                ..
            }
        ));
        assert!(workspace.id >= GIVEN);
    }

    #[test]
    fn panes_that_do_not_exist_are_told() {
        let wrong = |text: &str| read(text).unwrap_err().to_string();
        assert!(wrong("panes = [['player/stats']]").contains("needs a game"));
        assert!(wrong("panes = [['player/statz']]").contains("no pane"));
        assert!(wrong("panes = [['notes', 'notes']]").contains("twice"));
        assert!(wrong("code = 'vey1:nope'").contains("share code"));
    }

    #[test]
    fn every_pane_has_a_name_of_its_own() {
        for (name, game, slot) in panes() {
            let game = game.map(game_id);
            assert_eq!(super::slot(name, game).unwrap(), *slot, "{name}");
        }
    }

    #[test]
    fn a_share_code_can_be_used() {
        let mut friend = Workspaces::default();
        let id = friend.create(Some("bloodborne".into()));
        friend.add(id, Slot::Hits);
        let code = friend.export(id).unwrap();
        let workspace = read(&format!("code = '{code}'\nrun = 'Any%'")).unwrap();
        assert_eq!(workspace.game.as_deref(), Some("bloodborne"));
        assert_eq!(
            (workspace.name.as_str(), workspace.run.as_str()),
            ("Mine", "Any%")
        );
        assert_eq!(workspace.layout.unwrap().values(), [Slot::Hits]);
    }

    #[test]
    fn changed_notes_are_kept() {
        let written = read("notes = 'Start'").unwrap();
        let mut changed = written.clone();
        assert!(!has_own_notes(&changed, &written));
        changed.notes = "Mine".into();
        assert!(has_own_notes(&changed, &written));
    }
}
