//! An import can touch several collections. Keep the affected rows and their
//! previous values together, so undo cannot overwrite a later edit.
use super::*;
use anyhow::ensure;
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqliteConnection};
use veyveytool_labels::Entry;
use veyveytool_notes::Note;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NoteRows {
    pub notes: Vec<Note>,
    pub labels: Vec<Entry>,
    pub runs: Vec<Item>,
    pub workspaces: Vec<Item>,
    pub maps: Vec<Item>,
}

const LISTS: [Collection; 3] = [
    Collection::Run,
    Collection::Workspace,
    Collection::MapInstance,
];

impl NoteRows {
    fn lists(&self) -> [&[Item]; 3] {
        [&self.runs, &self.workspaces, &self.maps]
    }

    async fn read(conn: &mut SqliteConnection) -> Result<Self> {
        let mut rows = Self {
            notes: notes::read(conn, true).await?.notes,
            labels: labels::read(conn).await?.entries,
            ..Self::default()
        };
        for (collection, list) in
            LISTS
                .into_iter()
                .zip([&mut rows.runs, &mut rows.workspaces, &mut rows.maps])
        {
            for row in sqlx::query(
                "SELECT key, data FROM item WHERE collection = ? ORDER BY position, key",
            )
            .bind(collection.name())
            .fetch_all(&mut *conn)
            .await?
            {
                list.push(Item {
                    key: row.get("key"),
                    data: row.get("data"),
                });
            }
        }
        Ok(rows)
    }

    /// Imports only insert or update. Record the corresponding subset of the
    /// old rows as well, so an absent row means delete on undo.
    fn delta(&self, after: &Self) -> (Self, Self) {
        let mut old = Self::default();
        let mut new = Self::default();
        macro_rules! diff {
            ($field:ident, $key:ident) => {{
                let before: HashMap<_, _> =
                    self.$field.iter().map(|row| (&row.$key, row)).collect();
                for row in &after.$field {
                    let prior = before.get(&row.$key).copied();
                    if prior != Some(row) {
                        old.$field.extend(prior.cloned());
                        new.$field.push(row.clone());
                    }
                }
            }};
        }
        diff!(notes, id);
        diff!(labels, key);
        diff!(runs, key);
        diff!(workspaces, key);
        diff!(maps, key);
        (old, new)
    }

    async fn apply(&self, conn: &mut SqliteConnection, remove: &Self) -> Result<()> {
        for note in &remove.notes {
            sqlx::query("DELETE FROM note WHERE id = ?")
                .bind(to_i64(note.id, "Note id")?)
                .execute(&mut *conn)
                .await?;
        }
        for note in &self.notes {
            notes::put(conn, note, true).await?;
        }
        for entry in &remove.labels {
            let key = &entry.key;
            sqlx::query("DELETE FROM symbol_label WHERE game = ? AND script = ? AND function = ? AND kind = ? AND raw = ?")
                .bind(&key.game).bind(&key.script).bind(key.function.as_deref().unwrap_or("")).bind(labels::kind_text(key.kind)?).bind(&key.raw).execute(&mut *conn).await?;
        }
        for entry in &self.labels {
            labels::put(conn, entry, true).await?;
        }
        for ((collection, rows), discard) in LISTS.into_iter().zip(self.lists()).zip(remove.lists())
        {
            let name = collection.name();
            for item in discard {
                sqlx::query("DELETE FROM item WHERE collection = ? AND key = ?")
                    .bind(name)
                    .bind(&item.key)
                    .execute(&mut *conn)
                    .await?;
            }
            if rows.is_empty() {
                continue;
            }
            let mut next: i64 = sqlx::query_scalar(
                "SELECT coalesce(max(position), -1) FROM item WHERE collection = ?",
            )
            .bind(name)
            .fetch_one(&mut *conn)
            .await?;
            for item in rows {
                next = next.checked_add(1).context("Too many items")?;
                sqlx::query("INSERT INTO item (collection,key,position,data) VALUES (?,?,?,?) ON CONFLICT DO UPDATE SET data = excluded.data")
                    .bind(name).bind(&item.key).bind(next).bind(&item.data).execute(&mut *conn).await?;
            }
        }
        Ok(())
    }
}

impl Storage {
    /// A preview must not change what the app considers saved.
    pub fn note_rows(&self) -> Result<NoteRows> {
        let pool = self.pool.clone();
        self.runtime.run(async move {
            let mut tx = pool.begin().await?;
            NoteRows::read(&mut tx).await
        })
    }

    pub fn import_notes(&self, before: NoteRows, after: NoteRows) -> Result<NoteRows> {
        self.change_notes(Some(before.delta(&after)))
    }

    pub fn undo_note_import(&self) -> Result<NoteRows> {
        self.change_notes(None)
    }

    fn change_notes(&self, change: Option<(NoteRows, NoteRows)>) -> Result<NoteRows> {
        let mut known = self.known();
        let pool = self.pool.clone();
        let rows = self.runtime.run(async move {
            let mut tx = pool.begin().await?;
            let current = NoteRows::read(&mut tx).await?;
            let empty = NoteRows::default();
            if let Some((old, new)) = change {
                ensure!(new != empty, "No changes to import");
                ensure!(
                    current.delta(&new) == (old.clone(), new.clone()),
                    "Notes changed since preview. Open the file again."
                );
                new.apply(&mut tx, &empty).await?;
                let journal = Item::new("last", &(old, new))?;
                items::put(&mut tx, "note-import", 0, &journal, true).await?;
            } else {
                let journal: String = sqlx::query_scalar(
                    "SELECT data FROM item WHERE collection = 'note-import' AND key = 'last'",
                )
                .fetch_optional(&mut *tx)
                .await?
                .context("No note import to undo")?;
                let (old, new): (NoteRows, NoteRows) = serde_json::from_str(&journal)?;
                ensure!(
                    current.delta(&new).1 == empty,
                    "Imported notes have changed. Cannot undo safely."
                );
                let mut remove = new;
                remove
                    .notes
                    .retain(|n| !old.notes.iter().any(|o| o.id == n.id));
                remove
                    .labels
                    .retain(|n| !old.labels.iter().any(|o| o.key == n.key));
                remove
                    .runs
                    .retain(|n| !old.runs.iter().any(|o| o.key == n.key));
                remove
                    .maps
                    .retain(|n| !old.maps.iter().any(|o| o.key == n.key));
                remove
                    .workspaces
                    .retain(|n| !old.workspaces.iter().any(|o| o.key == n.key));
                old.apply(&mut tx, &remove).await?;
                sqlx::query("DELETE FROM item WHERE collection = 'note-import'")
                    .execute(&mut *tx)
                    .await?;
            }
            let rows = NoteRows::read(&mut tx).await?;
            tx.commit().await?;
            Ok(rows)
        })?;
        known.notes = Some(rows.notes.iter().map(|n| (n.id, n.clone())).collect());
        known.labels = Some(
            rows.labels
                .iter()
                .map(|e| (e.key.clone(), e.name.clone()))
                .collect(),
        );
        for (collection, items) in LISTS.into_iter().zip(rows.lists()) {
            known.items.insert(
                collection,
                items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| (item.key.clone(), (i as i64, item.data.clone())))
                    .collect(),
            );
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_notes::NoteBook;

    #[test]
    fn import_is_atomic_and_undo_checks_for_edits() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Storage::open(dir.path(), None)?;
        let before = db.note_rows()?;
        let mut book = NoteBook::default();
        book.create("er", "First", vec![]);
        let mut after = before.clone();
        after.notes = book.notes;
        after.runs.push(Item {
            key: "route".into(),
            data: "bad JSON".into(),
        });
        assert!(db.import_notes(before.clone(), after.clone()).is_err());
        assert_eq!(db.note_rows()?, before);
        after.runs[0].data = "{}".into();
        assert_eq!(db.import_notes(before.clone(), after.clone())?, after);
        assert!(db.import_notes(before.clone(), after.clone()).is_err());
        assert_eq!(db.undo_note_import()?, before);
        assert!(db.undo_note_import().is_err());
        db.import_notes(before, after)?;
        let mut book = db.notes()?;
        book.notes[0].title.push('!');
        db.save_notes(&book)?;
        assert!(db.undo_note_import().is_err());
        assert_eq!(db.note_rows()?.notes, book.notes);
        Ok(())
    }
}
