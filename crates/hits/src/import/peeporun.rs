//! [peepoRun](https://github.com/cometpuppy/peeporun) has a TOML file per run
//! in its settings folder, and the counts of all of them in `save.toml`.
use super::{Design, Feed, Found, Set, Tool, best, count, game, text};
use crate::{Mark, Tally};
use anyhow::{Context, Result};
use serde::Deserialize;
use std::{collections::HashMap, fs, path::Path};
use veyveytool_runs::Run;

const PAGE: &str = "overlay.html";

#[derive(Default, Deserialize)]
#[serde(default)]
struct Preset {
    /// Only in the old file with all of them.
    id: String,
    game: String,
    category: String,
    splits: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Old {
    presets: Vec<Preset>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Save {
    last_preset: String,
    presets: HashMap<String, Counts>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Counts {
    current: Vec<State>,
    pb: Vec<State>,
    has_pb: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct State {
    hits: i64,
    beaten: bool,
}

pub fn read(folder: &Path) -> Result<Option<Found>> {
    let parse = |path: &Path| -> Result<Preset> {
        toml::from_str(&text(path)?).with_context(|| format!("{} can't be read", path.display()))
    };
    let mut files: Vec<_> = fs::read_dir(folder.join("presets"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "toml")
        })
        .collect();
    files.sort();
    let mut presets = Vec::new();
    for path in files {
        let id = path.file_stem().unwrap_or_default().to_string_lossy();
        presets.push(Preset {
            id: id.into_owned(),
            ..parse(&path)?
        });
    }
    let old = folder.join("presets.toml");
    if presets.is_empty() && old.is_file() {
        let old: Old = toml::from_str(&text(&old)?)
            .with_context(|| format!("{} can't be read", old.display()))?;
        presets = old.presets;
    }
    let saved = folder.join("save.toml");
    let mut save = if saved.is_file() {
        toml::from_str(&text(&saved)?)
            .with_context(|| format!("{} can't be read", saved.display()))?
    } else {
        Save::default()
    };

    let mut found = Found::new(Tool::PeepoRun, folder);
    for preset in presets {
        if preset.splits.is_empty() {
            continue;
        }
        let id = game(&preset.game);
        // The game is shown next to the name anyway.
        let name = match (preset.category.trim(), id) {
            ("", _) => preset.game.clone(),
            (category, "") => format!("{} {category}", preset.game),
            (category, _) => category.to_owned(),
        };
        let mut run = Run::new(name.trim(), preset.splits);
        id.clone_into(&mut run.game);
        let tally = save
            .presets
            .remove(&preset.id)
            .map_or_else(Tally::default, |counts| tally(&run, &counts));
        if preset.id == save.last_preset {
            found.current = Some(found.sets.len());
        }
        found.sets.push(Set {
            run,
            tally,
            is_shipped: false,
        });
    }
    if folder.join(PAGE).is_file() {
        let theme = text(&folder.join("theme.toml")).unwrap_or_default();
        found.designs.push(Design {
            name: "peepoRun".into(),
            feed: Feed::PeepoRun,
            folder: folder.to_owned(),
            page: PAGE.into(),
            style: toml::from_str(&theme).unwrap_or_default(),
        });
    }
    // Keys of a terminal, which only work in its window.
    if folder.join("keys.toml").is_file() && !found.sets.is_empty() {
        found
            .left
            .push("Its keys, which only work in its own window".into());
    }
    Ok(found.some())
}

fn tally(run: &Run, counts: &Counts) -> Tally {
    let marks = |states: &[State]| -> Vec<Mark> {
        (states.iter())
            .map(|state| Mark {
                hits: count(Some(state.hits)),
                ..Mark::default()
            })
            .collect()
    };
    let mut tally = Tally::default();
    if counts.has_pb {
        tally.best = best(run, &marks(&counts.pb), 1);
    }
    let split = |at: usize| run.splits.get(at);
    tally.now.marks = (marks(&counts.current).into_iter().enumerate())
        .filter(|(_, mark)| mark.hits > 0)
        .filter_map(|(at, mark)| Some((split(at)?.key.clone(), mark)))
        .collect();
    // Any can be beaten in any order. It's at the first one that isn't.
    let is_beaten = |at: usize| counts.current.get(at).is_some_and(|state| state.beaten);
    let at = (0..run.splits.len()).find(|at| !is_beaten(*at));
    tally.now.is_done = at.is_none();
    if let Some(at) = at {
        if at > 0 {
            tally.now.at.clone_from(&run.splits[at].key);
        }
        tally.now.ahead = (at + 1..run.splits.len())
            .filter(|at| is_beaten(*at))
            .map(|at| run.splits[at].key.clone())
            .collect();
    } else if let Some(last) = run.splits.last() {
        tally.now.at.clone_from(&last.key);
    }
    tally
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_come_with_the_counts_of_their_files() {
        let place = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| fs::write(place.path().join(name), text).unwrap();
        fs::create_dir(place.path().join("presets")).unwrap();
        write(
            "presets/ds1-any.toml",
            "game = \"Dark Souls\"\ncategory = \"Any%\"\nsplits = [\"Asylum\", \"Quelaag\", \"Gwyn\"]\n",
        );
        write(
            "presets/hades.toml",
            "game = \"Hades\"\ncategory = \"Fresh\"\nsplits = [\"Meg\"]\n",
        );
        // Not used when there are files.
        write(
            "presets.toml",
            "[[presets]]\nid = \"x\"\nsplits = [\"X\"]\n",
        );
        write(
            "save.toml",
            "last_preset = \"hades\"\n[presets.ds1-any]\nhas_pb = true\npb_total = 0\n\
             [[presets.ds1-any.current]]\nhits = 2\nbeaten = true\n\
             [[presets.ds1-any.current]]\nhits = 0\nbeaten = false\n\
             [[presets.ds1-any.current]]\nhits = 1\nbeaten = true\n\
             [[presets.ds1-any.pb]]\nhits = 0\n[[presets.ds1-any.pb]]\nhits = 0\n\
             [[presets.ds1-any.pb]]\nhits = 0\n",
        );
        write("overlay.html", "<html>");
        write("theme.toml", "accent_color = \"#FFD400\"\nshow_pb = true\n");
        write("keys.toml", "hit = [\"h\"]\n");

        let found = read(place.path()).unwrap().unwrap();
        assert_eq!(found.current, Some(1));
        let Set { run, tally, .. } = &found.sets[0];
        assert_eq!(
            (run.name.as_str(), run.game.as_str()),
            ("Any%", "dark-souls-1")
        );
        assert_eq!((tally.position(run), tally.hits(run)), (1, 3));
        assert!(tally.now.ahead.contains(&run.splits[2].key));
        // A best without a hit is one.
        assert_eq!(tally.best_hits(run), Some(0));
        assert_eq!(found.sets[1].run.name, "Hades Fresh");
        assert_eq!(found.sets[1].tally.best, None);
        assert_eq!(found.designs[0].style["accent_color"], "#FFD400");
        assert!(found.keys.is_empty());
        assert_eq!(found.left.len(), 1);
    }
}
