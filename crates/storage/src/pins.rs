//! Pinned entities in the Bosses & AI grouped list, stored in `data.sqlite`.
use super::*;
use std::collections::BTreeSet;

impl Storage {
    /// Entity keys pinned by the user for `game` (e.g. `"elden-ring"`, `"ds3"`).
    pub fn pinned_entities(&self, game: &str) -> Result<BTreeSet<String>> {
        let pool = self.pool.clone();
        let game = game.to_owned();
        self.runtime.run(async move {
            let rows: Vec<String> = sqlx::query_scalar(
                "SELECT entity_key FROM pinned_entity WHERE game = ? ORDER BY pinned_at ASC",
            )
            .bind(game)
            .fetch_all(&pool)
            .await?;
            Ok(rows.into_iter().collect())
        })
    }

    /// Pin or unpin one entity key for `game`.
    pub fn set_pinned_entity(&self, game: &str, entity_key: &str, pinned: bool) -> Result<()> {
        let pool = self.pool.clone();
        let game = game.to_owned();
        let entity_key = entity_key.to_owned();
        self.runtime.run(async move {
            if pinned {
                sqlx::query(
                    "INSERT INTO pinned_entity (game, entity_key, pinned_at) VALUES (?, ?, ?)
                     ON CONFLICT (game, entity_key) DO UPDATE SET pinned_at = excluded.pinned_at",
                )
                .bind(game)
                .bind(entity_key)
                .bind(now())
                .execute(&pool)
                .await?;
            } else {
                sqlx::query("DELETE FROM pinned_entity WHERE game = ? AND entity_key = ?")
                    .bind(game)
                    .bind(entity_key)
                    .execute(&pool)
                    .await?;
            }
            Ok(())
        })
    }
}
