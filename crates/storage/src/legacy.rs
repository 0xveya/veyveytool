//! One-time import of the files earlier versions wrote into the config
//! directory. Each file is imported in one transaction and recorded in
//! `legacy_import`; rows already in the database win. The files are never
//! changed or removed. A file that can't be read is reported and retried on
//! the next start.
use super::*;
use std::collections::BTreeMap;

pub(crate) const NOTES: &str = "strategy-notes.json";
pub(crate) const LABELS: &str = "symbol-labels.json";
pub(crate) const ACTS: &str = "act-names.toml";

enum Parsed {
    Notes(veyveytool_notes::NoteBook),
    Labels(veyveytool_labels::Book),
    Acts(Vec<ActName>),
}

/// `act-names.toml`: game -> enemy -> act number (text) -> name.
#[derive(serde::Deserialize)]
struct LegacyActs {
    #[serde(default)]
    games: BTreeMap<String, BTreeMap<String, BTreeMap<String, String>>>,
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
        _ => bail!("Unknown legacy file {source}"),
    })
}

/// Import every legacy file in `dir` not imported yet. Returns one message
/// per file that could not be imported.
pub(crate) async fn import(pool: &SqlitePool, dir: &Path) -> Vec<String> {
    let mut warnings = Vec::new();
    for source in [NOTES, LABELS, ACTS] {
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
    let mut items = 0i64;
    match &parsed {
        Parsed::Notes(book) => {
            for note in &book.notes {
                items += i64::from(notes::put(&mut tx, note, false).await?);
            }
        }
        Parsed::Labels(book) => {
            for entry in &book.entries {
                labels::put(&mut tx, entry, false).await?;
                items += 1;
            }
        }
        Parsed::Acts(names) => {
            for name in names {
                acts::put(&mut tx, name, false).await?;
                items += 1;
            }
        }
    }
    sqlx::query("INSERT INTO legacy_import (source, imported_at, items) VALUES (?, ?, ?)")
        .bind(source)
        .bind(now())
        .bind(items)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
