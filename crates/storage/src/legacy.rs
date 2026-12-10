//! One-time import of the files earlier versions wrote into the config
//! directory: strategy notes, symbol names and act names into their tables,
//! and the `entries`-list TOML files (workspaces, layout presets, saved pane
//! layouts, map instances) into JSON items that keep the files' shape.
//!
//! Each file is imported in one transaction and recorded in `legacy_import`;
//! rows already in the database win. The files are never changed or removed.
//! A file that can't be read is reported and retried on the next start.
use super::*;
use std::collections::BTreeMap;

pub(crate) const NOTES: &str = "strategy-notes.json";
pub(crate) const LABELS: &str = "symbol-labels.json";
pub(crate) const ACTS: &str = "act-names.toml";
pub(crate) const WORKSPACES: &str = "workspaces.toml";
pub(crate) const PRESETS: &str = "layout-presets.toml";
pub(crate) const BROWSER_LAYOUTS: &str = "browser-layouts.toml";
pub(crate) const PANE_LAYOUTS: &str = "pane-layouts.toml";
pub(crate) const MAP_INSTANCES: &str = "map-instances.toml";

const SOURCES: [&str; 8] = [
    NOTES,
    LABELS,
    ACTS,
    WORKSPACES,
    PRESETS,
    BROWSER_LAYOUTS,
    PANE_LAYOUTS,
    MAP_INSTANCES,
];

enum Parsed {
    Notes(veyveytool_notes::NoteBook),
    Labels(veyveytool_labels::Book),
    Acts(Vec<ActName>),
    /// `(collection, position, item)` rows.
    Items(Vec<(Collection, i64, Item)>),
}

/// `act-names.toml`: game -> enemy -> act number (text) -> name.
#[derive(serde::Deserialize)]
struct LegacyActs {
    #[serde(default)]
    games: BTreeMap<String, BTreeMap<String, BTreeMap<String, String>>>,
}

fn list_file(source: &str) -> Option<&'static items::List> {
    Some(match source {
        WORKSPACES => &items::WORKSPACES,
        PRESETS => &items::LAYOUT_PRESETS,
        BROWSER_LAYOUTS => &items::BROWSER_LAYOUTS,
        PANE_LAYOUTS => &items::PANE_LAYOUTS,
        MAP_INSTANCES => &items::MAP_INSTANCES,
        _ => return None,
    })
}

/// Split an `entries`-list file into rows. The JSON keeps the TOML's shape,
/// so the app reads it back with the same serde types.
fn parse_list(list: &items::List, text: &str) -> Result<Vec<(Collection, i64, Item)>> {
    let table: toml::Table = toml::from_str(text)?;
    let (entries, state) = list.split(serde_json::to_value(table)?)?;
    let mut rows: Vec<_> = entries
        .into_iter()
        .enumerate()
        .map(|(position, item)| (list.entries, position as i64, item))
        .collect();
    // A file with only entries has no state worth storing.
    if let (Some(collection), Some(state)) = (list.state, state)
        && state.data != "{}"
    {
        rows.push((collection, 0, state));
    }
    Ok(rows)
}

fn parse(source: &str, text: &str) -> Result<Parsed> {
    Ok(match source {
        NOTES => {
            let book: veyveytool_notes::NoteBook = serde_json::from_str(text)?;
            let mut ids = std::collections::HashSet::with_capacity(book.notes.len());
            for note in &book.notes {
                anyhow::ensure!(
                    ids.insert(note.id),
                    "two notes share the id {} (\"{}\")",
                    note.id,
                    note.title
                );
            }
            Parsed::Notes(book)
        }
        LABELS => Parsed::Labels(veyveytool_labels::Book::from_json(text)?),
        ACTS => {
            let legacy: LegacyActs = toml::from_str(text)?;
            let mut names = Vec::new();
            for (game, enemies) in legacy.games {
                for (enemy, acts) in enemies {
                    for (act, name) in acts {
                        let act = act
                            .parse()
                            .with_context(|| format!("Act number {act:?} is not a number"))?;
                        names.push(ActName {
                            game: game.clone(),
                            enemy: enemy.clone(),
                            act,
                            name,
                        });
                    }
                }
            }
            Parsed::Acts(names)
        }
        _ => match list_file(source) {
            Some(list) => Parsed::Items(parse_list(list, text)?),
            None => bail!("Unknown legacy file {source}"),
        },
    })
}

/// Import every legacy file in `dir` not imported yet. Returns one message
/// per file that could not be imported.
pub(crate) async fn import(pool: &SqlitePool, dir: &Path) -> Vec<String> {
    let mut warnings = Vec::new();
    for source in SOURCES {
        let path = dir.join(source);
        if let Err(error) = import_one(pool, source, &path).await {
            warnings.push(format!(
                "Kept {} as it is: it could not be imported ({error:#}). Fix it and restart to try again",
                path.display()
            ));
        }
    }
    warnings
}

async fn import_one(pool: &SqlitePool, source: &str, path: &Path) -> Result<()> {
    let done: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM legacy_import WHERE source = ?)")
            .bind(source)
            .fetch_one(pool)
            .await?;
    if done {
        return Ok(());
    }
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let parsed = parse(source, &text)?;
    let mut tx = pool.begin().await?;
    let mut count = 0i64;
    match &parsed {
        Parsed::Notes(book) => {
            for note in &book.notes {
                count += i64::from(notes::put(&mut tx, note, false).await?);
            }
        }
        Parsed::Labels(book) => {
            for entry in &book.entries {
                labels::put(&mut tx, entry, false).await?;
                count += 1;
            }
        }
        Parsed::Acts(names) => {
            for name in names {
                acts::put(&mut tx, name, false).await?;
                count += 1;
            }
        }
        Parsed::Items(rows) => {
            for (collection, position, item) in rows {
                count += i64::from(
                    items::put(&mut tx, collection.name(), *position, item, false).await?,
                );
            }
        }
    }
    sqlx::query("INSERT INTO legacy_import (source, imported_at, items) VALUES (?, ?, ?)")
        .bind(source)
        .bind(now())
        .bind(count)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
