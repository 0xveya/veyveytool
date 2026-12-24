//! Script-scoped AI symbol names.
use super::*;
use sqlx::{Row, SqliteConnection};
use veyveytool_labels::{Book, Entry, Key, Kind};

pub(crate) fn kind_text(kind: Kind) -> Result<String> {
    match serde_json::to_value(kind)? {
        serde_json::Value::String(text) => Ok(text),
        other => bail!("Unexpected symbol kind {other}"),
    }
}

fn kind_from(text: String) -> Result<Kind> {
    serde_json::from_value(serde_json::Value::String(text.clone()))
        .with_context(|| format!("Unknown stored symbol kind {text:?}"))
}

impl Storage {
    /// Every symbol name, in the order they were first named.
    pub fn labels(&self) -> Result<Book> {
        let mut known = self.known();
        let pool = self.pool.clone();
        let book = self.runtime.run(async move {
            let rows = sqlx::query(
                "SELECT game, script, function, kind, raw, name FROM symbol_label ORDER BY rowid",
            )
            .fetch_all(&pool)
            .await?;
            let mut entries = Vec::with_capacity(rows.len());
            for row in rows {
                let function: String = row.get("function");
                entries.push(Entry {
                    key: Key {
                        game: row.get("game"),
                        script: row.get("script"),
                        function: (!function.is_empty()).then_some(function),
                        kind: kind_from(row.get("kind"))?,
                        raw: row.get("raw"),
                    },
                    name: row.get("name"),
                });
            }
            Ok(Book {
                entries,
                ..Book::default()
            })
        })?;
        known.labels = Some(
            book.entries
                .iter()
                .map(|e| (e.key.clone(), e.name.clone()))
                .collect(),
        );
        Ok(book)
    }

    /// Write changed names and delete the ones this process cleared.
    pub fn save_labels(&self, book: &Book) -> Result<()> {
        book.validate()?;
        let mut known = self.known();
        let current: HashMap<Key, String> = book
            .entries
            .iter()
            .map(|e| (e.key.clone(), e.name.clone()))
            .collect();
        let previous = known.labels.as_ref();
        let changed: Vec<Entry> = book
            .entries
            .iter()
            .filter(|e| previous.and_then(|p| p.get(&e.key)) != Some(&e.name))
            .cloned()
            .collect();
        let removed: Vec<Key> = previous
            .map(|p| {
                p.keys()
                    .filter(|key| !current.contains_key(key))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if !changed.is_empty() || !removed.is_empty() {
            let pool = self.pool.clone();
            self.runtime.run(async move {
                let mut tx = pool.begin().await?;
                for key in &removed {
                    sqlx::query(
                        "DELETE FROM symbol_label
                         WHERE game = ? AND script = ? AND function = ? AND kind = ? AND raw = ?",
                    )
                    .bind(&key.game)
                    .bind(&key.script)
                    .bind(key.function.as_deref().unwrap_or(""))
                    .bind(kind_text(key.kind)?)
                    .bind(&key.raw)
                    .execute(&mut *tx)
                    .await?;
                }
                for entry in &changed {
                    put(&mut tx, entry, true).await?;
                }
                tx.commit().await.context("Save symbol names")?;
                Ok(())
            })?;
        }
        known.labels = Some(current);
        Ok(())
    }
}

/// Returns whether it was stored: one that is there is only `replace`d on request.
pub(crate) async fn put(conn: &mut SqliteConnection, entry: &Entry, replace: bool) -> Result<bool> {
    let sql = if replace {
        "INSERT INTO symbol_label (game, script, function, kind, raw, name) VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT DO UPDATE SET name = excluded.name"
    } else {
        "INSERT INTO symbol_label (game, script, function, kind, raw, name) VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT DO NOTHING"
    };
    let key = &entry.key;
    let written = sqlx::query(sql)
        .bind(&key.game)
        .bind(&key.script)
        .bind(key.function.as_deref().unwrap_or(""))
        .bind(kind_text(key.kind)?)
        .bind(&key.raw)
        .bind(&entry.name)
        .execute(&mut *conn)
        .await?
        .rows_affected();
    Ok(written > 0)
}
