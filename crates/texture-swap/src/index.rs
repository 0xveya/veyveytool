use crate::archive::{beside, read};
use crate::{GameFiles, atomic, digest, outside_game, override_path, relative, sibling};
use anyhow::{Context, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, btree_map::Entry};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;
use veyveytool_formats::{bnd::BinderView, dcx};
use veyveytool_textures::{dds_info, read_tpf_slices};
use veyveytool_unpacker::Location;

/// A path relative to the install and the entry indices from the outside in.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Target {
    pub file: String,
    pub chain: Vec<usize>,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub format: String,
    pub content: String,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Batch {
    pub targets: Vec<Target>,
    pub errors: Vec<String>,
    pub done: usize,
    pub total: usize,
    /// Every likely copy of the textures so far is among them.
    pub settled: bool,
}

/// Menus come first, then what mostly holds textures, then models. Groups
/// from this one on are too large to wait for their end.
const SINGLE: u8 = 3;

fn priority(file: &str) -> Option<u8> {
    let path = file.strip_suffix(".dcx").unwrap_or(file);
    let kind = match path.rsplit_once('.')?.1 {
        "dds" | "tpf" | "texbnd" | "tpfbnd" | "fetexbnd" => SINGLE,
        "tpfbhd" | "chrtpfbhd" | "texbhd" => 4,
        "partsbnd" | "chrbnd" | "objbnd" | "geombnd" | "mapbnd" | "ffxbnd" | "bnd" => 5,
        _ => return None,
    };
    if !path.starts_with("menu/") {
        return Some(kind);
    }
    let name = path.rsplit('/').next()?;
    Some(match kind {
        SINGLE if name.starts_with("menu_") || name.contains("title") => 0,
        SINGLE => 1,
        // Elden Ring's icons are in a split archive of more than a gigabyte.
        4 => 2,
        _ => kind,
    })
}

fn stamp(path: &Path) -> Result<(u64, SystemTime)> {
    let meta = fs::metadata(path)?;
    Ok((meta.len(), meta.modified()?))
}

/// Run on a worker thread. Returning false stops after this batch.
pub fn scan(
    game: &GameFiles,
    cache: &Path,
    cancel: &AtomicBool,
    mut publish: impl FnMut(Batch) -> bool + Send,
) -> Result<()> {
    outside_game(cache)?;
    let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build()?;
    let mut paths: Vec<_> = pool
        .install(|| game.list("/"))
        .into_iter()
        .filter_map(|path| {
            let path = path.trim_start_matches('/').to_ascii_lowercase();
            Some((priority(&path)?, path))
        })
        .collect();
    paths.sort_unstable();
    let archives: Vec<_> = game
        .archives
        .iter()
        .map(|a| Ok((&a.header_path, stamp(&a.header_path)?, stamp(&a.data_path)?)))
        .collect::<Result<_>>()?;
    let version = digest(&serde_json::to_vec(&(&game.dir, archives))?);
    let mut done = 0;
    for group in paths.chunk_by(|a, b| a.0 == b.0) {
        let batch_size = if matches!(group[0].0, 2 | 4) { 1 } else { 64 };
        for chunk in group.chunks(batch_size) {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            let mut loose = Vec::new();
            for (_, file) in chunk {
                let beside = sibling(file, |p| game.exists(p));
                for name in std::iter::once(file.clone()).chain(beside) {
                    if let Some(Location::Loose(path)) = game.locate(&name) {
                        loose.push(stamp(&path)?);
                    }
                }
            }
            let key = digest(&serde_json::to_vec(&(&version, chunk, loose))?);
            let path = cache.join(format!("v3-{done}.json"));
            let cached = fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<(String, Batch)>(&bytes).ok())
                .filter(|(stored, _)| *stored == key);
            let mut batch = if let Some((_, batch)) = cached {
                batch
            } else {
                let results = pool.install(|| {
                    chunk
                        .par_iter()
                        .map(|(_, file)| {
                            if cancel.load(Ordering::Relaxed) {
                                return Ok(Vec::new());
                            }
                            inspect_cancelable(game, file, cancel)
                                .map_err(|e| format!("{file}: {e:#}"))
                        })
                        .collect::<Vec<_>>()
                });
                if cancel.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let mut batch = Batch::default();
                for result in results {
                    match result {
                        Ok(items) => batch.targets.extend(items),
                        Err(error) => batch.errors.push(error),
                    }
                }
                atomic(&path, &serde_json::to_vec(&(key, &batch))?)?;
                batch
            };
            done += chunk.len();
            batch.total = paths.len();
            batch.done = done;
            batch.settled = group[0].0 >= SINGLE || chunk.last() == group.last();
            if !publish(batch) {
                return Ok(());
            }
        }
    }
    Ok(())
}

/// A texture a mod has in place of the game's.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Modded {
    /// Which of the mods it's from.
    pub of: usize,
    /// The game's own, unless the mod adds it.
    pub before: Option<Target>,
    /// The mod's own, and the same one in other files.
    pub after: Vec<Target>,
}

/// What `mods` change of the game's textures, the first one with a file wins.
/// Files the game doesn't have are left out, as it never loads them.
pub fn modded(
    game: &GameFiles,
    mods: &[PathBuf],
    cache: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<Modded>> {
    outside_game(cache)?;
    let mut files = BTreeMap::new();
    for (of, root) in mods.iter().enumerate() {
        let mut found = Vec::new();
        list(root, "", &mut found);
        for file in found {
            if priority(&file).is_some() && game.exists(&file) {
                files.entry(file).or_insert(of);
            }
        }
    }
    let path = cache.join("mods-v1.json");
    let mut known: BTreeMap<String, (String, Vec<Modded>)> = fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let archives: Vec<_> = (game.archives.iter())
        .map(|a| Ok((&a.header_path, stamp(&a.header_path)?, stamp(&a.data_path)?)))
        .collect::<Result<_>>()?;
    let version = digest(&serde_json::to_vec(&(&game.dir, archives))?);
    let mut all = BTreeMap::<_, Modded>::new();
    let mut next = BTreeMap::new();
    for (file, of) in files {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Vec::new());
        }
        let stamps: Vec<_> = std::iter::once(file.clone())
            .chain(beside(game, mods, &file))
            .filter_map(|p| Some((stamp(&override_path(mods, &p)?).ok()?, p)))
            .collect();
        let key = digest(&serde_json::to_vec(&(&version, of, stamps))?);
        let textures = match known.remove(&file) {
            Some((stored, textures)) if stored == key => textures,
            // A file nobody can read says nothing about the others.
            _ => changed(game, mods, &file, of, cancel).unwrap_or_default(),
        };
        for texture in &textures {
            let after = &texture.after[0];
            // The menus are there in two sizes and in every language.
            let place = file.rsplit('/').next().unwrap_or(&file).to_owned();
            match all.entry((of, after.name.to_ascii_lowercase(), place)) {
                Entry::Vacant(entry) => {
                    entry.insert(texture.clone());
                }
                Entry::Occupied(mut entry) => {
                    let known = entry.get_mut();
                    if known.after[0].width < after.width {
                        known.before.clone_from(&texture.before);
                        known.after.insert(0, after.clone());
                    } else {
                        known.after.push(after.clone());
                    }
                }
            }
        }
        next.insert(file, (key, textures));
    }
    atomic(&path, &serde_json::to_vec(&next)?)?;
    Ok(all.into_values().collect())
}

fn changed(
    game: &GameFiles,
    mods: &[PathBuf],
    file: &str,
    of: usize,
    cancel: &AtomicBool,
) -> Result<Vec<Modded>> {
    let own = inspect_cancelable(game, file, cancel)?;
    let after = inspect_with(game, mods, file, cancel)?;
    Ok((after.into_iter())
        .filter_map(|after| {
            let named = |t: &&Target| t.name.eq_ignore_ascii_case(&after.name);
            let before = (own.iter().filter(named))
                .find(|t| t.chain == after.chain)
                .or_else(|| own.iter().find(named));
            (before.is_none_or(|before| before.content != after.content)).then(|| Modded {
                of,
                before: before.cloned(),
                after: vec![after],
            })
        })
        .collect())
}

/// The files in `dir` as the game calls them.
fn list(dir: &Path, prefix: &str, out: &mut Vec<String>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let (path, name) = (entry.path(), format!("{prefix}{name}"));
        if path.is_dir() {
            list(&path, &format!("{name}/"), out);
        } else {
            out.push(name);
        }
    }
}

pub fn inspect(game: &GameFiles, file: &str) -> Result<Vec<Target>> {
    inspect_cancelable(game, file, &AtomicBool::new(false))
}

fn inspect_cancelable(game: &GameFiles, file: &str, cancel: &AtomicBool) -> Result<Vec<Target>> {
    inspect_with(game, &[], file, cancel)
}

/// The textures of `file` as `mods` have it.
fn inspect_with(
    game: &GameFiles,
    mods: &[PathBuf],
    file: &str,
    cancel: &AtomicBool,
) -> Result<Vec<Target>> {
    relative(file)?;
    let data = read(game, mods, file)?;
    let body = beside(game, mods, file)
        .map(|p| read(game, mods, &p))
        .transpose()?;
    let mut targets = Vec::new();
    walk(
        &data,
        body.as_deref(),
        file,
        file,
        &mut Vec::new(),
        &mut targets,
        cancel,
    )?;
    Ok(targets)
}

fn walk(
    data: &[u8],
    body: Option<&[u8]>,
    file: &str,
    name: &str,
    chain: &mut Vec<usize>,
    out: &mut Vec<Target>,
    cancel: &AtomicBool,
) -> Result<()> {
    anyhow::ensure!(chain.len() < 12, "Too many nested archives");
    let raw = dcx::decompress_cow(data)?;
    let mut add = |name: &str, chain: &[usize], dds: &[u8]| {
        if let Ok(info) = dds_info(dds) {
            out.push(Target {
                file: file.into(),
                chain: chain.to_vec(),
                name: crate::texture_name(name).into(),
                width: info.width,
                height: info.height,
                format: info.format.into(),
                content: digest(dds),
            });
        }
    };
    if raw.starts_with(b"DDS ") {
        add(name, chain, &raw);
    } else if raw.starts_with(b"TPF\0") {
        for (i, tex) in read_tpf_slices(&raw)?.textures.into_iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            chain.push(i);
            add(&tex.name, chain, tex.data);
            chain.pop();
        }
    } else {
        let (view, inner) = if raw.starts_with(b"BHF") {
            let body = body.context("Missing binder data")?;
            (BinderView::parse_split(&raw, body)?, None)
        } else {
            (BinderView::parse(&raw)?, body)
        };
        for (i, entry) in view.entries.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let name = entry.name();
            if priority(&name.to_ascii_lowercase()).is_none()
                && !entry.raw_data.starts_with(b"TPF\0")
                && !entry.raw_data.starts_with(b"DDS ")
            {
                continue;
            }
            chain.push(i);
            walk(entry.raw_data, inner, file, &name, chain, out, cancel)?;
            chain.pop();
        }
    }
    Ok(())
}
