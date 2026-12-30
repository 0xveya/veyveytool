//! All work proportional to the number of files runs on a background thread.
use super::tree::Tree;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use veyveytool_unpacker::{
    GameFiles, KeySource,
    compare::{Cache, Earlier, State},
    unpack::{self, Options},
};

#[derive(Default)]
pub(super) struct Progress {
    pub cancel: Arc<AtomicBool>,
    pub paused: Arc<AtomicBool>,
    pub bytes: Arc<AtomicU64>,
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    pub size: AtomicU64,
    pub writing: std::sync::OnceLock<Instant>,
}

#[derive(Default)]
pub(super) struct Archive {
    pub name: String,
    pub count: usize,
    pub same: usize,
    pub size: u64,
    pub missing: usize,
    pub different: usize,
}

#[derive(Default)]
pub(super) struct Summary {
    pub archives: Vec<Archive>,
    pub missing: Vec<PathBuf>,
    pub different: Vec<PathBuf>,
    pub extra: Vec<PathBuf>,
    pub unknown: Vec<PathBuf>,
    pub errors: Vec<String>,
    pub written: Option<usize>,
    pub tree: Tree,
    pub free: Option<u64>,
    pub game: &'static str,
    pub updated: bool,
    pub changed: Vec<PathBuf>,
    /// Size of the files to unpack.
    pub bytes: u64,
    /// Size of those that are missing. The others take the place of a file.
    pub added: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Selection {
    pub game: PathBuf,
    pub output: PathBuf,
    pub filter: String,
    pub archives: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    /// Reads only what changed since the last scan.
    Look,
    /// Reads every file.
    Scan,
    Rewrite,
    Update,
}

pub(super) use veyveytool_core::settings::Unpack as Last;
use veyveytool_core::{config, settings::UNPACK};

pub(super) fn previous() -> anyhow::Result<Last> {
    config::load(UNPACK.file)
}

fn millis(time: SystemTime) -> Option<u64> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    Some(since.as_millis() as u64)
}

/// When each file of the archives was last written.
fn written(files: &GameFiles) -> Vec<u64> {
    files
        .archives
        .iter()
        .flat_map(|a| [&a.header_path, &a.data_path])
        .filter_map(|path| millis(path.metadata().ok()?.modified().ok()?))
        .collect()
}

impl Selection {
    pub fn run(
        &self,
        mode: Mode,
        cache: &mut Cache,
        progress: &Progress,
    ) -> anyhow::Result<Summary> {
        let files = GameFiles::open(&self.game, &KeySource::default())?;
        anyhow::ensure!(!files.archives.is_empty(), "No game archives found");
        let mut summary = Summary {
            archives: files
                .archives
                .iter()
                .map(|a| Archive {
                    name: a.name.clone(),
                    ..Default::default()
                })
                .collect(),
            errors: files.skipped.clone(),
            ..Default::default()
        };
        // Unnamed entries have synthetic output paths, not dictionary names.
        let unknown = self.filter.strip_prefix("/_unknown/").filter(|tail| {
            (tail.is_empty() || tail.ends_with('/') || tail.ends_with(".bin"))
                && !tail.contains([',', '*', '?'])
        });
        let mut options = Options {
            filters: self
                .filter
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| {
                    if s.ends_with('/') {
                        format!("{s}*")
                    } else {
                        s.to_owned()
                    }
                })
                .collect(),
            archives: self.archives.clone(),
            replace: true,
            cancel: Some(progress.cancel.clone()),
            paused: Some(progress.paused.clone()),
            written_bytes: Some(progress.bytes.clone()),
            ..Default::default()
        };
        if unknown.is_some() {
            options.filters.clear();
        }
        let tick = |done, total| {
            progress.total.store(total, Relaxed);
            progress.done.fetch_max(done, Relaxed);
        };
        let scan = |cache: &mut Cache, tick: &(dyn Fn(usize, usize) + Sync)| -> anyhow::Result<_> {
            let mut diff = cache.scan(&files, &self.output, &options, tick)?;
            if let Some(tail) = unknown {
                let prefix = PathBuf::from("_unknown").join(tail);
                diff.entries
                    .retain(|item| item.job.name.is_none() && item.job.output.starts_with(&prefix));
            }
            Ok(diff)
        };
        let started = SystemTime::now();
        let last = previous();
        let written = written(&files);
        cache.earlier = last.as_ref().ok().and_then(|last| {
            let known = last.game == self.game
                && last.output == self.output
                && last.archives == written
                && mode != Mode::Scan;
            (known && last.compared > 0).then(|| Earlier {
                at: UNIX_EPOCH + Duration::from_millis(last.compared),
                different: last.different.clone(),
            })
        });
        let mut diff = scan(cache, &tick)?;
        let mut compared = started;
        if !matches!(mode, Mode::Look | Mode::Scan) {
            let jobs = if mode == Mode::Rewrite {
                diff.entries.iter().map(|item| item.job.clone()).collect()
            } else {
                diff.changes(true)
            };
            progress
                .size
                .store(jobs.iter().map(|j| j.size).sum(), Relaxed);
            progress.done.store(0, Relaxed);
            progress.total.store(jobs.len(), Relaxed);
            let _ = progress.writing.set(Instant::now());
            let report = unpack::run(&files, &jobs, &self.output, &options, &tick)?;
            summary.written = Some(report.written);
            summary.errors.extend(report.failed);
            if report.cancelled {
                return Err(veyveytool_unpacker::Cancelled.into());
            }
            if summary.errors.len() > files.skipped.len() {
                diff = scan(cache, &|_, _| {})?;
            } else {
                for item in &mut diff.entries {
                    item.state = State::Same;
                }
                compared = SystemTime::now();
            }
        }
        summary.free = veyveytool_clone::free_space(&self.output);
        summary.game = files.game.label();
        for item in diff.entries {
            let job = item.job;
            let a = &mut summary.archives[job.archive];
            a.count += 1;
            a.size += job.size;
            if job.name.is_none() {
                summary.unknown.push(job.output.clone());
            }
            summary
                .tree
                .insert(job.output.clone(), item.state, job.size);
            if item.state != State::Same {
                summary.bytes += job.size;
            }
            match item.state {
                State::Missing => {
                    summary.added += job.size;
                    a.missing += 1;
                    summary.missing.push(job.output);
                }
                State::Different => {
                    a.different += 1;
                    summary.different.push(job.output);
                }
                State::Same => a.same += 1,
            }
        }
        summary.extra = diff.extra;
        for folder in &mut summary.tree.0 {
            folder.files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        }
        if let Ok(last) = last {
            let full = self.filter.is_empty() && self.archives.is_empty();
            let same_target = last.game == self.game && last.output == self.output;
            let mut current = Last {
                game: self.game.clone(),
                output: self.output.clone(),
                different: summary.different.iter().cloned().collect(),
                archives: written,
                compared: if full {
                    millis(compared).unwrap_or(0)
                } else {
                    0
                },
            };
            // A filtered scan must not consume the next full update comparison.
            if !full && same_target {
                current.archives.clone_from(&last.archives);
                current.compared = last.compared;
                current.different.clone_from(&last.different);
                for folder in &summary.tree.0 {
                    for (path, state, _) in &folder.files {
                        if *state == State::Different {
                            current.different.insert(path.clone());
                        } else {
                            current.different.remove(path);
                        }
                    }
                }
            }
            summary.updated = full
                && same_target
                && !last.archives.is_empty()
                && last.archives != current.archives;
            if summary.updated {
                summary.changed = current
                    .different
                    .difference(&last.different)
                    .cloned()
                    .collect();
            }
            if current != last
                && let Err(error) = config::save(UNPACK.file, &current)
            {
                summary.errors.push(format!("{error:#}"));
            }
        }
        Ok(summary)
    }
}
