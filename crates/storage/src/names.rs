//! Readable names for game IDs in `data.sqlite` (`name_alias`), seeded from
//! a bundled source such as `veyveytool-names`' Smithbox tables.
use super::*;

/// One stored name: `(game, kind, id, name)`.
pub type NameAlias = (String, String, String, String);

impl Storage {
    /// Replace the rows of `source` with `rows` when its stored version is not
    /// `version`. Returns whether anything was written.
    pub fn seed_name_aliases<'a>(
        &self,
        source: &str,
        version: u32,
        rows: impl IntoIterator<Item = (&'a str, &'a str, &'a str, &'a str)>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let source = source.to_owned();
        let stored: Option<i64> = {
            let pool = pool.clone();
            let source = source.clone();
            self.runtime.run(async move {
                Ok(
                    sqlx::query_scalar("SELECT version FROM name_alias_source WHERE source = ?")
                        .bind(source)
                        .fetch_optional(&pool)
                        .await?,
                )
            })?
        };
        if stored == Some(i64::from(version)) {
            return Ok(false);
        }
        let rows: Vec<(String, String, String, String)> = rows
            .into_iter()
            .map(|(g, k, i, n)| (g.to_owned(), k.to_owned(), i.to_owned(), n.to_owned()))
            .collect();
        self.runtime.run(async move {
            let mut tx = pool.begin().await?;
            sqlx::query("DELETE FROM name_alias WHERE source = ?")
                .bind(&source)
                .execute(&mut *tx)
                .await?;
            for (game, kind, id, name) in &rows {
                sqlx::query(
                    "INSERT INTO name_alias (game, kind, id, name, source) VALUES (?, ?, ?, ?, ?)
                     ON CONFLICT (game, kind, id) DO NOTHING",
                )
                .bind(game)
                .bind(kind)
                .bind(id)
                .bind(name)
                .bind(&source)
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query(
                "INSERT INTO name_alias_source (source, version) VALUES (?, ?)
                 ON CONFLICT (source) DO UPDATE SET version = excluded.version",
            )
            .bind(&source)
            .bind(i64::from(version))
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(true)
        })
    }

    /// Every stored name.
    pub fn name_aliases(&self) -> Result<Vec<NameAlias>> {
        let pool = self.pool.clone();
        self.runtime.run(async move {
            Ok(
                sqlx::query_as("SELECT game, kind, id, name FROM name_alias")
                    .fetch_all(&pool)
                    .await?,
            )
        })
    }
}
