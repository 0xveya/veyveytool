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
    pub loose: bool,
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
        if files.is_loose() {
            return self.scan_loose(&files, progress);
        }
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

    fn scan_loose(&self, files: &GameFiles, progress: &Progress) -> anyhow::Result<Summary> {
        let mut summary = self.scan_loose_summary(files, progress)?;
        if let Ok(last) = previous() {
            let current = Last {
                game: self.game.clone(),
                output: self.output.clone(),
                ..Default::default()
            };
            if current != last
                && let Err(error) = config::save(UNPACK.file, &current)
            {
                summary.errors.push(format!("{error:#}"));
            }
        }
        Ok(summary)
    }

    fn scan_loose_summary(
        &self,
        files: &GameFiles,
        progress: &Progress,
    ) -> anyhow::Result<Summary> {
        let filters: Vec<String> = self
            .filter
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                let s = if s.ends_with('/') {
                    format!("{s}*")
                } else {
                    s.to_owned()
                };
                veyveytool_unpacker::bhd5::normalize(&s)
            })
            .collect();
        let entries = files.loose_entries();
        progress.total.store(entries.len(), Relaxed);
        let mut summary = Summary {
            game: files.game.label(),
            loose: true,
            free: veyveytool_clone::free_space(&self.output),
            ..Default::default()
        };
        for (i, (norm, real)) in entries.into_iter().enumerate() {
            if progress.cancel.load(Relaxed) {
                return Err(veyveytool_unpacker::Cancelled.into());
            }
            if !filters.is_empty()
                && !filters
                    .iter()
                    .any(|f| veyveytool_unpacker::glob_match(f, &norm))
            {
                progress.done.store(i + 1, Relaxed);
                continue;
            }
            let rel = real
                .strip_prefix(&files.dir)
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from(norm.trim_start_matches('/')));
            let bytes = real.metadata().map_or(0, |m| m.len());
            summary.tree.insert(rel, State::Same, bytes);
            progress.done.store(i + 1, Relaxed);
        }
        for folder in &mut summary.tree.0 {
            folder.files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        }
        Ok(summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_loose_dsr_directory_and_applies_filter() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("DarkSoulsRemastered.exe"), b"exe").unwrap();
        std::fs::create_dir_all(dir.path().join("chr")).unwrap();
        std::fs::create_dir_all(dir.path().join("script")).unwrap();
        std::fs::write(dir.path().join("chr/c1000.chrbnd.dcx"), b"12345").unwrap();
        std::fs::write(dir.path().join("script/aiCommon.luabnd.dcx"), b"abcdef").unwrap();

        let files = GameFiles::open(dir.path(), &KeySource::default()).unwrap();
        let sel = Selection {
            game: dir.path().to_path_buf(),
            output: out.path().to_path_buf(),
            filter: String::new(),
            archives: Vec::new(),
        };
        let summary = sel
            .scan_loose_summary(&files, &Progress::default())
            .unwrap();
        assert!(summary.loose);
        assert_eq!(summary.game, "Dark Souls Remastered");
        assert!(summary.archives.is_empty());
        assert_eq!(summary.tree.0[0].count, 3);
        assert_eq!(summary.tree.0[0].bytes, 14);

        let filtered = Selection {
            filter: "/chr/".into(),
            ..sel
        };
        let summary = filtered
            .scan_loose_summary(&files, &Progress::default())
            .unwrap();
        assert_eq!(summary.tree.0[0].count, 1);
        assert_eq!(summary.tree.0[0].bytes, 5);
    }
}
