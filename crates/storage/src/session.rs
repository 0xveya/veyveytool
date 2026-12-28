//! `session.sqlite`: disposable per-machine state (detached pane windows,
//! canvas cameras) as JSON values by key.
//!
//! Unlike `data.sqlite`, nothing here is precious: a session database that
//! is damaged is moved aside (kept as `session.sqlite.broken-<time>`) and
//! started fresh instead of blocking the app. A newer schema is still left
//! alone. `detached-panes.toml` from the config folder is imported once.
use super::*;
use std::time::Instant;

pub const SESSION_FILE: &str = "session.sqlite";

pub(crate) const SESSION_MIGRATIONS: &[(i64, &str, &str)] = &[
    (
        1,
        "session",
        include_str!("../migrations/session/0001_session.sql"),
    ),
    (
        2,
        "cache",
        include_str!("../migrations/session/0002_cache.sql"),
    ),
];

/// Legacy files and the session key each becomes.
const LEGACY: &[(&str, &str)] = &[("detached-panes.toml", "detached-panes")];

pub struct Session {
    pub(crate) runtime: Runtime,
    pub(crate) pool: SqlitePool,
    warnings: Vec<String>,
}

static SESSION: OnceLock<Result<Session, String>> = OnceLock::new();

/// The process-wide session store in the data directory, opened on first use.
pub fn session() -> Result<&'static Session> {
    SESSION
        .get_or_init(|| {
            data_dir()
                .and_then(|dir| Session::open(&dir, legacy_dir().as_deref()))
                .map_err(|error| format!("{error:#}"))
        })
        .as_ref()
        .map_err(|error| anyhow::anyhow!("{error}"))
}

impl Session {
    pub fn open(dir: &Path, legacy: Option<&Path>) -> Result<Self> {
        std::fs::create_dir_all(dir).with_context(|| format!("Create {}", dir.display()))?;
        let path = dir.join(SESSION_FILE);
        let runtime = Runtime::new()?;
        let (pool, warnings) = runtime.run({
            let legacy = legacy.map(Path::to_path_buf);
            async move {
                let mut warnings = Vec::new();
                let pool = match open_checked(&path).await {
                    Ok(pool) => pool,
                    Err(error) if !is_damaged(&error) => return Err(error),
                    Err(error) => {
                        let aside = set_aside(&path).await?;
                        warnings.push(format!(
                            "Window positions were reset: {} could not be used ({error:#}); kept as {}",
                            path.display(),
                            aside.display()
                        ));
                        open_checked(&path).await?
                    }
                };
                if let Some(dir) = legacy {
                    for (file, key) in LEGACY {
                        if let Err(error) = import(&pool, &dir.join(file), file, key).await {
                            warnings.push(format!(
                                "Kept {} as it is: it could not be imported ({error:#})",
                                dir.join(file).display()
                            ));
                        }
                    }
                }
                Ok((pool, warnings))
            }
        })?;
        Ok(Self {
            runtime,
            pool,
            warnings,
        })
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// The JSON stored under `key`.
    pub fn get(&self, key: &str) -> Result<Option<String>> {
        let pool = self.pool.clone();
        let key = key.to_owned();
        self.runtime.run(async move {
            Ok(
                sqlx::query_scalar("SELECT data FROM session_item WHERE key = ?")
                    .bind(key)
                    .fetch_optional(&pool)
                    .await?,
            )
        })
    }

    /// Store `value` (any serde value) under `key`. Blocks; call it off the
    /// UI thread.
    pub fn set(&self, key: &str, value: &impl serde::Serialize) -> Result<()> {
        let data = serde_json::to_string(value)?;
        let pool = self.pool.clone();
        let key = key.to_owned();
        self.runtime.run(async move {
            put(&pool, &key, &data).await?;
            Ok(())
        })
    }

    /// The value under `key` read as `T`, if present. A stored `null` (what
    /// [`set`](Self::set) writes for `None`) counts as nothing stored.
    pub fn load<T: serde::de::DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        match self.get(key)? {
            Some(data) => {
                serde_json::from_str(&data).with_context(|| format!("Read session {key:?}"))
            }
            None => Ok(None),
        }
    }
}

async fn open_checked(path: &Path) -> Result<SqlitePool> {
    let pool = connect(path).await?;
    match check(&pool, path).await {
        Ok(()) => Ok(pool),
        Err(error) => {
            // Windows doesn't move a file that is still open.
            pool.close().await;
            Err(error)
        }
    }
}

async fn check(pool: &SqlitePool, path: &Path) -> Result<()> {
    migrate(pool, path, SESSION_MIGRATIONS).await?;
    // Not the cache, which is large; what can't be read there is made again.
    look_for_damage(pool, path, "PRAGMA quick_check(session_item)").await
}

/// Moves a damaged database and its logs out of the way, and says where to.
async fn set_aside(path: &Path) -> Result<PathBuf> {
    let beside = |path: &Path, suffix| PathBuf::from(format!("{}{suffix}", path.display()));
    let aside = path.with_extension(format!("sqlite.broken-{}", now()));
    for suffix in ["", "-wal", "-shm"] {
        match rename_when_closed(&beside(path, suffix), &beside(&aside, suffix)).await {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(error).with_context(|| format!("Move {} aside", path.display()));
            }
            _ => {}
        }
    }
    Ok(aside)
}

/// Renames a file. On Windows it waits a moment for whoever still has it open:
/// SQLite's thread closes the file a little after the pool says so, and virus
/// scanners look at files that just changed. The runtime's only thread stays
/// free, as it may be what the closing waits for.
async fn rename_when_closed(from: &Path, to: &Path) -> std::io::Result<()> {
    const SHARING_VIOLATION: i32 = 32;
    let give_up = Instant::now() + Duration::from_secs(2);
    loop {
        match std::fs::rename(from, to) {
            Err(error)
                if cfg!(windows)
                    && error.raw_os_error() == Some(SHARING_VIOLATION)
                    && Instant::now() < give_up =>
            {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            result => return result,
        }
    }
}

async fn put(pool: &SqlitePool, key: &str, data: &str) -> Result<()> {
    sqlx::query(
        "INSERT INTO session_item (key, data, updated) VALUES (?, ?, ?)
         ON CONFLICT (key) DO UPDATE SET data = excluded.data, updated = excluded.updated",
    )
    .bind(key)
    .bind(data)
    .bind(now())
    .execute(pool)
    .await?;
    Ok(())
}

async fn import(pool: &SqlitePool, path: &Path, source: &str, key: &str) -> Result<()> {
    let done: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM session_import WHERE source = ?)")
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
    let value = serde_json::to_value(toml::from_str::<toml::Table>(&text)?)?;
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO session_item (key, data, updated) VALUES (?, ?, ?) ON CONFLICT DO NOTHING",
    )
    .bind(key)
    .bind(serde_json::to_string(&value)?)
    .bind(now())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO session_import (source, imported_at) VALUES (?, ?)")
        .bind(source)
        .bind(now())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
