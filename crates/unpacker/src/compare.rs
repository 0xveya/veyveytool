//! Read-only comparison against the same effective paths as extraction.
use crate::{
    Cancelled, GameFiles,
    unpack::{self, Job, Options},
};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::SystemTime,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Missing,
    Different,
    Same,
}

#[derive(Debug, serde::Serialize)]
pub struct Item {
    #[serde(flatten)]
    pub job: Job,
    pub state: State,
}

#[derive(Default, Debug, serde::Serialize)]
pub struct Diff {
    pub entries: Vec<Item>,
    pub extra: Vec<PathBuf>,
    pub unnamed: usize,
}

impl Diff {
    /// Missing files only, or all changes when replacing existing files.
    pub fn changes(&self, replace: bool) -> Vec<Job> {
        self.entries
            .iter()
            .filter(|i| i.state == State::Missing || (replace && i.state == State::Different))
            .map(|i| i.job.clone())
            .collect()
    }
}

// Only reuse a comparison when both file identities and change times survive.
// On platforms without a reliable change time, always compare the bytes.
#[cfg(unix)]
type Stamp = (u64, u64, i64, i64);
#[cfg(not(unix))]
type Stamp = ();

fn stamp(meta: &fs::Metadata) -> Option<Stamp> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (meta.ctime_nsec() != 0).then(|| (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()))
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        None
    }
}

/// When the file was last written, or put where it is.
fn touched(meta: &fs::Metadata) -> Option<SystemTime> {
    #[cfg(unix)]
    let placed = {
        use std::os::unix::fs::MetadataExt;
        let since =
            std::time::Duration::new(meta.ctime().try_into().ok()?, meta.ctime_nsec() as u32);
        SystemTime::UNIX_EPOCH + since
    };
    // Copying a file keeps when it was written, but not when it was created.
    #[cfg(not(unix))]
    let placed = meta.created().ok()?;
    Some(placed.max(meta.modified().ok()?))
}

/// An earlier comparison with the same archives.
pub struct Earlier {
    pub at: SystemTime,
    pub different: BTreeSet<PathBuf>,
}

impl Earlier {
    fn same(&self, path: &Path, meta: &fs::Metadata) -> bool {
        touched(meta).is_some_and(|at| at < self.at) && !self.different.contains(path)
    }
}

#[derive(Default)]
pub struct Cache {
    /// Files of the right size that nobody touched since then count as they
    /// did, without reading them again.
    pub earlier: Option<Earlier>,
    same: FxHashMap<PathBuf, (Stamp, Stamp, Stamp, usize)>,
}

struct Compare<'a> {
    file: File,
    buffer: &'a mut Vec<u8>,
    equal: bool,
}

impl Write for Compare<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.equal {
            self.buffer.resize(data.len(), 0);
            self.file.read_exact(self.buffer)?;
            self.equal = self.buffer.as_slice() == data;
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Cache {
    /// Compare raw archive entries. Extras are relative to the whole game, even
    /// when a filter limits the entries being checked.
    pub fn scan(
        &mut self,
        files: &GameFiles,
        output: &Path,
        options: &Options,
        progress: &(dyn Fn(usize, usize) + Sync),
    ) -> Result<Diff> {
        ensure!(
            !options.decompress,
            "comparison requires raw archive outputs"
        );
        let root = unpack::checked_output(files, output)?;
        let jobs = unpack::plan(files, options)?;
        let mut disk = FxHashMap::default();
        let mut dirs = Vec::new();
        if root.try_exists()? {
            dirs.push(root.clone());
        }
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(&dir).with_context(|| dir.display().to_string())? {
                if options.stopped() {
                    return Err(Cancelled.into());
                }
                let entry = entry?;
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    dirs.push(entry.path());
                } else {
                    let relative = entry.path().strip_prefix(&root)?.to_owned();
                    #[cfg(windows)]
                    {
                        let mut key = relative.clone();
                        if !options.indexed && !key.starts_with("_unknown") {
                            key.as_mut_os_str().make_ascii_lowercase();
                        }
                        disk.insert(key, relative);
                    }
                    #[cfg(not(windows))]
                    disk.insert(relative, ());
                }
            }
        }
        let sources: Vec<_> = files
            .archives
            .iter()
            .map(|a| {
                Some((
                    stamp(&a.header_path.metadata().ok()?)?,
                    stamp(&a.data_file.metadata().ok()?)?,
                ))
            })
            .collect();
        let total = jobs.len();
        let done = AtomicUsize::new(0);
        let inspect = |job: &Job, buffers: &mut (Vec<u8>, Vec<u8>)| -> Result<_> {
            if options.stopped() {
                return Err(Cancelled.into());
            }
            if !disk.contains_key(&job.output) {
                return Ok((State::Missing, None));
            }
            let path = root.join(&job.output);
            let meta = path.symlink_metadata()?;
            ensure!(meta.is_file(), "not a regular file: {}", path.display());
            if meta.len() != job.size {
                return Ok((State::Different, None));
            }
            let key = sources[job.archive]
                .zip(stamp(&meta))
                .map(|((h, d), f)| (h, d, f, job.entry));
            if key.is_some() && self.same.get(&job.output) == key.as_ref() {
                return Ok((State::Same, key));
            }
            if self
                .earlier
                .as_ref()
                .is_some_and(|earlier| earlier.same(&job.output, &meta))
            {
                return Ok((State::Same, None));
            }
            let archive = &files.archives[job.archive];
            let mut writer = Compare {
                file: File::open(&path)?,
                buffer: &mut buffers.1,
                equal: true,
            };
            archive.copy_entry_fast(
                &archive.header.entries[job.entry],
                &mut writer,
                &mut buffers.0,
                &|| options.stopped(),
            )?;
            Ok(if writer.equal {
                (State::Same, key)
            } else {
                (State::Different, None)
            })
        };
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(options.workers(total))
            .build()?;
        let results = pool.install(|| {
            jobs.into_par_iter()
                .map_init(Default::default, |buffers, job| {
                    let (state, key) =
                        inspect(&job, buffers).with_context(|| job.output.display().to_string())?;
                    progress(done.fetch_add(1, Ordering::Relaxed) + 1, total);
                    anyhow::Ok((Item { job, state }, key))
                })
                .collect::<Result<Vec<_>>>()
        })?;
        self.same.clear();
        let mut diff = Diff::default();
        for (item, key) in results {
            disk.remove(&item.job.output);
            if let Some(key) = key {
                self.same.insert(item.job.output.clone(), key);
            }
            diff.unnamed += usize::from(item.job.name.is_none());
            diff.entries.push(item);
        }
        if !disk.is_empty() && (!options.filters.is_empty() || !options.archives.is_empty()) {
            for job in unpack::plan(
                files,
                &Options {
                    indexed: options.indexed,
                    ..Default::default()
                },
            )? {
                disk.remove(&job.output);
            }
        }
        #[cfg(windows)]
        let extra = disk.into_values();
        #[cfg(not(windows))]
        let extra = disk.into_keys();
        diff.extra = extra.collect();
        diff.extra.sort_unstable();
        Ok(diff)
    }
}
