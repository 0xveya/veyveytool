//! Names for enemy AI acts, keyed by game, enemy and act number.
use super::*;
use sqlx::{Row, SqliteConnection};

/// One act name. `game` is the route game id (`dark-souls-1`, `elden-ring`),
/// `enemy` the stable enemy key (battle id in Dark Souls Remastered,
/// otherwise the encounter key or the target's name).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActName {
    pub game: String,
    pub enemy: String,
    pub act: u32,
    pub name: String,
}

pub(crate) type Key = (String, String, u32);

fn key(name: &ActName) -> Key {
    (name.game.clone(), name.enemy.clone(), name.act)
}

impl Storage {
    pub fn act_names(&self) -> Result<Vec<ActName>> {
        let mut known = self.known();
        let pool = self.pool.clone();
        let names = self.runtime.run(async move {
            let rows = sqlx::query(
                "SELECT game, enemy, act, name FROM act_name ORDER BY game, enemy, act",
            )
            .fetch_all(&pool)
            .await?;
            rows.into_iter()
                .map(|row| {
                    Ok(ActName {
                        game: row.get("game"),
                        enemy: row.get("enemy"),
                        act: to_u32(row.get("act"), "act")?,
                        name: row.get("name"),
                    })
                })
                .collect::<Result<Vec<_>>>()
        })?;
        known.acts = Some(names.iter().map(|n| (key(n), n.name.clone())).collect());
        Ok(names)
    }

    /// Write changed names and delete the ones this process cleared.
    pub fn save_act_names(&self, names: &[ActName]) -> Result<()> {
        let mut known = self.known();
        let current: HashMap<Key, String> =
            names.iter().map(|n| (key(n), n.name.clone())).collect();
        let previous = known.acts.as_ref();
        let changed: Vec<ActName> = names
            .iter()
            .filter(|n| previous.and_then(|p| p.get(&key(n))) != Some(&n.name))
            .cloned()
            .collect();
        let removed: Vec<Key> = previous
            .map(|p| {
                p.keys()
                    .filter(|k| !current.contains_key(*k))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if !changed.is_empty() || !removed.is_empty() {
            let pool = self.pool.clone();
            self.runtime.run(async move {
                let mut tx = pool.begin().await?;
                for (game, enemy, act) in &removed {
                    sqlx::query("DELETE FROM act_name WHERE game = ? AND enemy = ? AND act = ?")
                        .bind(game)
                        .bind(enemy)
                        .bind(act)
                        .execute(&mut *tx)
                        .await?;
                }
                for name in &changed {
                    put(&mut tx, name, true).await?;
                }
                tx.commit().await.context("Save act names")?;
                Ok(())
            })?;
        }
        known.acts = Some(current);
        Ok(())
    }
}

/// Returns whether it was stored: one that is there is only `replace`d on request.
pub(crate) async fn put(
    conn: &mut SqliteConnection,
    name: &ActName,
    replace: bool,
) -> Result<bool> {
    let sql = if replace {
        "INSERT INTO act_name (game, enemy, act, name) VALUES (?, ?, ?, ?)
         ON CONFLICT DO UPDATE SET name = excluded.name"
    } else {
        "INSERT INTO act_name (game, enemy, act, name) VALUES (?, ?, ?, ?) ON CONFLICT DO NOTHING"
    };
    let written = sqlx::query(sql)
        .bind(&name.game)
        .bind(&name.enemy)
        .bind(name.act)
        .bind(&name.name)
        .execute(&mut *conn)
        .await?
        .rows_affected();
    Ok(written > 0)
}
