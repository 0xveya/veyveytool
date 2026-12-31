//! A folder with a copy of the user's settings and data, to try changes on.
//! The user's own are only read.
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};
use veyveytool_folders::Kind;

/// The first line of the `.gitignore` in every folder made here.
const MARK: &str = "# Made by `veyveytool dev`";

const SAVES: (Kind, &str) = (Kind::State, "bawa");

/// What of the data can be made again. Settings and data are in the same folder
/// on Windows.
const MADE_AGAIN: &[&str] = &["backups", "build-tmp", "update-source"];

/// What is copied, and what in it isn't.
const PARTS: [(Kind, &str, &[&str]); 5] = [
    (Kind::Config, "veyveytool", MADE_AGAIN),
    (Kind::Data, "veyveytool", MADE_AGAIN),
    (Kind::State, "veyveytool", &[]),
    (SAVES.0, SAVES.1, &[]),
    (Kind::Config, "bawa/config.toml", &[]),
];

/// The most that a folder of saves may take on a filesystem where copies need
/// space, as every worktree gets one.
const LARGE: u64 = 500 << 20;

/// How to begin in a folder.
#[derive(Clone, Copy, Debug, Default)]
pub struct Start {
    /// Replace what is there.
    pub fresh: bool,
    /// Without the user's settings and data.
    pub empty: bool,
}

/// What became of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prepared {
    /// It was there and is used as it is.
    Kept,
    Made {
        /// The saves that aren't in it, as they would need a lot of space.
        without: Option<PathBuf>,
    },
}

/// Has `home` ready to be used.
///
/// # Errors
/// If something can't be copied, or `home` has something else in it. `home` is
/// as it was then.
pub fn prepare(home: &Path, start: Start) -> Result<Prepared> {
    prepare_from(home, start, Kind::users, LARGE)
}

fn prepare_from(
    home: &Path,
    start: Start,
    users: impl Fn(Kind) -> Option<PathBuf>,
    large: u64,
) -> Result<Prepared> {
    let is_there = is_there(home)?;
    ensure!(
        !is_there || start.fresh || !start.empty,
        "{} is there already. `--fresh --empty` starts over without your data",
        home.display()
    );
    if is_there && !start.fresh {
        return Ok(Prepared::Kept);
    }
    let beside = home.parent().context("A whole disk can't be used")?;
    fs::create_dir_all(beside).with_context(|| format!("Create {}", beside.display()))?;
    let made = tempfile::Builder::new()
        .prefix(".veyveytool-dev-")
        .tempdir_in(beside)
        .with_context(|| format!("Write in {}", beside.display()))?;
    fs::write(made.path().join(".gitignore"), format!("{MARK}\n*\n"))?;
    let mut left_out = None;
    if !start.empty {
        for (kind, name, without) in PARTS {
            let Some(from) = users(kind).map(|folder| folder.join(name)) else {
                continue;
            };
            let to = kind.within(made.path()).join(name);
            // It was copied with another part, as on Windows.
            if !from.exists() || to.exists() {
                continue;
            }
            if (kind, name) == SAVES && needs_more_than(large, &from, made.path())? {
                left_out = Some(from);
            } else {
                copy(&from, &to, without)?;
            }
        }
    }
    if home.exists() {
        fs::remove_dir_all(home).with_context(|| format!("Remove {}", home.display()))?;
    }
    fs::rename(made.path(), home).with_context(|| format!("Create {}", home.display()))?;
    // It has another name now, so there's nothing left to clean up.
    let _ = made.keep();
    Ok(Prepared::Made { without: left_out })
}

/// Whether a copy of `from` in `to` takes more than `limit`.
fn needs_more_than(limit: u64, from: &Path, to: &Path) -> Result<bool> {
    let mut folders = vec![from.to_path_buf()];
    let mut size = 0;
    while let Some(folder) = folders.pop() {
        let reading = || format!("Read {}", folder.display());
        for entry in fs::read_dir(&folder).with_context(reading)? {
            let entry = entry.with_context(reading)?;
            let kind = entry.metadata().with_context(reading)?;
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() {
                size += kind.len();
                if size > limit {
                    return Ok(!veyveytool_clone::is_free(&entry.path(), to));
                }
            }
        }
    }
    Ok(false)
}

/// Whether `home` was made here before. An empty folder is as good as none.
fn is_there(home: &Path) -> Result<bool> {
    let mut entries = match fs::read_dir(home) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        entries => entries.with_context(|| format!("Read {}", home.display()))?,
    };
    if entries.next().is_none() {
        return Ok(false);
    }
    let is_ours =
        fs::read_to_string(home.join(".gitignore")).is_ok_and(|text| text.starts_with(MARK));
    ensure!(
        is_ours,
        "{} has something else in it. Choose another folder",
        home.display()
    );
    Ok(true)
}

/// Copies a file, or a folder `without` some of what is in it. Links are
/// followed, as writing to a copied one would change what it leads to.
fn copy(from: &Path, to: &Path, without: &[&str]) -> Result<()> {
    let reading = || format!("Read {}", from.display());
    let kind = match fs::metadata(from) {
        // Gone since the folder was listed, or a link that leads nowhere.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        kind => kind.with_context(reading)?,
    };
    if kind.is_file() {
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder).with_context(|| format!("Create {}", folder.display()))?;
        }
        if from.extension().is_some_and(|kind| kind == "sqlite") {
            return veyveytool_storage::copy_database(from, to);
        }
        return match veyveytool_clone::copy(from, to) {
            Err(error) if error.kind() == std::io::ErrorKind::StorageFull => {
                bail!(
                    "There isn't enough space for a copy of your data. `--empty` starts without it"
                )
            }
            copied => copied
                .map(drop)
                .with_context(|| format!("Copy {}", from.display())),
        };
    }
    if !kind.is_dir() {
        return Ok(());
    }
    // A link to a folder it's in would go on forever.
    ensure!(
        to.components().count() < 128,
        "{} leads back to itself",
        from.display()
    );
    fs::create_dir_all(to).with_context(|| format!("Create {}", to.display()))?;
    for entry in fs::read_dir(from).with_context(reading)? {
        let name = entry.with_context(reading)?.file_name();
        let text = name.to_string_lossy();
        // What belongs to an open database is copied with it.
        let is_left_out = without.contains(&&*text)
            || ["-wal", "-shm", "-journal", ".lock"]
                .iter()
                .any(|end| text.ends_with(end));
        if !is_left_out {
            copy(&from.join(&name), &to.join(&name), &[])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
