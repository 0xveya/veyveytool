//! Event flag history: rows recorded while event logging runs, per game,
//! newest [`EVENT_HISTORY_LIMIT`] kept.
use super::*;
use sqlx::Row;

/// Rows kept per game; older ones are pruned when new ones arrive.
pub const EVENT_HISTORY_LIMIT: usize = 50_000;

/// One event flag change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventRow {
    /// Unix time in milliseconds.
    pub at_ms: i64,
    pub flag: u32,
    pub state: bool,
}

impl Storage {
    /// The newest `limit` rows for `game` (a route id), oldest first.
    pub fn events(&self, game: &str, limit: usize) -> Result<Vec<EventRow>> {
        let pool = self.pool.clone();
        let game = game.to_owned();
        self.runtime.run(async move {
            let rows = sqlx::query(
                "SELECT flag, state, at FROM (
                     SELECT id, flag, state, at FROM event_record WHERE game = ?
                     ORDER BY id DESC LIMIT ?
                 ) ORDER BY id",
            )
            .bind(&game)
            .bind(i64::try_from(limit).unwrap_or(i64::MAX))
            .fetch_all(&pool)
            .await?;
            rows.into_iter()
                .map(|row| {
                    Ok(EventRow {
                        at_ms: row.get("at"),
                        flag: to_u32(row.get("flag"), "event flag")?,
                        state: row.get::<i64, _>("state") != 0,
                    })
                })
                .collect()
        })
    }

    /// Append `rows` for `game` and prune to the newest rows, in one
    /// transaction.
    pub fn append_events(&self, game: &str, rows: &[EventRow]) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let pool = self.pool.clone();
        let game = game.to_owned();
        let rows = rows.to_vec();
        self.runtime.run(async move {
            let mut tx = pool.begin().await?;
            for row in &rows {
                sqlx::query("INSERT INTO event_record (game, flag, state, at) VALUES (?, ?, ?, ?)")
                    .bind(&game)
                    .bind(i64::from(row.flag))
                    .bind(i64::from(row.state))
                    .bind(row.at_ms)
                    .execute(&mut *tx)
                    .await?;
            }
            sqlx::query(
                "DELETE FROM event_record WHERE game = ? AND id <= (
                     SELECT id FROM event_record WHERE game = ?
                     ORDER BY id DESC LIMIT 1 OFFSET ?
                 )",
            )
            .bind(&game)
            .bind(&game)
            .bind(i64::try_from(EVENT_HISTORY_LIMIT).unwrap_or(i64::MAX))
            .execute(&mut *tx)
            .await?;
            tx.commit().await.context("Save event history")?;
            Ok(())
        })
    }

    /// Forget `game`'s history.
    pub fn clear_events(&self, game: &str) -> Result<()> {
        let pool = self.pool.clone();
        let game = game.to_owned();
        self.runtime.run(async move {
            sqlx::query("DELETE FROM event_record WHERE game = ?")
                .bind(&game)
                .execute(&pool)
                .await?;
            Ok(())
        })
    }

    /// Drop every row of `flag` from `game`'s history.
    pub fn exclude_event(&self, game: &str, flag: u32) -> Result<()> {
        let pool = self.pool.clone();
        let game = game.to_owned();
        self.runtime.run(async move {
            sqlx::query("DELETE FROM event_record WHERE game = ? AND flag = ?")
                .bind(&game)
                .bind(i64::from(flag))
                .execute(&pool)
                .await?;
            Ok(())
        })
    }
}
