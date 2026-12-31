//! veyveytool's user data in SQLite, bundled into the executable through SQLx.
//!
//! [`Storage`] owns `data.sqlite` in the native data directory and a small
//! Tokio runtime that runs its queries. Every method blocks until its
//! transaction commits, so call them from a background task, never from a UI
//! callback. They also work from inside other async code: the work runs on
//! the storage runtime and the caller waits on a plain channel.
//!
//! Opening the database:
//! - uses WAL, foreign keys and a bounded busy timeout, so the app and the CLI
//!   can share it;
//! - refuses a database written by a newer veyveytool instead of guessing;
//! - backs the database up with `VACUUM INTO` before applying new migrations;
//! - never recreates a database that fails to open or check;
//! - imports the files earlier versions wrote (strategy notes, symbol names,
//!   act names, workspaces, layouts, map instances) once, leaving those files
//!   where they are.
//!
//! Saves compare against what this process last loaded or saved: only changed
//! rows are written and only rows this process deleted are removed, so rows
//! another process added in the meantime survive.
use anyhow::{Context, Result, bail};
use sqlx::{
    AssertSqlSafe, SqlSafeStr, SqlitePool,
    migrate::{Migration, MigrationType, Migrator},
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use std::{
    borrow::Cow,
    collections::HashMap,
    future::Future,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
    time::Duration,
};

mod acts;
mod cache;
mod camera;
pub use camera::CameraData;
mod events;
mod fights;
mod items;
mod labels;
mod legacy;
mod note_import;
mod notes;
pub use note_import::NoteRows;
mod pins;
mod session;

pub use acts::ActName;
pub use cache::{CacheKindStats, CacheStats, DEFAULT_CACHE_BUDGET_BYTES};
pub use events::{EVENT_HISTORY_LIMIT, EventRow};
pub use fights::{
    Attempt, FIGHTS_FILE, Fights, FoughtBoss, FoughtFrom, FoughtSave, Unplaced, any_fights, fights,
    fights_if_any,
};
pub use items::{
    BROWSER_LAYOUTS, Collection, FEATURE_LAYOUTS, ICONS, Item, LAYOUT_PRESETS, List, ListKey,
    MAP_INSTANCES, PANE_LAYOUTS, RUNS, STATE, TALLIES, WORKSPACES, preset_key,
};
pub use session::{SESSION_FILE, Session, session};

/// The database file inside the data directory.
pub const FILE: &str = "data.sqlite";

/// Schema migrations of `data.sqlite`, in order. Never edit a published one;
/// add the next number instead.
const MIGRATIONS: &[(i64, &str, &str)] = &[
    (
        1,
        "user data",
        include_str!("../migrations/data/0001_user_data.sql"),
    ),
    (
        2,
        "app state",
        include_str!("../migrations/data/0002_app_state.sql"),
    ),
    (
        3,
        "event history",
        include_str!("../migrations/data/0003_event_history.sql"),
    ),
    (
        4,
        "pinned entities",
        include_str!("../migrations/data/0004_pinned_entities.sql"),
    ),
    (
        5,
        "name aliases",
        include_str!("../migrations/data/0005_name_aliases.sql"),
    ),
    (
        6,
        "camera",
        include_str!("../migrations/data/0006_camera.sql"),
    ),
    (
        7,
        "names are compiled in",
        include_str!("../migrations/data/0007_drop_names.sql"),
    ),
    (
        8,
        "strats",
        include_str!("../migrations/data/0008_note_strat.sql"),
    ),
];

fn migrator(migrations: &'static [(i64, &'static str, &'static str)]) -> Migrator {
    Migrator {
        migrations: Cow::Owned(
            migrations
                .iter()
                .map(|&(version, description, sql)| {
                    Migration::new(
                        version,
                        Cow::Borrowed(description),
                        MigrationType::Simple,
                        sql.into_sql_str(),
                        false,
                    )
                })
                .collect(),
        ),
        ..Migrator::DEFAULT
    }
}

/// A runtime that shuts down in the background when dropped, so dropping the
/// storage never blocks or panics inside async code.
struct Runtime(Option<tokio::runtime::Runtime>);

impl Drop for Runtime {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

impl Runtime {
    fn new() -> Result<Self> {
        Ok(Self(Some(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .thread_name("veyveytool-storage")
                .enable_all()
                .build()
                .context("Start the storage runtime")?,
        )))
    }

    /// Run `future` on the storage runtime and wait for it on a plain channel,
    /// which works from any thread, including other runtimes' tasks.
    fn run<T: Send + 'static>(
        &self,
        future: impl Future<Output = Result<T>> + Send + 'static,
    ) -> Result<T> {
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        self.0
            .as_ref()
            .context("Storage is shut down")?
            .spawn(async move {
                let _ = sender.send(future.await);
            });
        receiver
            .recv()
            .context("The storage runtime stopped before finishing")?
    }
}

/// What this process last loaded or saved, to diff the next save against.
#[derive(Default)]
struct Known {
    notes: Option<HashMap<u64, veyveytool_notes::Note>>,
    labels: Option<HashMap<veyveytool_labels::Key, String>>,
    acts: Option<HashMap<acts::Key, String>>,
    items: HashMap<items::Collection, items::Known>,
}

pub struct Storage {
    runtime: Runtime,
    pool: SqlitePool,
    path: PathBuf,
    known: Mutex<Known>,
    warnings: Vec<String>,
}

static OTHER_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Keeps the user data of this process in `dir`, for tests that start all of veyveytool.
/// Nothing is imported from earlier versions then. Fails when another folder was set.
pub fn use_data_dir(dir: PathBuf) -> Result<()> {
    if *OTHER_DIR.get_or_init(|| dir.clone()) != dir {
        bail!("The user data is already in another folder");
    }
    Ok(())
}

/// Where veyveytool keeps user data: `<data dir>/veyveytool`, unless [`use_data_dir`] says
/// otherwise.
pub fn data_dir() -> Result<PathBuf> {
    if let Some(dir) = OTHER_DIR.get() {
        return Ok(dir.clone());
    }
    Ok(veyveytool_folders::data_dir()
        .context("Could not find the user data directory")?
        .join("veyveytool"))
}

/// Where earlier versions kept user data files: `<config dir>/veyveytool`.
pub fn legacy_dir() -> Option<PathBuf> {
    if OTHER_DIR.get().is_some() {
        return None;
    }
    veyveytool_folders::config_dir().map(|dir| dir.join("veyveytool"))
}

static GLOBAL: OnceLock<Result<Storage, String>> = OnceLock::new();

/// The process-wide storage in the native data directory, opened on first
/// use (which may migrate and import, so call it off the UI thread).
pub fn global() -> Result<&'static Storage> {
    GLOBAL
        .get_or_init(|| {
            data_dir()
                .and_then(|dir| Storage::open(&dir, legacy_dir().as_deref()))
                .map_err(|error| format!("{error:#}"))
        })
        .as_ref()
        .map_err(|error| anyhow::anyhow!("{error}"))
}

impl Storage {
    /// Open (creating if missing) `dir/data.sqlite`, migrate it and import
    /// legacy files from `legacy` once.
    pub fn open(dir: &Path, legacy: Option<&Path>) -> Result<Self> {
        std::fs::create_dir_all(dir).with_context(|| format!("Create {}", dir.display()))?;
        let path = dir.join(FILE);
        let runtime = Runtime::new()?;
        let (pool, warnings) = runtime.run({
            let path = path.clone();
            let legacy = legacy.map(Path::to_path_buf);
            async move {
                let pool = connect(&path).await?;
                look_for_damage(&pool, &path, "PRAGMA quick_check").await?;
                migrate(&pool, &path, MIGRATIONS).await?;
                let warnings = match legacy {
                    Some(dir) => legacy::import(&pool, &dir).await,
                    None => Vec::new(),
                };
                Ok((pool, warnings))
            }
        })?;
        Ok(Self {
            runtime,
            pool,
            path,
            known: Mutex::default(),
            warnings,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Legacy files that could not be imported, with the reason. They are
    /// left in place and retried on the next start.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// A consistent copy of the database at `target` (which must not exist),
    /// taken while it stays in use.
    pub fn backup(&self, target: &Path) -> Result<()> {
        let pool = self.pool.clone();
        let target = target.to_path_buf();
        self.runtime
            .run(async move { vacuum_into(&pool, &target).await })
    }

    fn known(&self) -> std::sync::MutexGuard<'_, Known> {
        self.known
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

async fn connect(path: &Path) -> Result<SqlitePool> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));
    SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await
        .with_context(|| format!("Open {}", path.display()))
}

/// Has SQLite read all that `check`, a `PRAGMA quick_check`, is about.
async fn look_for_damage(pool: &SqlitePool, path: &Path, check: &'static str) -> Result<()> {
    let check: String = sqlx::query_scalar(check)
        .fetch_one(pool)
        .await
        .with_context(|| format!("Check {}", path.display()))?;
    if check != "ok" {
        return Err(anyhow::Error::new(Damaged(check)).context(format!(
            "{} is damaged. It was left as it is; restore a backup from {}",
            path.display(),
            backup_dir(path).display()
        )));
    }
    Ok(())
}

/// What SQLite's own check found wrong.
#[derive(Debug)]
struct Damaged(String);

impl std::fmt::Display for Damaged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Damaged {}

/// Whether the file itself is broken, not only locked, unreadable or on a full
/// disk.
fn is_damaged(error: &anyhow::Error) -> bool {
    const CORRUPT: u32 = 11;
    const NOT_A_DATABASE: u32 = 26;
    error.chain().any(|cause| {
        cause.is::<Damaged>()
            || cause
                .downcast_ref::<sqlx::Error>()
                .and_then(|error| error.as_database_error()?.code()?.parse::<u32>().ok())
                // The low byte is the kind of error, the rest says more.
                .is_some_and(|code| [CORRUPT, NOT_A_DATABASE].contains(&(code & 0xff)))
    })
}

fn backup_dir(path: &Path) -> PathBuf {
    path.with_file_name("backups")
}

async fn applied_versions(pool: &SqlitePool) -> Result<Vec<i64>> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations')",
    )
    .fetch_one(pool)
    .await?;
    if !exists {
        return Ok(Vec::new());
    }
    Ok(
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success ORDER BY version")
            .fetch_all(pool)
            .await?,
    )
}

async fn migrate(
    pool: &SqlitePool,
    path: &Path,
    migrations: &'static [(i64, &'static str, &'static str)],
) -> Result<()> {
    let applied = applied_versions(pool).await?;
    let known = migrations.last().map_or(0, |m| m.0);
    if let Some(&newest) = applied.iter().max()
        && newest > known
    {
        bail!(
            "{} was written by a newer veyveytool (schema {newest}; this build knows {known}). \
             Update veyveytool; the database was not changed",
            path.display()
        );
    }
    let pending = migrations
        .iter()
        .any(|(version, ..)| !applied.contains(version));
    if pending && !applied.is_empty() {
        let (stamp, schema) = (now(), applied.iter().max().copied().unwrap_or(0));
        std::fs::create_dir_all(backup_dir(path))?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("data");
        let mut target = backup_dir(path).join(format!("{stem}-schema{schema}-{stamp}.sqlite"));
        let mut n = 1;
        while target.exists() {
            target = backup_dir(path).join(format!("{stem}-schema{schema}-{stamp}-{n}.sqlite"));
            n += 1;
        }
        vacuum_into(pool, &target)
            .await
            .context("Back up the database before upgrading it")?;
    }
    if !applied.is_empty() {
        accept_crlf(pool, migrations).await?;
    }
    // Always run the migrator: with nothing pending it still checks that the
    // applied migrations match this build's (checksums, no failed ones).
    migrator(migrations)
        .run(pool)
        .await
        .with_context(|| format!("Upgrade {}", path.display()))
}

/// Windows builds up to 0.5.8 had these scripts with CRLF line endings, so the
/// checksums they left behind are of the same scripts written differently.
/// Replaces those with the checksums of the scripts in this build.
async fn accept_crlf(
    pool: &SqlitePool,
    migrations: &'static [(i64, &'static str, &'static str)],
) -> Result<()> {
    let applied: Vec<(i64, Vec<u8>)> =
        sqlx::query_as("SELECT version, checksum FROM _sqlx_migrations")
            .fetch_all(pool)
            .await?;
    for migration in migrator(migrations).iter() {
        let version = migration.version;
        let Some((_, found)) = applied.iter().find(|(applied, _)| *applied == version) else {
            continue;
        };
        if *found == *migration.checksum {
            continue;
        }
        let crlf = Migration::new(
            version,
            migration.description.clone(),
            migration.migration_type,
            AssertSqlSafe(migration.sql.as_str().replace('\n', "\r\n")).into_sql_str(),
            migration.no_tx,
        );
        if *found == *crlf.checksum {
            sqlx::query("UPDATE _sqlx_migrations SET checksum = ? WHERE version = ?")
                .bind(migration.checksum.as_ref())
                .bind(version)
                .execute(pool)
                .await?;
        }
    }
    Ok(())
}

/// Copies the database at `from` to a new file at `to`, also while something
/// writes to it. Nothing changes at `from`.
pub fn copy_database(from: &Path, to: &Path) -> Result<()> {
    let (from, to) = (from.to_path_buf(), to.to_path_buf());
    Runtime::new()?.run(async move {
        let options = SqliteConnectOptions::new()
            .filename(&from)
            .read_only(true)
            .busy_timeout(Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .with_context(|| format!("Open {}", from.display()))?;
        let copied = vacuum_into(&pool, &to).await;
        pool.close().await;
        copied.with_context(|| format!("Copy {}", from.display()))
    })
}

async fn vacuum_into(pool: &SqlitePool, target: &Path) -> Result<()> {
    if target.exists() {
        bail!("{} already exists", target.display());
    }
    let target_text = target
        .to_str()
        .context("The path of the copy is not valid UTF-8")?;
    sqlx::query("VACUUM INTO ?")
        .bind(target_text)
        .execute(pool)
        .await
        .with_context(|| format!("Write {}", target.display()))?;
    Ok(())
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn to_i64(value: u64, what: &str) -> Result<i64> {
    i64::try_from(value).with_context(|| format!("{what} {value} is too large to store"))
}

fn to_u32(value: i64, what: &str) -> Result<u32> {
    u32::try_from(value).with_context(|| format!("Stored {what} {value} is out of range"))
}

#[cfg(test)]
mod tests;
