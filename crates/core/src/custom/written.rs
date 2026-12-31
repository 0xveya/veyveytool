//! Workspaces from `init.lua`, by their names.
use super::{Canvas, CustomWorkspace, Frame, GAMES, Slot, Workspaces};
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
use veyveytool_workspaces::{GIVEN, layout::Layout};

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
    /// How wide the columns are, compared with each other.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    widths: Vec<f32>,
    /// How high the panes of each column are, compared with each other.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    heights: Vec<Vec<f32>>,
    /// Panes that are anywhere instead of in columns.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    canvas: Vec<Spot>,
    /// How big the canvas is shown, where 1 is as it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    zoom: Option<f32>,
}

/// Where a pane is on a canvas.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Spot {
    #[schemars(schema_with = "pane")]
    pane: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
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

fn pane(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let mut names: Vec<_> = panes().iter().map(|(name, ..)| name.clone()).collect();
    let with_game = panes().iter().filter_map(|(name, game, _)| {
        let game = game_id((*game)?);
        Some(format!("{game}/{name}"))
    });
    names.extend(with_game);
    let mut seen = std::collections::HashSet::new();
    names.retain(|name| seen.insert(name.clone()));
    schemars::json_schema!({ "type": "string", "enum": names })
}

fn columns(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let column = schemars::json_schema!({ "type": "array", "items": pane(generator) });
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

/// Next to each other, or below each other, as big as `sizes` say.
fn in_a_row(
    horizontal: bool,
    parts: Vec<Layout<Slot>>,
    sizes: &[f32],
) -> Result<Option<Layout<Slot>>> {
    let sizes = match sizes {
        [] => &vec![1.; parts.len()],
        sizes => sizes,
    };
    let is_right = sizes.iter().all(|size| size.is_finite() && *size > 0.);
    ensure!(
        is_right && sizes.len() == parts.len(),
        "{} needs a number above 0 for each of the {}",
        if horizontal { "heights" } else { "widths" },
        if horizontal {
            "panes in a column"
        } else {
            "columns"
        },
    );
    let mut parts = parts.into_iter().zip(sizes).rev();
    let Some((last, size)) = parts.next() else {
        return Ok(None);
    };
    let (all, _) = parts.fold((last, *size), |(b, rest), (a, size)| {
        let split = Layout::Split {
            horizontal,
            ratio: size / (size + rest),
            a: Box::new(a),
            b: Box::new(b),
        };
        (split, size + rest)
    });
    Ok(Some(all))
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
        if !self.panes.is_empty() || !self.canvas.is_empty() {
            workspace.layout = self.layout(workspace.game.as_deref())?;
            workspace.canvas = self.canvas(workspace.game.as_deref())?;
        }
        if let Some(zoom) = self.zoom {
            workspace.canvas.set_zoom(zoom);
        }
        Ok(workspace)
    }

    fn layout(&self, game: Option<&str>) -> Result<Option<Layout<Slot>>> {
        // Next to each other, for when it isn't a canvas anymore.
        let spots: Vec<_> = self.canvas.iter().map(|it| vec![it.pane.clone()]).collect();
        let columns = match self.panes.as_slice() {
            [] => spots.as_slice(),
            panes => panes,
        };
        ensure!(
            self.heights.len() <= columns.len(),
            "heights has more columns than there are"
        );
        let columns = columns.iter().enumerate().map(|(at, names)| {
            let panes = names.iter().map(|name| {
                let value = slot(name, game)?;
                Ok(Layout::Pane { value })
            });
            let heights = self.heights.get(at).map_or(&[][..], Vec::as_slice);
            in_a_row(true, panes.collect::<Result<_>>()?, heights)?
                .ok_or_else(|| anyhow!("There's a column without panes"))
        });
        let layout = in_a_row(false, columns.collect::<Result<_>>()?, &self.widths)?;
        if let Some(layout) = &layout {
            layout.validate()?;
        }
        Ok(layout)
    }

    fn canvas(&self, game: Option<&str>) -> Result<Canvas> {
        let mut canvas = Canvas {
            enabled: !self.canvas.is_empty(),
            ..Canvas::default()
        };
        for Spot { pane, x, y, w, h } in &self.canvas {
            canvas.set_frame(Frame {
                slot: slot(pane, game)?,
                x: *x,
                y: *y,
                w: *w,
                h: *h,
            });
        }
        Ok(canvas)
    }
}

/// Whether nobody would see a difference between where the panes are.
fn is_arranged_like(one: &CustomWorkspace, other: &CustomWorkspace) -> bool {
    let slots = |of: &CustomWorkspace| of.layout.as_ref().map(Layout::values);
    // Each pane's part of the width and the height.
    fn areas(layout: &Layout<Slot>, (w, h): (f32, f32), all: &mut Vec<[f32; 2]>) {
        match layout {
            Layout::Pane { .. } => all.push([w, h]),
            Layout::Split {
                horizontal,
                ratio,
                a,
                b,
            } => {
                let part = |by| {
                    if *horizontal {
                        (w, h * by)
                    } else {
                        (w * by, h)
                    }
                };
                areas(a, part(*ratio), all);
                areas(b, part(1. - ratio), all);
            }
        }
    }
    let sizes = |of: &CustomWorkspace| {
        let mut all = Vec::new();
        if of.canvas.enabled {
            let frames = of.canvas.frames_for(&slots(of).unwrap_or_default());
            all.extend(frames.iter().flat_map(|it| [[it.x, it.y], [it.w, it.h]]));
        } else if let Some(layout) = &of.layout {
            areas(layout, (1000., 1000.), &mut all);
        }
        all
    };
    let (sizes, others) = (sizes(one), sizes(other));
    one.canvas.enabled == other.canvas.enabled
        && slots(one) == slots(other)
        && sizes.len() == others.len()
        && (sizes.iter().flatten().zip(others.iter().flatten())).all(|(a, b)| (a - b).abs() < 0.6)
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
    uncover(workspaces, &before);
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
    // One with the same name is the same one, and gets what Lua can't say.
    workspaces.cover(|now, own| {
        now.image.clone_from(&own.image);
        now.run_id.clone_from(&own.run_id);
        now.save_id.clone_from(&own.save_id);
        if !own.notes.is_empty() {
            now.notes.clone_from(&own.notes);
        }
    });
}

/// Puts workspaces back that one of `written` stands in for, with the notes and
/// the picture that one got.
fn uncover(workspaces: &mut Workspaces, written: &[CustomWorkspace]) {
    let mut instead = Vec::new();
    workspaces.uncover(|now, own| {
        let start = written.iter().find(|written| written.id == now.id);
        let start = start.map_or("", |written| written.notes.as_str());
        if !own.notes.is_empty() || now.notes != start {
            own.notes.clone_from(&now.notes);
        }
        own.image.clone_from(&now.image);
        instead.push(now.id);
    });
    workspaces
        .entries
        .retain(|entry| !instead.contains(&entry.id));
}

fn has_own_notes(entry: &CustomWorkspace, written: &CustomWorkspace) -> bool {
    !entry.notes.is_empty() && entry.notes != written.notes
}

/// Leaves out what will be read from Lua again.
pub(super) fn without(workspaces: &Workspaces) -> Workspaces {
    let written = written(&config::layer());
    let is_moved = |entry: &CustomWorkspace| {
        let start = written.iter().find(|written| written.id == entry.id);
        start.is_some_and(|start| !is_arranged_like(entry, start))
    };
    if let Some(entry) = workspaces.entries.iter().find(|entry| is_moved(entry)) {
        place(entry.id).into_iter().for_each(config::is_changed);
    }
    let mut workspaces = workspaces.clone();
    uncover(&mut workspaces, &written);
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

    fn layout(text: &str) -> CustomWorkspace {
        read(&format!("game = 'elden-ring'\n{text}")).unwrap()
    }

    #[test]
    fn sizes_and_a_canvas_are_read() {
        let columns = layout(
            "panes = [['hits'], ['saves', 'notes']]\nwidths = [30, 70]\nheights = [[], [1, 3]]",
        );
        let pane = |value| Box::new(Layout::Pane { value });
        let right = Layout::Split {
            horizontal: true,
            ratio: 0.25,
            a: pane(Slot::Saves),
            b: pane(Slot::Notes),
        };
        let all = Layout::Split {
            horizontal: false,
            ratio: 0.3,
            a: pane(Slot::Hits),
            b: Box::new(right),
        };
        assert_eq!(columns.layout, Some(all));
        let canvas =
            layout("zoom = 0.5\ncanvas = [{ pane = 'notes', x = -120, y = 7, w = 520, h = 760 }]");
        assert!(canvas.canvas.enabled);
        assert_eq!(
            (canvas.canvas.zoom, canvas.canvas.frames[0].x),
            (0.5, -120.)
        );
        assert_eq!(canvas.layout.unwrap().values(), [Slot::Notes]);
    }

    #[test]
    fn wrong_sizes_are_told() {
        let wrong = |text: &str| {
            let text = format!("panes = [['notes'], ['hits', 'saves']]\n{text}");
            read(&text).unwrap_err().to_string()
        };
        assert!(wrong("widths = [1]").contains("each of the columns"));
        assert!(wrong("widths = [1, 0]").contains("above 0"));
        assert!(wrong("heights = [[], [1]]").contains("panes in a column"));
        assert!(wrong("heights = [[], [], []]").contains("more columns"));
    }

    #[test]
    fn one_with_the_name_of_a_stored_one_stands_in_for_it() {
        let mut store = Workspaces::default();
        let id = store.create(Some("elden-ring".into()));
        let own = store.get_mut(id).unwrap();
        own.name = "Mine".into();
        own.notes = "My notes".into();
        own.image = Some("a.png".into());
        let given = layout("panes = [['hits']]\nnotes = 'Start'");
        store.entries.push(given.clone());
        store.cover(|now, own| now.notes.clone_from(&own.notes));
        store.get_mut(id).unwrap().notes = "Changed".into();
        store.get_mut(id).unwrap().image = Some("b.png".into());
        uncover(&mut store, &[given]);
        assert_eq!(store.entries.len(), 1);
        let own = store.get(id).unwrap();
        assert_eq!((own.id, own.notes.as_str()), (id, "Changed"));
        assert_eq!(own.image.as_deref(), Some("b.png"));
        assert!(own.layout.is_none());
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
