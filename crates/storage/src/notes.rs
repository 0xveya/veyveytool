//! Strategy notes: one `note` row with ordered targets, media and tags.
use super::*;
use sqlx::{Row, SqliteConnection};
use std::collections::HashSet;
use veyveytool_notes::{Media, Note, NoteBook, Target};

impl Storage {
    /// Every strategy note, oldest id first.
    pub fn notes(&self) -> Result<NoteBook> {
        let mut known = self.known();
        let pool = self.pool.clone();
        let book = self.runtime.run(async move { load(&pool).await })?;
        known.notes = Some(book.notes.iter().map(|n| (n.id, n.clone())).collect());
        Ok(book)
    }

    /// Write the notes that changed since this process last loaded or saved
    /// them and delete the ones it removed, in one transaction.
    ///
    /// A note this process hasn't seen stored before is inserted, never
    /// written over a stored one: when another process already used its id,
    /// it is stored under a new id. Returns those `(old, new)` ids so the
    /// caller can follow.
    pub fn save_notes(&self, book: &NoteBook) -> Result<Vec<(u64, u64)>> {
        let mut known = self.known();
        let previous = Some(
            known
                .notes
                .as_ref()
                .context("Load the strategy notes before saving them")?,
        );
        let changed: Vec<(Note, bool)> = book
            .notes
            .iter()
            .filter(|note| previous.and_then(|p| p.get(&note.id)) != Some(*note))
            .map(|note| {
                let seen = previous.is_some_and(|p| p.contains_key(&note.id));
                (note.clone(), seen)
            })
            .collect();
        let ids: HashSet<u64> = book.notes.iter().map(|n| n.id).collect();
        let removed: Vec<u64> = previous
            .map(|p| p.keys().filter(|id| !ids.contains(id)).copied().collect())
            .unwrap_or_default();
        let mut moved = Vec::new();
        if !changed.is_empty() || !removed.is_empty() {
            let pool = self.pool.clone();
            let mut taken = ids.clone();
            moved = self.runtime.run(async move {
                let mut tx = pool.begin().await?;
                for id in removed {
                    sqlx::query("DELETE FROM note WHERE id = ?")
                        .bind(to_i64(id, "Note id")?)
                        .execute(&mut *tx)
                        .await?;
                }
                let mut moved = Vec::new();
                for (mut note, seen) in changed {
                    if put(&mut tx, &note, seen).await? {
                        continue;
                    }
                    // Another process stored a note under this id. Pick a
                    // random one free both here and in the caller's book, so
                    // it can't collide with another pending note.
                    let old = note.id;
                    note.id = loop {
                        let id = veyveytool_notes::random_id();
                        let used: bool =
                            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM note WHERE id = ?)")
                                .bind(to_i64(id, "Note id")?)
                                .fetch_one(&mut *tx)
                                .await?;
                        if !used && taken.insert(id) {
                            break id;
                        }
                    };
                    anyhow::ensure!(put(&mut tx, &note, false).await?, "No free note id");
                    moved.push((old, note.id));
                }
                tx.commit().await.context("Save strategy notes")?;
                Ok(moved)
            })?;
        }
        known.notes = Some(
            book.notes
                .iter()
                .map(|n| {
                    let id = moved
                        .iter()
                        .find(|(old, _)| *old == n.id)
                        .map_or(n.id, |&(_, new)| new);
                    (id, Note { id, ..n.clone() })
                })
                .collect(),
        );
        Ok(moved)
    }
}

/// Insert `note`, replacing a stored note with its id when `replace` (else a
/// stored note wins). Returns whether it was written.
pub(crate) async fn put(conn: &mut SqliteConnection, note: &Note, replace: bool) -> Result<bool> {
    let id = to_i64(note.id, "Note id")?;
    let sql = if replace {
        "INSERT INTO note (id, game, title, body, updated, strat) VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET game = excluded.game, title = excluded.title,
         body = excluded.body, updated = excluded.updated, strat = excluded.strat"
    } else {
        "INSERT INTO note (id, game, title, body, updated, strat) VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO NOTHING"
    };
    let written = sqlx::query(sql)
        .bind(id)
        .bind(&note.game)
        .bind(&note.title)
        .bind(&note.body)
        .bind(to_i64(note.updated, "Note time")?)
        .bind(note.strat.as_ref().map(serde_json::to_string).transpose()?)
        .execute(&mut *conn)
        .await?
        .rows_affected();
    if written == 0 {
        return Ok(false);
    }
    for sql in [
        "DELETE FROM note_target WHERE note_id = ?",
        "DELETE FROM note_media WHERE note_id = ?",
        "DELETE FROM note_tag WHERE note_id = ?",
    ] {
        sqlx::query(sql).bind(id).execute(&mut *conn).await?;
    }
    for (position, target) in note.targets.iter().enumerate() {
        let (kind, chr, key, animation, battle_id, act) = match target {
            Target::Encounter { chr, key } => (
                "encounter",
                Some(*chr),
                Some(key.as_str()),
                None,
                None,
                None,
            ),
            Target::Boss { chr } => ("boss", Some(*chr), None, None, None, None),
            Target::Attack { chr, animation } => {
                ("attack", Some(*chr), None, Some(*animation), None, None)
            }
            Target::Act { battle_id, act } => {
                ("act", None, None, None, Some(*battle_id), Some(*act))
            }
        };
        sqlx::query(
            "INSERT INTO note_target (note_id, position, kind, chr, encounter_key, animation, battle_id, act)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(position as i64)
        .bind(kind)
        .bind(chr)
        .bind(key)
        .bind(animation)
        .bind(battle_id)
        .bind(act)
        .execute(&mut *conn)
        .await?;
    }
    for (position, media) in note.media.iter().enumerate() {
        let (kind, location, start, caption) = match media {
            Media::Image { path, caption } => ("image", path, 0, caption),
            Media::Video {
                source,
                start,
                caption,
            } => ("video", source, *start, caption),
        };
        sqlx::query(
            "INSERT INTO note_media (note_id, position, kind, location, start, caption)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(position as i64)
        .bind(kind)
        .bind(location)
        .bind(start)
        .bind(caption)
        .execute(&mut *conn)
        .await?;
    }
    for (position, tag) in note.tags.iter().enumerate() {
        sqlx::query("INSERT INTO note_tag (note_id, position, tag) VALUES (?, ?, ?)")
            .bind(id)
            .bind(position as i64)
            .bind(tag)
            .execute(&mut *conn)
            .await?;
    }
    Ok(true)
}

fn need(value: Option<i64>, what: &str) -> Result<u32> {
    to_u32(
        value.with_context(|| format!("A note target is missing its {what}"))?,
        what,
    )
}

/// Read every note inside one transaction, so all four queries see the same
/// committed state even while another process writes.
async fn load(pool: &SqlitePool) -> Result<NoteBook> {
    let mut tx = pool.begin().await?;
    let book = read(&mut tx, false).await?;
    tx.rollback().await?;
    Ok(book)
}

pub(crate) async fn read(conn: &mut SqliteConnection, strict: bool) -> Result<NoteBook> {
    let rows = sqlx::query("SELECT id, game, title, body, updated, strat FROM note ORDER BY id")
        .fetch_all(&mut *conn)
        .await?;
    let mut notes = Vec::with_capacity(rows.len());
    let mut index = HashMap::with_capacity(rows.len());
    for row in rows {
        let id: i64 = row.get("id");
        let strat: Option<String> = row.get("strat");
        // The rest of the note, and all others, are worth more than one that can't be
        // read.
        let strat = if strict {
            strat.map(|text| serde_json::from_str(&text)).transpose()?
        } else {
            strat.and_then(|strat| {
                let read = serde_json::from_str(&strat);
                read.inspect_err(|error| eprintln!("Read the strat of note {id}: {error}"))
                    .ok()
            })
        };
        index.insert(id, notes.len());
        notes.push(Note {
            id: u64::try_from(id).context("Stored note id is negative")?,
            game: row.get("game"),
            title: row.get("title"),
            body: row.get("body"),
            targets: Vec::new(),
            media: Vec::new(),
            tags: Vec::new(),
            strat,
            updated: u64::try_from(row.get::<i64, _>("updated")).unwrap_or(0),
        });
    }
    let targets = sqlx::query(
        "SELECT note_id, kind, chr, encounter_key, animation, battle_id, act
         FROM note_target ORDER BY note_id, position",
    )
    .fetch_all(&mut *conn)
    .await?;
    for row in targets {
        let Some(&at) = index.get(&row.get::<i64, _>("note_id")) else {
            continue;
        };
        let kind: String = row.get("kind");
        let target = match kind.as_str() {
            "encounter" => Target::Encounter {
                chr: need(row.get("chr"), "model")?,
                key: row
                    .get::<Option<String>, _>("encounter_key")
                    .unwrap_or_default(),
            },
            "boss" => Target::Boss {
                chr: need(row.get("chr"), "model")?,
            },
            "attack" => Target::Attack {
                chr: need(row.get("chr"), "model")?,
                animation: need(row.get("animation"), "animation")?,
            },
            "act" => Target::Act {
                battle_id: need(row.get("battle_id"), "battle id")?,
                act: need(row.get("act"), "act")?,
            },
            other => bail!("Unknown note target kind {other:?}"),
        };
        notes[at].targets.push(target);
    }
    let media = sqlx::query(
        "SELECT note_id, kind, location, start, caption FROM note_media ORDER BY note_id, position",
    )
    .fetch_all(&mut *conn)
    .await?;
    for row in media {
        let Some(&at) = index.get(&row.get::<i64, _>("note_id")) else {
            continue;
        };
        let kind: String = row.get("kind");
        let location: String = row.get("location");
        let caption: String = row.get("caption");
        notes[at].media.push(match kind.as_str() {
            "image" => Media::Image {
                path: location,
                caption,
            },
            "video" => Media::Video {
                source: location,
                start: to_u32(row.get("start"), "video start")?,
                caption,
            },
            other => bail!("Unknown note media kind {other:?}"),
        });
    }
    let tags = sqlx::query("SELECT note_id, tag FROM note_tag ORDER BY note_id, position")
        .fetch_all(&mut *conn)
        .await?;
    for row in tags {
        if let Some(&at) = index.get(&row.get::<i64, _>("note_id")) {
            notes[at].tags.push(row.get("tag"));
        }
    }
    Ok(NoteBook { notes })
}
