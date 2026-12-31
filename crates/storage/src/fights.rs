//! `fights.sqlite`: recorded boss fights, with one movement file per attempt in
//! the folder `fights` beside it.
//!
//! It is apart from `data.sqlite` because it grows much larger, and is opened
//! the first time something needs it. An attempt is written while it goes on,
//! so a crash loses at most what wasn't added yet.
use super::*;
use flate2::{Compression, bufread::ZlibDecoder, write::ZlibEncoder};
use sqlx::{Row, Sqlite, Transaction, sqlite::SqliteRow};
use std::{
    io::{Read, Write},
    sync::Arc,
};
use veyveytool_fights::{
    Ticks,
    attempt::{FailsOn, Mark, Noted},
    contact::{Contact, PLAYER},
    gaps::Passed,
    health::BossHealth,
    record::{Category, Event, Header, Kind, Mode, Player, Thing, Timed, Value},
    rules::Rule,
};

pub const FIGHTS_FILE: &str = "fights.sqlite";
const MOVEMENT_DIR: &str = "fights";
/// Waits for another writer at the start. A transaction that reads first would
/// fail at once when someone else wrote in between.
const WRITE: &str = "BEGIN IMMEDIATE";

pub(crate) const FIGHTS_MIGRATIONS: &[(i64, &str, &str)] = &[
    (
        1,
        "fights",
        include_str!("../migrations/fights/0001_fights.sql"),
    ),
    (
        2,
        "rules",
        include_str!("../migrations/fights/0002_rules.sql"),
    ),
    (
        3,
        "passed",
        include_str!("../migrations/fights/0003_passed.sql"),
    ),
    (
        4,
        "undodged",
        include_str!("../migrations/fights/0004_undodged.sql"),
    ),
    (
        5,
        "angle",
        include_str!("../migrations/fights/0005_angle.sql"),
    ),
    (
        6,
        "saves",
        include_str!("../migrations/fights/0006_saves.sql"),
    ),
];

pub struct Fights {
    runtime: Runtime,
    pool: SqlitePool,
    movement: PathBuf,
}

/// One attempt as lists show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Attempt {
    pub id: i64,
    /// Counts the attempts at this boss, from 1.
    pub number: i64,
    pub header: Header,
    /// False while it is recorded, or when recording it was cut short.
    pub complete: bool,
    pub marks: Vec<Noted>,
    /// Contacts with the player, without the game's record of them.
    pub contacts: Vec<(Ticks, Contact)>,
    pub health: Vec<BossHealth>,
    /// How close the swings of bosses came, by when they began.
    pub passed: Vec<Passed>,
    /// The version of the rules that this was worked out by, `None` when it wasn't yet.
    pub passed_by: Option<i64>,
    /// Size of the movement file, `None` when it is gone.
    pub movement: Option<u64>,
    /// The [`FoughtSave`] it was played from, once that's known.
    pub save: Option<i64>,
}

/// A save that fights were played from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoughtSave {
    pub id: i64,
    /// What the save organizer calls it.
    pub key: String,
    /// Where it was.
    pub name: String,
}

/// An attempt that isn't known to be from any save, but by whom it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unplaced {
    pub id: i64,
    pub boss_name: String,
    pub player: Player,
    /// Unix time in milliseconds.
    pub began_at: i64,
}

/// The attempts at a boss from one save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoughtFrom {
    /// Of the save, see [`FoughtSave::id`].
    pub save: i64,
    pub boss: String,
    pub boss_name: String,
    pub attempts: i64,
}

/// A boss with recorded attempts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoughtBoss {
    pub key: String,
    pub name: String,
    pub attempts: i64,
    /// Unix time in milliseconds.
    pub last: i64,
}

static FIGHTS: OnceLock<Fights> = OnceLock::new();

/// The process-wide recorded fights in the data directory, opened on first use.
/// After a failure the next call tries again.
pub fn fights() -> Result<&'static Fights> {
    static OPENING: Mutex<()> = Mutex::new(());
    if let Some(fights) = FIGHTS.get() {
        return Ok(fights);
    }
    let _turn = OPENING.lock().unwrap_or_else(PoisonError::into_inner);
    if FIGHTS.get().is_none() {
        let _ = FIGHTS.set(Fights::open(&data_dir()?)?);
    }
    FIGHTS.get().context("The recorded fights aren't open")
}

/// Like [`fights`], but `None` when nothing was ever stored, so that asking
/// doesn't create anything.
pub fn fights_if_any() -> Result<Option<&'static Fights>> {
    any_fights().then(fights).transpose()
}

/// Whether anything was ever stored, without opening it.
pub fn any_fights() -> bool {
    data_dir().is_ok_and(|dir| dir.join(FIGHTS_FILE).exists())
}

impl Fights {
    pub fn open(dir: &Path) -> Result<Self> {
        let movement = dir.join(MOVEMENT_DIR);
        std::fs::create_dir_all(&movement)
            .with_context(|| format!("Create {}", movement.display()))?;
        let path = dir.join(FIGHTS_FILE);
        let runtime = Runtime::new()?;
        let pool = runtime.run(async move {
            let pool = connect(&path).await?;
            look_for_damage(&pool, &path, "PRAGMA quick_check").await?;
            migrate(&pool, &path, FIGHTS_MIGRATIONS).await?;
            Ok(pool)
        })?;
        let fights = Self {
            runtime,
            pool,
            movement,
        };
        fights.remove_unwanted()?;
        Ok(fights)
    }

    /// Where the movement of an attempt is, or would be.
    pub fn movement_path(&self, id: i64, began_at: i64) -> PathBuf {
        self.movement.join(file_name(id, began_at))
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        let pool = self.pool.clone();
        let key = key.to_owned();
        self.runtime.run(async move {
            Ok(
                sqlx::query_scalar("SELECT value FROM setting WHERE key = ?")
                    .bind(key)
                    .fetch_optional(&pool)
                    .await?,
            )
        })
    }

    pub fn save_setting(&self, key: &str, value: &str) -> Result<()> {
        let pool = self.pool.clone();
        let (key, value) = (key.to_owned(), value.to_owned());
        self.runtime.run(async move {
            sqlx::query(
                "INSERT INTO setting (key, value) VALUES (?, ?) \
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            )
            .bind(key)
            .bind(value)
            .execute(&pool)
            .await?;
            Ok(())
        })
    }

    /// Bytes that can still be written where the movement files are.
    pub fn free_space(&self) -> Result<u64> {
        free_space(&self.movement)
            .with_context(|| format!("Find the free space of {}", self.movement.display()))
    }

    pub fn categories(&self) -> Result<Vec<Category>> {
        let pool = self.pool.clone();
        self.runtime.run(async move {
            let mut rules: HashMap<i64, Vec<Rule>> = HashMap::new();
            for (category, rule) in
                sqlx::query_as::<_, (i64, String)>("SELECT category, rule FROM category_rule")
                    .fetch_all(&pool)
                    .await?
            {
                let rule = rule
                    .parse()
                    .with_context(|| format!("Unknown rule {rule}"))?;
                rules.entry(category).or_default().push(rule);
            }
            rules.values_mut().for_each(|rules| rules.sort_unstable());
            sqlx::query("SELECT id, key, name, fails_on FROM category ORDER BY id")
                .fetch_all(&pool)
                .await?
                .iter()
                .map(|row| {
                    let id = row.try_get("id")?;
                    Ok(Category {
                        id,
                        rules: rules.remove(&id).unwrap_or_default(),
                        key: row.try_get("key")?,
                        name: row.try_get("name")?,
                        fails_on: match row.try_get("fails_on")? {
                            "death" => FailsOn::Death,
                            "hit" => FailsOn::Hit,
                            other => bail!("Unknown rule {other}"),
                        },
                    })
                })
                .collect()
        })
    }

    /// Makes a category, or changes the one with that ID. Says which ID it has.
    pub fn save_category(
        &self,
        id: Option<i64>,
        name: &str,
        fails_on: FailsOn,
        rules: &[Rule],
    ) -> Result<i64> {
        let pool = self.pool.clone();
        let name = name.to_owned();
        let fails_on = match fails_on {
            FailsOn::Death => "death",
            FailsOn::Hit => "hit",
        };
        let rules = rules.to_vec();
        self.runtime.run(async move {
            let mut tx = pool.begin_with(WRITE).await?;
            let saved = match id {
                Some(id) => sqlx::query_scalar(
                    "UPDATE category SET name = ?, fails_on = ? WHERE id = ? RETURNING id",
                )
                .bind(name)
                .bind(fails_on)
                .bind(id),
                None => sqlx::query_scalar(
                    "INSERT INTO category (key, name, fails_on) \
                     VALUES (lower(hex(randomblob(16))), ?, ?) RETURNING id",
                )
                .bind(name)
                .bind(fails_on),
            };
            let id: i64 = saved
                .fetch_optional(&mut *tx)
                .await?
                .context("The category was deleted")?;
            sqlx::query("DELETE FROM category_rule WHERE category = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            for rule in rules {
                let rule: &str = rule.into();
                sqlx::query("INSERT OR IGNORE INTO category_rule (category, rule) VALUES (?, ?)")
                    .bind(id)
                    .bind(rule)
                    .execute(&mut *tx)
                    .await?;
            }
            tx.commit().await?;
            Ok(id)
        })
    }

    /// Fails when it still has fights, against any boss. The first one stays, so that
    /// there is always one.
    pub fn delete_category(&self, id: i64) -> Result<()> {
        let sql = "DELETE FROM category WHERE id = ? AND id > (SELECT min(id) FROM category)";
        self.execute(sql, vec![id])
            .context("Only a category without fights can be deleted")
    }

    /// How many fights each category has, against all bosses. Those without any
    /// aren't there.
    pub fn category_sizes(&self) -> Result<HashMap<i64, i64>> {
        let pool = self.pool.clone();
        self.runtime.run(async move {
            let sizes = sqlx::query_as("SELECT category, count(*) FROM attempt GROUP BY category");
            Ok(sizes.fetch_all(&pool).await?.into_iter().collect())
        })
    }

    /// The ID and the number of a new attempt. It is in the first category when its
    /// own was deleted, so that it is never lost.
    pub fn begin(&self, header: &Header) -> Result<(i64, i64)> {
        let pool = self.pool.clone();
        let header = header.clone();
        self.runtime.run(async move {
            Ok(sqlx::query_as(
                "INSERT INTO attempt (game, boss, number, boss_name, category, mode, began_at, \
                 game_version, player_name, play_time) VALUES (?1, ?2, (SELECT coalesce(max(number), 0) + 1 FROM attempt \
                 WHERE game = ?1 AND boss = ?2), ?3, coalesce((SELECT id FROM category \
                 WHERE id = ?4), (SELECT min(id) FROM category)), ?5, ?6, ?7, ?8, ?9) \
                 RETURNING id, number",
            )
            .bind(header.game)
            .bind(header.boss)
            .bind(header.boss_name)
            .bind(header.category)
            .bind(mode_name(header.mode))
            .bind(header.began_at)
            .bind(header.game_version)
            .bind(header.player.as_ref().map(|player| &player.name))
            .bind(header.player.as_ref().map(|player| player.play_time))
            .fetch_one(&pool)
            .await?)
        })
    }

    /// Adds what happened next, all of it or nothing. `first` is how many events
    /// the attempt already has.
    pub fn add(
        &self,
        attempt: i64,
        first: usize,
        events: impl Into<Arc<Vec<Timed>>>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let events = events.into();
        self.runtime.run(async move {
            let mut tx = pool.begin_with(WRITE).await?;
            for (seq, timed) in (first as i64..).zip(&*events) {
                insert(&mut tx, attempt, seq, timed).await?;
            }
            tx.commit().await?;
            Ok(())
        })
    }

    /// Whether an attempt is still there.
    pub fn has(&self, attempt: i64) -> Result<bool> {
        let pool = self.pool.clone();
        self.runtime.run(async move {
            let sql = "SELECT EXISTS (SELECT 1 FROM attempt WHERE id = ?)";
            let there = sqlx::query_scalar(sql).bind(attempt);
            Ok(there.fetch_one(&pool).await?)
        })
    }

    pub fn finish(&self, attempt: i64) -> Result<()> {
        self.execute(
            "UPDATE attempt SET complete = 1 WHERE id = ?",
            vec![attempt],
        )
    }

    /// Keeps how close the swings of bosses came in an attempt, in place of what was
    /// worked out before. `by` is the version of the rules. An attempt that was deleted
    /// meanwhile stays deleted.
    pub fn save_passed(&self, attempt: i64, by: i64, swings: Vec<Passed>) -> Result<()> {
        let pool = self.pool.clone();
        self.runtime.run(async move {
            let mut tx = pool.begin_with(WRITE).await?;
            let kept = sqlx::query("UPDATE attempt SET passed_by = ? WHERE id = ?")
                .bind(by)
                .bind(attempt);
            if kept.execute(&mut *tx).await?.rows_affected() == 0 {
                return Ok(());
            }
            sqlx::query("DELETE FROM passed WHERE attempt = ?")
                .bind(attempt)
                .execute(&mut *tx)
                .await?;
            for (seq, one) in (0_i64..).zip(&swings) {
                sqlx::query(
                    "INSERT INTO passed (attempt, seq, thing, starts, ends, animation, attack, \
                     gap, gap_to_all, gap_undodged, angle) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                )
                .bind(attempt)
                .bind(seq)
                .bind(one.thing)
                .bind(to_i64(one.from, "time")?)
                .bind(to_i64(one.until, "time")?)
                .bind(one.animation)
                .bind(one.attack)
                .bind(one.gap)
                .bind(one.gap_to_all)
                .bind(one.gap_undodged)
                .bind(one.angle)
                .execute(&mut *tx)
                .await?;
            }
            tx.commit().await?;
            Ok(())
        })
    }

    pub fn set_mode(&self, attempt: i64, mode: Mode) -> Result<()> {
        let sql = match mode {
            Mode::Attempt => "UPDATE attempt SET mode = 'attempt' WHERE id = ?",
            Mode::Practice => "UPDATE attempt SET mode = 'practice' WHERE id = ?",
        };
        self.execute(sql, vec![attempt])
    }

    pub fn set_category(&self, attempt: i64, category: i64) -> Result<()> {
        self.execute(
            "UPDATE attempt SET category = ? WHERE id = ?",
            vec![category, attempt],
        )
    }

    /// The attempts at every boss that may still turn out to be from a save.
    pub fn unplaced(&self, game: &str) -> Result<Vec<Unplaced>> {
        let pool = self.pool.clone();
        let game = game.to_owned();
        self.runtime.run(async move {
            let rows = sqlx::query(
                "SELECT id, boss_name, player_name, play_time, began_at FROM attempt \
                 WHERE game = ? AND save IS NULL AND player_name IS NOT NULL ORDER BY began_at, id",
            )
            .bind(game)
            .fetch_all(&pool)
            .await?;
            let mut unplaced = Vec::new();
            for row in &rows {
                if let Some(player) = player(row)? {
                    unplaced.push(Unplaced {
                        id: row.try_get("id")?,
                        boss_name: row.try_get("boss_name")?,
                        player,
                        began_at: row.try_get("began_at")?,
                    });
                }
            }
            Ok(unplaced)
        })
    }

    /// Notes from which saves attempts were, each with the key and name of its
    /// save.
    pub fn place(&self, attempts: Vec<(i64, String, String)>) -> Result<()> {
        let pool = self.pool.clone();
        self.runtime.run(async move {
            let mut tx = pool.begin_with(WRITE).await?;
            for (attempt, key, name) in attempts {
                let save: i64 = sqlx::query_scalar(
                    "INSERT INTO save (key, name) VALUES (?, ?) \
                     ON CONFLICT (key) DO UPDATE SET name = excluded.name RETURNING id",
                )
                .bind(key)
                .bind(name)
                .fetch_one(&mut *tx)
                .await?;
                sqlx::query("UPDATE attempt SET save = ? WHERE id = ?")
                    .bind(save)
                    .bind(attempt)
                    .execute(&mut *tx)
                    .await?;
            }
            tx.commit().await?;
            Ok(())
        })
    }

    /// Every save that attempts are from.
    pub fn saves(&self) -> Result<Vec<FoughtSave>> {
        let pool = self.pool.clone();
        self.runtime.run(async move {
            let rows: Vec<(i64, String, String)> =
                sqlx::query_as("SELECT id, key, name FROM save ORDER BY id")
                    .fetch_all(&pool)
                    .await?;
            Ok((rows.into_iter())
                .map(|(id, key, name)| FoughtSave { id, key, name })
                .collect())
        })
    }

    /// The bosses that were fought from each save, the last one first.
    pub fn fought_from(&self) -> Result<Vec<FoughtFrom>> {
        let pool = self.pool.clone();
        self.runtime.run(async move {
            let rows: Vec<(i64, String, String, i64, i64)> = sqlx::query_as(
                "SELECT save, boss, boss_name, count(*), max(began_at) FROM attempt \
                 WHERE save IS NOT NULL GROUP BY save, game, boss ORDER BY max(began_at) DESC",
            )
            .fetch_all(&pool)
            .await?;
            Ok(rows
                .into_iter()
                .map(|(save, boss, boss_name, attempts, _)| FoughtFrom {
                    save,
                    boss,
                    boss_name,
                    attempts,
                })
                .collect())
        })
    }

    /// The bosses with attempts, the last one fought first.
    pub fn bosses(&self, game: &str) -> Result<Vec<FoughtBoss>> {
        let pool = self.pool.clone();
        let game = game.to_owned();
        self.runtime.run(async move {
            // With max(), SQLite takes the other columns from the newest row.
            let rows: Vec<(String, String, i64, i64)> = sqlx::query_as(
                "SELECT boss, boss_name, count(*), max(began_at) FROM attempt WHERE game = ? \
                 GROUP BY boss ORDER BY max(began_at) DESC",
            )
            .bind(game)
            .fetch_all(&pool)
            .await?;
            Ok(rows
                .into_iter()
                .map(|(key, name, attempts, last)| FoughtBoss {
                    key,
                    name,
                    attempts,
                    last,
                })
                .collect())
        })
    }

    /// All attempts at a boss in every category, the oldest first.
    pub fn attempts(&self, game: &str, boss: &str) -> Result<Vec<Attempt>> {
        let pool = self.pool.clone();
        let (game, boss) = (game.to_owned(), boss.to_owned());
        let mut attempts = self.runtime.run(async move {
            // One transaction, so that all of it is from the same moment.
            let mut tx = pool.begin().await?;
            let mut attempts = Vec::new();
            for row in sqlx::query(
                "SELECT * FROM attempt WHERE game = ? AND boss = ? ORDER BY began_at, id",
            )
            .bind(&game)
            .bind(&boss)
            .fetch_all(&mut *tx)
            .await?
            {
                attempts.push(Attempt {
                    id: row.try_get("id")?,
                    number: row.try_get("number")?,
                    header: header(&row)?,
                    complete: row.try_get("complete")?,
                    marks: Vec::new(),
                    contacts: Vec::new(),
                    health: Vec::new(),
                    passed: Vec::new(),
                    passed_by: row.try_get("passed_by")?,
                    movement: None,
                    save: row.try_get("save")?,
                });
            }
            let places: HashMap<i64, usize> = attempts
                .iter()
                .enumerate()
                .map(|(place, attempt)| (attempt.id, place))
                .collect();
            for row in sqlx::query(
                "SELECT mark.* FROM mark JOIN attempt ON attempt.id = mark.attempt \
                 WHERE game = ? AND boss = ? ORDER BY mark.attempt, seq",
            )
            .bind(&game)
            .bind(&boss)
            .fetch_all(&mut *tx)
            .await?
            {
                attempts[places[&row.try_get("attempt")?]]
                    .marks
                    .push(Noted {
                        at: at(&row)?,
                        mark: mark(&row)?,
                    });
            }
            for row in sqlx::query(
                "SELECT contact.attempt, seq, at, attacker, victim, attack, player_table, landed, \
                 damage, stamina_damage, stagger, hp_before, caller, switches, NULL AS record \
                 FROM contact JOIN attempt ON attempt.id = contact.attempt \
                 WHERE game = ? AND boss = ? AND victim = ? ORDER BY contact.attempt, seq",
            )
            .bind(&game)
            .bind(&boss)
            .bind(PLAYER)
            .fetch_all(&mut *tx)
            .await?
            {
                attempts[places[&row.try_get("attempt")?]]
                    .contacts
                    .push((at(&row)?, contact(&row)?));
            }
            for (attempt, thing, param) in sqlx::query_as::<_, (i64, i64, i64)>(
                "SELECT thing.attempt, number, param FROM thing \
                 JOIN (SELECT id FROM attempt WHERE game = ? AND boss = ?) ON id = thing.attempt \
                 WHERE kind = 'boss' ORDER BY thing.attempt, seq",
            )
            .bind(&game)
            .bind(&boss)
            .fetch_all(&mut *tx)
            .await?
            {
                attempts[places[&attempt]].health.push(BossHealth {
                    thing: to_u32(thing, "character")?,
                    param: to_u32(param, "NPC parameter")?,
                    ..BossHealth::default()
                });
            }
            // With the same numbers as the index `changed_health`, or it isn't used.
            for (attempt, at, thing, value, now) in sqlx::query_as::<_, (i64, i64, i64, i64, i64)>(
                "SELECT changed.attempt, at, thing, value, now FROM changed \
                     JOIN (SELECT id FROM attempt WHERE game = ? AND boss = ?) \
                     ON id = changed.attempt \
                     WHERE value IN (1, 2) AND thing <> 0 ORDER BY changed.attempt, seq",
            )
            .bind(&game)
            .bind(&boss)
            .fetch_all(&mut *tx)
            .await?
            {
                let health = attempts[places[&attempt]]
                    .health
                    .iter_mut()
                    .find(|boss| i64::from(boss.thing) == thing);
                // Someone else, such as an enemy that was locked on to.
                let Some(health) = health else { continue };
                if value == Value::Hp as i64 {
                    health.changes.push((at.max(0) as Ticks, now));
                } else {
                    health.max = health.max.max(now);
                }
            }
            for row in sqlx::query(
                "SELECT passed.* FROM passed JOIN attempt ON attempt.id = passed.attempt \
                 WHERE game = ? AND boss = ? ORDER BY passed.attempt, seq",
            )
            .bind(&game)
            .bind(&boss)
            .fetch_all(&mut *tx)
            .await?
            {
                let place = places[&row.try_get("attempt")?];
                attempts[place].passed.push(passed(&row)?);
            }
            Ok(attempts)
        })?;
        for attempt in &mut attempts {
            attempt.movement =
                std::fs::metadata(self.movement_path(attempt.id, attempt.header.began_at))
                    .ok()
                    .map(|file| file.len());
        }
        Ok(attempts)
    }

    /// Everything that happened in an attempt, by time.
    pub fn events(&self, attempt: i64) -> Result<Vec<Timed>> {
        self.read_events(attempt, TABLES, &[])
    }

    /// What everyone did to each other in an attempt, by time: who took part, its
    /// marks, animations, contacts and acts, without the game's own records and what
    /// the AI remembered, and what is looked at to tell why things went as they did.
    /// Of the effects on everyone but the player, it only has `effects`.
    /// Far quicker than all [`events`](Self::events).
    pub fn outline(&self, attempt: i64, effects: &[u32]) -> Result<Vec<Timed>> {
        self.read_events(attempt, OUTLINE, effects)
    }

    /// What was shot in an attempt and by whom, which the [`outline`](Self::outline) doesn't
    /// have.
    pub fn projectiles(&self, attempt: i64) -> Result<Vec<Timed>> {
        self.read_events(attempt, PROJECTILES, &[])
    }

    fn read_events(
        &self,
        attempt: i64,
        tables: &'static [(&'static str, ReadEvent)],
        effects: &[u32],
    ) -> Result<Vec<Timed>> {
        let pool = self.pool.clone();
        let effects = format!("{effects:?}");
        self.runtime.run(async move {
            let mut tx = pool.begin().await?;
            let mut events: Vec<(i64, Timed)> = Vec::new();
            for (sql, read) in tables {
                let query = sqlx::query(*sql).bind(attempt).bind(&effects);
                for row in query.fetch_all(&mut *tx).await? {
                    events.push((
                        row.try_get("seq")?,
                        Timed {
                            at: at(&row)?,
                            event: read(&row)?,
                        },
                    ));
                }
            }
            // A hit belongs to when its frame began, which can be before the end
            // of the last frame, and it can arrive a few frames late.
            events.sort_by_key(|(seq, timed)| (timed.at, *seq));
            Ok(events.into_iter().map(|(_, timed)| timed).collect())
        })
    }

    /// Deletes attempts with all that was recorded of them.
    pub fn delete(&self, attempts: &[i64]) -> Result<()> {
        self.forget(attempts, true)
    }

    /// Deletes only where everyone was, for which statistics use what is
    /// in the database.
    pub fn delete_movement(&self, attempts: &[i64]) -> Result<()> {
        self.forget(attempts, false)
    }

    /// Bytes taken by the database and by the movement files.
    pub fn size(&self) -> Result<(u64, u64)> {
        let pool = self.pool.clone();
        let database: i64 = self.runtime.run(async move {
            Ok(sqlx::query_scalar(
                "SELECT (page_count - freelist_count) * page_size \
                 FROM pragma_page_count, pragma_freelist_count, pragma_page_size",
            )
            .fetch_one(&pool)
            .await?)
        })?;
        let mut movement = 0;
        for file in std::fs::read_dir(&self.movement)
            .with_context(|| format!("Read {}", self.movement.display()))?
        {
            // A file can go away between listing and asking for its size.
            movement += file?.metadata().map_or(0, |file| file.len());
        }
        Ok((database.max(0) as u64, movement))
    }

    /// The database is changed before any file is removed: a crash in between
    /// leaves a file to remove later, never an attempt that lost its file.
    fn forget(&self, attempts: &[i64], events: bool) -> Result<()> {
        let pool = self.pool.clone();
        let attempts = attempts.to_vec();
        self.runtime.run(async move {
            let mut tx = pool.begin_with(WRITE).await?;
            for id in attempts {
                let began_at: Option<i64> =
                    sqlx::query_scalar("SELECT began_at FROM attempt WHERE id = ?")
                        .bind(id)
                        .fetch_optional(&mut *tx)
                        .await?;
                let Some(began_at) = began_at else { continue };
                sqlx::query("INSERT OR IGNORE INTO unwanted_file (name) VALUES (?)")
                    .bind(file_name(id, began_at))
                    .execute(&mut *tx)
                    .await?;
                if events {
                    sqlx::query("DELETE FROM attempt WHERE id = ?")
                        .bind(id)
                        .execute(&mut *tx)
                        .await?;
                }
            }
            tx.commit().await?;
            Ok(())
        })?;
        self.remove_unwanted()
    }

    /// Removes the files of deleted attempts. One that can't be removed now,
    /// such as on Windows while it is being read, is tried again next time.
    fn remove_unwanted(&self) -> Result<()> {
        let pool = self.pool.clone();
        let dir = self.movement.clone();
        self.runtime.run(async move {
            let names: Vec<String> = sqlx::query_scalar("SELECT name FROM unwanted_file")
                .fetch_all(&pool)
                .await?;
            for name in names {
                let gone = match std::fs::remove_file(dir.join(&name)) {
                    Ok(()) => true,
                    Err(error) => error.kind() == std::io::ErrorKind::NotFound,
                };
                if gone {
                    sqlx::query("DELETE FROM unwanted_file WHERE name = ?")
                        .bind(name)
                        .execute(&pool)
                        .await?;
                }
            }
            Ok(())
        })
    }

    fn execute(&self, sql: &'static str, values: Vec<i64>) -> Result<()> {
        let pool = self.pool.clone();
        self.runtime.run(async move {
            let mut query = sqlx::query(sql);
            for value in values {
                query = query.bind(value);
            }
            query.execute(&pool).await?;
            Ok(())
        })
    }
}

#[cfg(unix)]
fn free_space(dir: &Path) -> std::io::Result<u64> {
    let disk = rustix::fs::statvfs(dir)?;
    Ok(disk.f_bavail.saturating_mul(disk.f_frsize))
}

#[cfg(windows)]
fn free_space(dir: &Path) -> std::io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let dir: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: `dir` ends with a zero, `free` is written to, and the other two
    // are optional.
    let found = unsafe {
        GetDiskFreeSpaceExW(
            dir.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if found == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(free)
}

/// The time keeps a file apart from one that an attempt with the same ID had
/// before the database was restored from a backup.
fn file_name(id: i64, began_at: i64) -> String {
    format!("{began_at}-{id}.move")
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Attempt => "attempt",
        Mode::Practice => "practice",
    }
}

fn player(row: &SqliteRow) -> Result<Option<Player>> {
    let name: Option<String> = row.try_get("player_name")?;
    let play_time: Option<u32> = row.try_get("play_time")?;
    let known = name.zip(play_time);
    Ok(known.map(|(name, play_time)| Player { name, play_time }))
}

fn header(row: &SqliteRow) -> Result<Header> {
    Ok(Header {
        game: row.try_get("game")?,
        boss: row.try_get("boss")?,
        boss_name: row.try_get("boss_name")?,
        category: row.try_get("category")?,
        mode: match row.try_get("mode")? {
            "attempt" => Mode::Attempt,
            "practice" => Mode::Practice,
            other => bail!("Unknown mode {other}"),
        },
        began_at: row.try_get("began_at")?,
        game_version: row.try_get("game_version")?,
        player: player(row)?,
    })
}

type ReadEvent = fn(&SqliteRow) -> Result<Event>;

const MARKS: (&str, ReadEvent) = ("SELECT * FROM mark WHERE attempt = ?", |row| {
    Ok(Event::Mark(mark(row)?))
});

const ANIMATIONS: (&str, ReadEvent) = ("SELECT * FROM animation WHERE attempt = ?", |row| {
    Ok(Event::Animation {
        thing: number(row, "thing")?,
        id: row.try_get("animation")?,
        from: row.try_get("starts")?,
        length: row.try_get("length")?,
        over: row.try_get("over")?,
    })
});

const MISSED: (&str, ReadEvent) = ("SELECT * FROM missed WHERE attempt = ?", |row| {
    Ok(Event::Missed {
        hits: number(row, "hits")?,
        frames: number(row, "frames")?,
    })
});

fn act(row: &SqliteRow) -> Result<Event> {
    Ok(Event::Act {
        thing: number(row, "thing")?,
        act: row.try_get("act")?,
        distance: row.try_get("distance")?,
        angle: row.try_get("angle")?,
        memory: unpacked(row, "memory")?,
    })
}

fn changed(row: &SqliteRow) -> Result<Event> {
    Ok(Event::Changed {
        thing: number(row, "thing")?,
        value: value(row.try_get("value")?)?,
        detail: row.try_get("detail")?,
        now: row.try_get("now")?,
    })
}

fn thing(row: &SqliteRow) -> Result<Event> {
    Ok(Event::Thing(Thing {
        number: number(row, "number")?,
        kind: match row.try_get("kind")? {
            "player" => Kind::Player,
            "boss" => Kind::Boss,
            "other" => Kind::Other,
            "projectile" => Kind::Projectile,
            other => bail!("Unknown kind {other}"),
        },
        model: number(row, "model")?,
        param: number(row, "param")?,
        owner: optional_number(row, "owner")?,
    }))
}

/// How to load the kinds of events that say what everyone did.
const OUTLINE: &[(&str, ReadEvent)] = &[
    MARKS,
    (
        "SELECT * FROM thing WHERE attempt = ? AND kind <> 'projectile'",
        thing,
    ),
    ANIMATIONS,
    (
        "SELECT seq, at, attacker, victim, attack, player_table, landed, damage, stamina_damage, \
         stagger, hp_before, caller, switches, NULL AS record FROM contact WHERE attempt = ?",
        |row| Ok(Event::Contact(contact(row)?)),
    ),
    (
        "SELECT seq, at, thing, act, distance, angle, NULL AS memory FROM act WHERE attempt = ?",
        act,
    ),
    MISSED,
    // Equipment, stamina and distance, the health and stance of everyone else and where
    // the player is from them, which weapon is in each hand and how they are held, whether a
    // Great Rune is active, No Death, the act that a boss is made to pick, and the status
    // effects that build up on bosses. See [`Value`],
    // [`veyveytool_fights::record::Setup`] and [`veyveytool_fights::record::Tool`].
    (
        "SELECT * FROM changed WHERE attempt = ? AND (value IN (9, 17, 18) \
         OR value IN (1, 2, 4, 19, 20) AND thing <> 0 OR value = 14 AND detail IN (13, 16, 17, 18) \
         OR value = 12 AND detail IN (1, 12))",
        changed,
    ),
    // Effects on the player that could be buffs. What comes and goes all the time
    // belongs to how they move and is most of all effects.
    (
        "SELECT * FROM changed WHERE attempt = ?1 AND value = 5 AND thing = 0 \
         AND detail IN (SELECT detail FROM changed WHERE attempt = ?1 AND value = 5 \
         AND thing = 0 GROUP BY detail HAVING count(*) <= 40)",
        changed,
    ),
    // The effects on bosses that were asked for, as JSON.
    (
        "SELECT * FROM changed WHERE attempt = ?1 AND value = 5 AND thing <> 0 \
         AND detail IN (SELECT value FROM json_each(?2))",
        changed,
    ),
];

const PROJECTILES: &[(&str, ReadEvent)] = &[(
    "SELECT * FROM thing WHERE attempt = ? AND kind = 'projectile'",
    thing,
)];

/// How to load each kind of event of one attempt.
const TABLES: &[(&str, ReadEvent)] = &[
    MARKS,
    ("SELECT * FROM thing WHERE attempt = ?", thing),
    ANIMATIONS,
    ("SELECT * FROM contact WHERE attempt = ?", |row| {
        Ok(Event::Contact(contact(row)?))
    }),
    ("SELECT * FROM act WHERE attempt = ?", act),
    ("SELECT * FROM changed WHERE attempt = ?", changed),
    MISSED,
];

/// SQLite has no "not a number" and would refuse the whole batch over one.
fn finite(value: f32) -> f32 {
    if value.is_nan() { 0. } else { value }
}

async fn insert(
    tx: &mut Transaction<'_, Sqlite>,
    attempt: i64,
    seq: i64,
    Timed { at, event }: &Timed,
) -> Result<()> {
    let start = |sql: &'static str| -> Result<_> {
        Ok(sqlx::query(sql)
            .bind(attempt)
            .bind(seq)
            .bind(to_i64(*at, "time")?))
    };
    let query = match event {
        Event::Mark(mark) => {
            let (kind, thing, value) = match *mark {
                Mark::Began => ("began", None, None),
                Mark::JoinedLate => ("joined late", None, None),
                Mark::CanBeMarked => ("can be marked", None, None),
                Mark::Bar { thing, name } => ("bar", Some(thing), Some(name)),
                Mark::BarShown { thing, shown } => ("bar shown", Some(thing), Some(shown.into())),
                Mark::Down { thing, down } => ("down", Some(thing), Some(down.into())),
                Mark::Cutscene { on } => ("cutscene", None, Some(on.into())),
                Mark::PlayerDied => ("player died", None, None),
                Mark::Ended => ("ended", None, None),
                Mark::Defeated => ("defeated", None, None),
                Mark::PlayerLeft => ("player left", None, None),
                Mark::Interrupted => ("interrupted", None, None),
            };
            start(
                "INSERT INTO mark (attempt, seq, at, kind, thing, value) VALUES (?, ?, ?, ?, ?, ?)",
            )?
            .bind(kind)
            .bind(thing)
            .bind(value)
        }
        Event::Thing(thing) => start(
            "INSERT INTO thing (attempt, seq, at, number, kind, model, param, owner) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )?
        .bind(thing.number)
        .bind(match thing.kind {
            Kind::Player => "player",
            Kind::Boss => "boss",
            Kind::Other => "other",
            Kind::Projectile => "projectile",
        })
        .bind(thing.model)
        .bind(thing.param)
        .bind(thing.owner),
        Event::Animation {
            thing,
            id,
            from,
            length,
            over,
        } => start(
            "INSERT INTO animation (attempt, seq, at, thing, animation, starts, length, over) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )?
        .bind(*thing)
        .bind(*id)
        .bind(finite(*from))
        .bind(finite(*length))
        .bind(*over),
        Event::Contact(contact) => start(
            "INSERT INTO contact (attempt, seq, at, attacker, victim, attack, player_table, \
             landed, damage, stamina_damage, stagger, hp_before, caller, switches, record) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )?
        .bind(contact.attacker)
        .bind(contact.victim)
        .bind(contact.attack)
        .bind(contact.player_table)
        .bind(contact.landed)
        .bind(contact.damage)
        .bind(contact.stamina_damage)
        .bind(contact.stagger)
        .bind(contact.hp_before)
        .bind(contact.caller)
        .bind(contact.switches)
        .bind(pack(&contact.record)?),
        Event::Act {
            thing,
            act,
            distance,
            angle,
            memory,
        } => start(
            "INSERT INTO act (attempt, seq, at, thing, act, distance, angle, memory) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )?
        .bind(*thing)
        .bind(*act)
        .bind(finite(*distance))
        .bind(finite(*angle))
        .bind(pack(memory)?),
        Event::Changed {
            thing,
            value,
            detail,
            now,
        } => start(
            "INSERT INTO changed (attempt, seq, at, thing, value, detail, now) \
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )?
        .bind(*thing)
        .bind(*value as i64)
        .bind(*detail)
        .bind(*now),
        Event::Missed { hits, frames } => {
            start("INSERT INTO missed (attempt, seq, at, hits, frames) VALUES (?, ?, ?, ?, ?)")?
                .bind(*hits)
                .bind(*frames)
        }
    };
    query.execute(&mut **tx).await?;
    Ok(())
}

fn at(row: &SqliteRow) -> Result<Ticks> {
    let at: i64 = row.try_get("at")?;
    u64::try_from(at).with_context(|| format!("Stored time {at} is out of range"))
}

fn number(row: &SqliteRow, column: &str) -> Result<u32> {
    to_u32(row.try_get(column)?, column)
}

fn passed(row: &SqliteRow) -> Result<Passed> {
    let ticks = |column| -> Result<Ticks> {
        let ticks: i64 = row.try_get(column)?;
        Ok(ticks.max(0) as Ticks)
    };
    Ok(Passed {
        thing: number(row, "thing")?,
        from: ticks("starts")?,
        until: ticks("ends")?,
        animation: number(row, "animation")?,
        attack: number(row, "attack")?,
        gap: row.try_get("gap")?,
        gap_to_all: row.try_get("gap_to_all")?,
        gap_undodged: row.try_get("gap_undodged")?,
        angle: row.try_get("angle")?,
    })
}

fn optional_number(row: &SqliteRow, column: &str) -> Result<Option<u32>> {
    row.try_get::<Option<i64>, _>(column)?
        .map(|value| to_u32(value, column))
        .transpose()
}

fn mark(row: &SqliteRow) -> Result<Mark> {
    let on = || -> Result<bool> { Ok(row.try_get("value")?) };
    Ok(match row.try_get("kind")? {
        "began" => Mark::Began,
        "joined late" => Mark::JoinedLate,
        "can be marked" => Mark::CanBeMarked,
        "bar" => Mark::Bar {
            thing: number(row, "thing")?,
            name: row.try_get("value")?,
        },
        "bar shown" => Mark::BarShown {
            thing: number(row, "thing")?,
            shown: on()?,
        },
        "down" => Mark::Down {
            thing: number(row, "thing")?,
            down: on()?,
        },
        "cutscene" => Mark::Cutscene { on: on()? },
        "player died" => Mark::PlayerDied,
        "ended" => Mark::Ended,
        "defeated" => Mark::Defeated,
        "player left" => Mark::PlayerLeft,
        "interrupted" => Mark::Interrupted,
        other => bail!("Unknown mark {other}"),
    })
}

fn contact(row: &SqliteRow) -> Result<Contact> {
    Ok(Contact {
        attacker: optional_number(row, "attacker")?,
        victim: number(row, "victim")?,
        attack: number(row, "attack")?,
        player_table: row.try_get("player_table")?,
        landed: row.try_get("landed")?,
        damage: row.try_get("damage")?,
        stamina_damage: row.try_get("stamina_damage")?,
        stagger: row.try_get("stagger")?,
        hp_before: row.try_get("hp_before")?,
        caller: number(row, "caller")?,
        switches: number(row, "switches")?,
        record: unpacked(row, "record")?,
    })
}

/// Nothing for a column that wasn't asked for.
fn unpacked(row: &SqliteRow, column: &str) -> Result<Vec<u8>> {
    Ok(row
        .try_get::<Option<&[u8]>, _>(column)?
        .map(unpack)
        .transpose()?
        .unwrap_or_default())
}

fn value(number: i64) -> Result<Value> {
    u8::try_from(number)
        .ok()
        .and_then(Value::from_repr)
        .with_context(|| format!("Unknown value {number}"))
}

fn pack(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::default());
    packed.write_all(bytes)?;
    Ok(packed.finish()?)
}

fn unpack(packed: &[u8]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    ZlibDecoder::new(packed)
        .read_to_end(&mut bytes)
        .context("Unpack a stored record")?;
    Ok(bytes)
}

#[cfg(test)]
mod tests;
