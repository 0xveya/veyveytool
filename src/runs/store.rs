use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::{
    fmt, fs,
    path::{Path, PathBuf},
    time::Duration,
};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS runs (
    id INTEGER PRIMARY KEY, name TEXT NOT NULL, game TEXT, category TEXT,
    attempts INTEGER DEFAULT 0, active_split INTEGER DEFAULT 0
);
CREATE TABLE IF NOT EXISTS splits (
    id INTEGER PRIMARY KEY, run_id INTEGER NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    name TEXT NOT NULL, hit_count INTEGER DEFAULT 0 CHECK(hit_count >= 0),
    pb_hit_count INTEGER DEFAULT 0 CHECK(pb_hit_count >= 0), idx INTEGER NOT NULL, save_file TEXT,
    diff INTEGER GENERATED ALWAYS AS (max(coalesce(hit_count, 0) - coalesce(pb_hit_count, 0), 0)) STORED
);
CREATE TABLE IF NOT EXISTS misc_info (
    one INTEGER UNIQUE NOT NULL CHECK(one = 1), active_run INTEGER
);
INSERT OR IGNORE INTO misc_info (one, active_run) VALUES (1, NULL);
";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub id: i64,
    pub name: String,
    pub game: Option<String>,
    pub attempts: i64,
    pub active_split: Option<i64>,
}

impl fmt::Display for Run {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.name.fmt(f)?;
        if let Some(game) = &self.game {
            write!(f, " · {game}")?;
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Split {
    pub id: i64,
    pub index: i64,
    pub name: String,
    pub hits: i64,
    pub pb: i64,
    pub save: Option<String>,
}

#[derive(Default)]
pub struct Snapshot {
    pub runs: Vec<Run>,
    pub active: Option<Run>,
    pub splits: Vec<Split>,
}

#[derive(Clone, Debug)]
pub enum Action {
    Read,
    AddRun { name: String, game: Option<String> },
    SelectRun(i64),
    AddSplit { run: i64, name: String },
    SelectSplit { run: i64, index: i64 },
    Hit { split: i64, delta: i64 },
    LinkSave { split: i64, name: String },
    SavePb(i64),
    NewAttempt(i64),
}

pub fn default_path() -> Result<(PathBuf, bool)> {
    if let Some(path) = std::env::var_os("ERMOKIE_DATA_DIR").filter(|path| !path.is_empty()) {
        return Ok((PathBuf::from(path).join("app.db"), false));
    }
    let data = dirs::data_dir().context("Could not find the user data directory")?;
    let ermokie = data.join("ermokie/app.db");
    if ermokie.try_exists()? {
        return Ok((ermokie, false));
    }
    Ok((data.join("veyveytool/runs.db"), true))
}

pub fn open(path: &Path, create: bool) -> Result<Connection> {
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE;
    if create {
        fs::create_dir_all(path.parent().context("Missing database directory")?)?;
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    let mut db = Connection::open_with_flags(path, flags)
        .with_context(|| format!("Open {}", path.display()))?;
    db.busy_timeout(Duration::from_secs(2))?;
    db.pragma_update(None, "foreign_keys", true)?;
    if create {
        let tx = db.transaction()?;
        tx.execute_batch(SCHEMA)?;
        tx.commit()?;
    }
    Ok(db)
}

pub fn apply(db: &mut Connection, action: Action) -> Result<Snapshot> {
    if matches!(action, Action::Read) {
        return snapshot(db);
    }
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let changed = match action {
        Action::Read => unreachable!(),
        Action::AddRun { name, game } => {
            tx.execute("INSERT INTO runs (name, game) VALUES (?1, ?2)", params![required(&name)?, game])?;
            let id = tx.last_insert_rowid();
            tx.execute("UPDATE misc_info SET active_run = ?1 WHERE one = 1", [id])?
        }
        Action::SelectRun(id) => tx.execute(
            "UPDATE misc_info SET active_run = ?1 WHERE one = 1 AND EXISTS (SELECT 1 FROM runs WHERE id = ?1)", [id])?,
        Action::AddSplit { run, name } => {
            let index: i64 = tx.query_row("SELECT coalesce(max(idx) + 1, 0) FROM splits WHERE run_id = ?1", [run], |row| row.get(0))?;
            let count = tx.execute(
                "INSERT INTO splits (run_id, name, idx) VALUES (?1, ?2, ?3)",
                params![run, required(&name)?, index],
            )?;
            tx.execute(
                "UPDATE runs SET active_split = ?1 WHERE id = ?2 AND NOT EXISTS (
                    SELECT 1 FROM splits WHERE run_id = ?2 AND idx = runs.active_split
                )", params![index, run],
            )?;
            count
        }
        Action::SelectSplit { run, index } => tx.execute(
            "UPDATE runs SET active_split = ?1 WHERE id = ?2 AND EXISTS (
                SELECT 1 FROM splits WHERE run_id = ?2 AND idx = ?1
            )", params![index, run],
        )?,
        Action::Hit { split, delta } => tx.execute(
            "UPDATE splits SET hit_count = max(0, coalesce(hit_count, 0) + ?1) WHERE id = ?2",
            params![delta, split],
        )?,
        Action::LinkSave { split, name } => {
            let name = name.trim();
            tx.execute("UPDATE splits SET save_file = ?1 WHERE id = ?2", params![(!name.is_empty()).then_some(name), split])?
        }
        Action::SavePb(run) => tx.execute(
            "UPDATE splits SET pb_hit_count = coalesce(hit_count, 0) WHERE run_id = ?1", [run])?,
        Action::NewAttempt(run) => {
            tx.execute("UPDATE splits SET hit_count = 0 WHERE run_id = ?1", [run])?;
            tx.execute(
                "UPDATE runs SET attempts = coalesce(attempts, 0) + 1,
                 active_split = coalesce((SELECT min(idx) FROM splits WHERE run_id = ?1), 0)
                 WHERE id = ?1", [run],
            )?
        }
    };
    ensure!(
        changed > 0,
        "The run or split changed. Refresh and try again"
    );
    let state = snapshot(&tx)?;
    tx.commit()?;
    Ok(state)
}

fn snapshot(db: &Connection) -> Result<Snapshot> {
    let mut query = db.prepare(
        "SELECT id, name, game, coalesce(attempts, 0), active_split FROM runs ORDER BY name, id",
    )?;
    let runs = query
        .query_map([], |row| {
            Ok(Run {
                id: row.get(0)?,
                name: row.get(1)?,
                game: row.get(2)?,
                attempts: row.get(3)?,
                active_split: row.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let active_id = db
        .query_row(
            "SELECT active_run FROM misc_info WHERE one = 1",
            [],
            |row| row.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten();
    let active = runs.iter().find(|run| Some(run.id) == active_id).cloned();
    let splits = if let Some(run) = &active {
        let mut query = db.prepare(
            "SELECT id, idx, name, coalesce(hit_count, 0), coalesce(pb_hit_count, 0), save_file
             FROM splits WHERE run_id = ?1 ORDER BY idx, id",
        )?;
        query
            .query_map([run.id], |row| {
                Ok(Split {
                    id: row.get(0)?,
                    index: row.get(1)?,
                    name: row.get(2)?,
                    hits: row.get(3)?,
                    pb: row.get(4)?,
                    save: row.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    } else {
        Vec::new()
    };
    Ok(Snapshot {
        runs,
        active,
        splits,
    })
}

fn required(name: &str) -> Result<&str> {
    let name = name.trim();
    ensure!(!name.is_empty(), "Enter a name");
    Ok(name)
}
