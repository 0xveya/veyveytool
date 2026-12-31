//! Index the game's own files and build texture overrides outside the install.
mod archive;
mod index;
mod library;
mod matching;

pub use archive::{original, originals, picture, png};
pub use index::{Batch, Modded, Target, inspect, modded, scan};
pub use library::{Change, Library, Replacement, Store};
pub use matching::{copies, groups, picture_name, search};
pub use veyveytool_unpacker::{GameFiles, GameKind, KeySource};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use tempfile::NamedTempFile;

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn relative(path: &str) -> Result<&Path> {
    ensure!(
        !path.is_empty()
            && !path.contains([':', '\\'])
            && Path::new(path)
                .components()
                .all(|c| matches!(c, Component::Normal(_))),
        "Invalid game path {path:?}"
    );
    Ok(Path::new(path))
}

fn outside_game(dir: &Path) -> Result<()> {
    let existing = dir
        .ancestors()
        .find(|p| p.exists())
        .context("Missing parent")?;
    ensure!(
        !veyveytool_unpacker::repack::is_inside_game_dir(&existing.canonicalize()?),
        "Choose a folder outside the game"
    );
    Ok(())
}

fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("Missing parent")?;
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.persist(path)?;
    Ok(())
}

fn texture_name(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("dds") => stem,
        _ => name,
    }
}

/// The second file a binder keeps its data in. A character of Dark Souls has
/// the header in its own binder and only the data beside it, if any.
fn sibling(file: &str, exists: impl Fn(&str) -> bool) -> Option<String> {
    if let Some(stem) = file.strip_suffix("bhd") {
        return Some(format!("{stem}bdt"));
    }
    let stem = file.strip_suffix(".dcx").unwrap_or(file);
    let data = format!("{}.chrtpfbdt", stem.strip_suffix(".chrbnd")?);
    exists(&data).then_some(data)
}

fn override_path(roots: &[PathBuf], file: &str) -> Option<PathBuf> {
    roots.iter().find_map(|root| {
        let mut path = root.clone();
        for part in file.split('/') {
            let exact = path.join(part);
            path = if exact.exists() {
                exact
            } else {
                fs::read_dir(&path)
                    .ok()?
                    .flatten()
                    .find(|e| {
                        e.file_name()
                            .eq_ignore_ascii_case(std::ffi::OsStr::new(part))
                    })?
                    .path()
            };
        }
        path.is_file().then_some(path)
    })
}

pub fn open(dir: &Path) -> Result<GameFiles> {
    rayon::ThreadPoolBuilder::new()
        .num_threads(2)
        .build()?
        .install(|| GameFiles::open(dir, &KeySource::default()))
}

#[cfg(test)]
mod tests;
