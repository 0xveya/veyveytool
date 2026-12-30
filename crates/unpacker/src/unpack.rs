//! Planning and running extraction: whole games, single archives or a
//! filtered selection ("selective unpack"), in parallel and without ever
//! writing outside the output directory.
use super::{Archive, GameFiles, glob_match};
use anyhow::{Context, Result, bail, ensure};
use rustc_hash::FxHashSet;
use std::fs::File;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use veyveytool_arena::ArenaVec;

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Only entries whose name (or `#hash`) matches one of these globs.
    pub filters: Vec<String>,
    /// Only these archives (by header file name, case-insensitive).
    pub archives: Vec<String>,
    /// Name outputs `<archive>/<bucket>/<index>.bin` like nuxe's default.
    pub indexed: bool,
    /// Overwrite existing files instead of failing.
    pub replace: bool,
    /// Decompress DCX files while writing (drops the `.dcx` suffix).
    pub decompress: bool,
    /// Worker threads (0 = one per core, at most 8).
    pub jobs: usize,
    /// List what would be written without writing.
    pub dry_run: bool,
    /// Number of bytes published during this run.
    pub written_bytes: Option<std::sync::Arc<AtomicU64>>,
    /// Pause between chunks or files.
    pub paused: Option<std::sync::Arc<AtomicBool>>,
    /// Set to stop: workers finish the file they are writing and stop.
    pub cancel: Option<std::sync::Arc<AtomicBool>>,
}

impl Options {
    pub(crate) fn workers(&self, count: usize) -> usize {
        match self.jobs {
            0 => std::thread::available_parallelism()
                .map_or(2, |n| n.get())
                .min(8),
            n => n,
        }
        .min(count.max(1))
    }

    pub(crate) fn stopped(&self) -> bool {
        while self
            .paused
            .as_ref()
            .is_some_and(|p| p.load(Ordering::Relaxed))
        {
            if self
                .cancel
                .as_ref()
                .is_some_and(|c| c.load(Ordering::Relaxed))
            {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        self.cancel
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Job {
    pub archive: usize,
    pub entry: usize,
    pub output: PathBuf,
    pub name: Option<String>,
    pub size: u64,
}

#[derive(Debug, Default, serde::Serialize)]
pub struct Report {
    pub planned: usize,
    pub written: usize,
    pub bytes: u64,
    pub unnamed: usize,
    pub failed: Vec<String>,
    /// Stopped early through [`Options::cancel`].
    pub cancelled: bool,
}

/// Create `output` and return its canonical path, refusing a folder inside
/// the game directory. Every writer (bulk unpack and single-file extract)
/// goes through this and [`write_file`].
pub fn output_root(files: &GameFiles, output: &Path) -> Result<PathBuf> {
    let planned = checked_output(files, output)?;
    std::fs::create_dir_all(&planned).with_context(|| format!("create {}", planned.display()))?;
    Ok(planned.canonicalize()?)
}

pub(crate) fn checked_output(files: &GameFiles, output: &Path) -> Result<PathBuf> {
    // Check before creating anything, through the deepest folder that exists.
    let absolute = std::path::absolute(output)?;
    let mut existing = absolute.as_path();
    let mut rest = Vec::new();
    while !existing.exists() {
        rest.push(
            existing
                .file_name()
                .context("output has no existing parent")?,
        );
        existing = existing.parent().context("output has no existing parent")?;
    }
    let mut planned = existing.canonicalize()?;
    planned.extend(rest.iter().rev());
    if let Ok(game) = files.dir.canonicalize() {
        ensure!(
            !planned.starts_with(&game),
            "output must not be inside the game directory"
        );
    }
    Ok(planned)
}

/// Turn a dictionary path into a relative output path, refusing anything
/// that could escape the output root.
pub fn safe_relative(path: &str) -> Result<PathBuf> {
    let trimmed = path.trim_start_matches(['/', '\\']);
    let replaced;
    let normalized = if memchr::memchr(b'\\', trimmed.as_bytes()).is_some() {
        replaced = trimmed.replace('\\', "/");
        replaced.as_str()
    } else {
        trimmed
    };
    let mut out = PathBuf::with_capacity(normalized.len());
    for component in Path::new(normalized).components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            _ => bail!("refusing unsafe path {path:?}"),
        }
    }
    ensure!(
        !out.as_os_str().is_empty(),
        "empty output path for {path:?}"
    );
    Ok(out)
}

#[inline]
fn format_hash_tag(hash: u64, buf: &mut [u8; 17]) -> &str {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    buf[0] = b'#';
    if hash == 0 {
        buf[1] = b'0';
        // SAFETY: ASCII bytes only.
        return unsafe { std::str::from_utf8_unchecked(&buf[..2]) };
    }
    let nibbles = (64 - hash.leading_zeros() as usize).div_ceil(4);
    for i in 0..nibbles {
        let shift = (nibbles - 1 - i) * 4;
        buf[1 + i] = HEX[((hash >> shift) & 0xF) as usize];
    }
    // SAFETY: ASCII bytes only.
    unsafe { std::str::from_utf8_unchecked(&buf[..1 + nibbles]) }
}

pub fn plan(files: &GameFiles, options: &Options) -> Result<Vec<Job>> {
    veyveytool_arena::scratch_small(|arena| {
        let mut path_filters: ArenaVec<'_, &str> = arena.vec();
        let mut hash_filters: ArenaVec<'_, &str> = arena.vec();
        for f in &options.filters {
            if f.starts_with('#') {
                let mut lower = arena.string_with_capacity(f.len());
                for ch in f.chars() {
                    for lc in ch.to_lowercase() {
                        lower.push(lc);
                    }
                }
                hash_filters.push(lower.into_str());
            } else {
                path_filters.push(super::bhd5::normalize_in(f, arena).into_str());
            }
        }
        let has_filters = !options.filters.is_empty();
        let archive_matches = |archive: &Archive| {
            options.archives.is_empty()
                || options.archives.iter().any(|w| {
                    archive.name.eq_ignore_ascii_case(w)
                        || stem(&archive.name).eq_ignore_ascii_case(w)
                })
        };
        let matching_archives: Vec<&Archive> = files
            .archives
            .iter()
            .filter(|a| archive_matches(a))
            .collect();
        // Warm compact dictionary tables in parallel across matching archives.
        if matching_archives.len() > 1 {
            use rayon::prelude::*;
            matching_archives
                .par_iter()
                .for_each(|a| a.warm_name_table());
        }
        let cap = if has_filters {
            0
        } else {
            matching_archives
                .iter()
                .map(|a| a.header.entries.len())
                .sum()
        };
        let mut jobs = Vec::with_capacity(cap);
        let mut seen: FxHashSet<PathBuf> =
            FxHashSet::with_capacity_and_hasher(cap, Default::default());
        let mut tag_buf = [0u8; 17];
        // Later archives override earlier ones; iterate newest first so the
        // live copy of a file wins its destination.
        for (a, archive) in files.archives.iter().enumerate().rev() {
            if !archive_matches(archive) {
                continue;
            }
            let archive_stem = stem(&archive.name);
            for (e, entry) in archive.header.entries.iter().enumerate() {
                let name = archive.name_of(entry);
                if has_filters {
                    let mut matched =
                        name.is_some_and(|n| path_filters.iter().any(|f| glob_match(f, n)));
                    if !matched && !hash_filters.is_empty() {
                        let hash_tag = format_hash_tag(entry.hash, &mut tag_buf);
                        matched = hash_filters.iter().any(|f| {
                            glob_match(f, hash_tag) || name.is_some_and(|n| glob_match(f, n))
                        });
                    }
                    if !matched {
                        continue;
                    }
                }
                let rel = match (name, options.indexed) {
                    (Some(n), false) => safe_relative(n)?,
                    (None, false) => PathBuf::from("_unknown")
                        .join(archive_stem)
                        .join(format!("{:016x}.bin", entry.hash)),
                    (_, true) => PathBuf::from(archive_stem)
                        .join(entry.bucket.to_string())
                        .join(format!("{}.bin", entry.index)),
                };
                let rel = if options.decompress {
                    match rel.to_str().and_then(|s| s.strip_suffix(".dcx")) {
                        Some(s) => PathBuf::from(s),
                        None => rel,
                    }
                } else {
                    rel
                };
                if !seen.insert(rel.clone()) {
                    continue; // overridden by a newer archive
                }
                jobs.push(Job {
                    archive: a,
                    entry: e,
                    output: rel,
                    name: name.map(str::to_owned),
                    size: entry.len(),
                });
            }
        }
        // Read each BDT front to back.
        jobs.sort_by_key(|j| {
            (
                j.archive,
                files.archives[j.archive].header.entries[j.entry].offset,
            )
        });
        Ok(jobs)
    })
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

/// Run `jobs` into `output`. `progress(done, total)` is called from workers.
pub fn run(
    files: &GameFiles,
    jobs: &[Job],
    output: &Path,
    options: &Options,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<Report> {
    let mut report = Report {
        planned: jobs.len(),
        unnamed: jobs.iter().filter(|j| j.name.is_none()).count(),
        ..Report::default()
    };
    if options.dry_run {
        return Ok(report);
    }
    if options.stopped() {
        report.cancelled = true;
        return Ok(report);
    }
    let planned = checked_output(files, output)?;
    if let Some(free) = veyveytool_clone::free_space(&planned) {
        let mut needed: u64 = jobs.iter().map(|job| job.size).sum();
        if free < needed && options.replace {
            // Files that are replaced give their space back.
            let old = |job: &Job| planned.join(&job.output).symlink_metadata().ok();
            let given: u64 = jobs.iter().filter_map(old).map(|meta| meta.len()).sum();
            needed = needed.saturating_sub(given);
        }
        ensure!(
            free >= needed,
            "Not enough space: {needed} bytes required, {free} available"
        );
    }
    let root = output_root(files, output)?;
    // Create and canonicalize each unique parent directory once instead of per file,
    // preserving symlink-escape checks while cutting redundant filesystem syscalls.
    let mut verified_parents: FxHashSet<PathBuf> = FxHashSet::default();
    let mut parent_errors: std::collections::HashMap<PathBuf, String> =
        std::collections::HashMap::new();
    for job in jobs {
        let Some(parent_rel) = job.output.parent() else {
            continue;
        };
        let parent_rel = parent_rel.to_path_buf();
        if verified_parents.contains(&parent_rel) || parent_errors.contains_key(&parent_rel) {
            continue;
        }
        if options.stopped() {
            report.cancelled = true;
            return Ok(report);
        }
        let parent = root.join(&parent_rel);
        match ensure_safe_dir(&root, &parent) {
            Ok(()) => {
                verified_parents.insert(parent_rel);
            }
            Err(err) => {
                parent_errors.insert(parent_rel, format!("{err:#}"));
            }
        }
    }

    // Decrypt only the RSA header blocks covering AES records of planned jobs.
    let mut by_archive: Vec<Vec<usize>> = vec![Vec::new(); files.archives.len()];
    for job in jobs {
        if job
            .output
            .parent()
            .is_some_and(|p| parent_errors.contains_key(p))
        {
            continue;
        }
        if let Some(slot) = by_archive.get_mut(job.archive) {
            slot.push(job.entry);
        }
    }
    {
        use rayon::prelude::*;
        files
            .archives
            .par_iter()
            .zip(&by_archive)
            .try_for_each(|(archive, entries)| {
                if !entries.is_empty() {
                    archive.prefetch_aes_blocks(entries)?;
                }
                anyhow::Ok(())
            })?;
    }
    let cancelled = || options.stopped();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let bytes = AtomicU64::new(0);
    let stop = AtomicBool::new(false);
    let failures = std::sync::Mutex::new(Vec::new());
    let jobs_n = options.workers(jobs.len());
    // Grab small contiguous batches of sorted jobs so each worker reads sequential
    // `.bdt` runs with less atomic contention.
    const BATCH: usize = 8;
    std::thread::scope(|scope| {
        for _ in 0..jobs_n {
            scope.spawn(|| {
                // Reusable scratch buffers per worker (avoids per-file Vec allocations).
                let mut buffer = Vec::with_capacity(1 << 20);
                let mut decomp = Vec::new();
                while !stop.load(Ordering::Relaxed) && !cancelled() {
                    let start = next.fetch_add(BATCH, Ordering::Relaxed);
                    if start >= jobs.len() {
                        break;
                    }
                    let end = (start + BATCH).min(jobs.len());
                    for job in &jobs[start..end] {
                        if stop.load(Ordering::Relaxed) || cancelled() {
                            break;
                        }
                        if let Some(parent_rel) = job.output.parent()
                            && let Some(err) = parent_errors.get(parent_rel)
                        {
                            failures
                                .lock()
                                .expect("lock")
                                .push(format!("{}: {err}", job.output.display()));
                            progress(done.fetch_add(1, Ordering::Relaxed) + 1, jobs.len());
                            continue;
                        }
                        let archive: &Archive = &files.archives[job.archive];
                        let result = (|| -> Result<u64> {
                            let entry = &archive.header.entries[job.entry];
                            if !options.decompress {
                                // Plain copy: stream via lock-free `pread` through this worker's buffer.
                                return write_with_checked_parent(
                                    &root,
                                    &job.output,
                                    options.replace,
                                    |file| {
                                        archive.copy_entry_fast(
                                            entry,
                                            file,
                                            &mut buffer,
                                            &cancelled,
                                        )
                                    },
                                );
                            }
                            archive.read_entry_fast_into(entry, &mut buffer)?;
                            let payload: &[u8] = if veyveytool_formats::dcx::is_compressed(&buffer)
                            {
                                veyveytool_formats::dcx::decompress_into(&buffer, &mut decomp)?;
                                &decomp
                            } else {
                                &buffer
                            };
                            write_with_checked_parent(
                                &root,
                                &job.output,
                                options.replace,
                                |file| {
                                    file.write_all(payload)?;
                                    Ok(payload.len() as u64)
                                },
                            )?;
                            let written = payload.len() as u64;
                            // Release unusually large outlier buffers so worker RSS stays bounded.
                            if buffer.capacity() > 16 << 20 {
                                buffer = Vec::with_capacity(1 << 20);
                            }
                            if decomp.capacity() > 32 << 20 {
                                decomp = Vec::new();
                            }
                            Ok(written)
                        })();
                        match result {
                            Ok(n) => {
                                bytes.fetch_add(n, Ordering::Relaxed);
                                if let Some(count) = &options.written_bytes {
                                    count.fetch_add(n, Ordering::Relaxed);
                                }
                            }
                            // Stopped mid-file: the temporary file is gone.
                            Err(error) if error.is::<crate::Cancelled>() => break,
                            Err(error) => failures
                                .lock()
                                .expect("lock")
                                .push(format!("{}: {error:#}", job.output.display())),
                        }
                        progress(done.fetch_add(1, Ordering::Relaxed) + 1, jobs.len());
                    }
                }
            });
        }
    });
    report.failed = failures.into_inner().expect("lock");
    report.cancelled = cancelled();
    let finished = done.into_inner();
    report.written = finished.saturating_sub(report.failed.len());
    report.bytes = bytes.into_inner();
    Ok(report)
}

/// Write `rel` under `root` (from [`output_root`]) via a temporary sibling,
/// so failures never leave partial files and symlinks can't lead outside.
pub fn write_file(root: &Path, rel: &Path, data: &[u8], replace: bool) -> Result<()> {
    write_with(root, rel, replace, |file| {
        file.write_all(data)?;
        Ok(data.len() as u64)
    })
    .map(|_| ())
}

/// Create `dir` and verify its canonical path stays inside `root`.
pub(crate) fn ensure_safe_dir(root: &Path, dir: &Path) -> Result<()> {
    let mut current = root.to_path_buf();
    for part in dir.strip_prefix(root)?.components() {
        ensure!(
            matches!(part, Component::Normal(_)),
            "unsafe output directory"
        );
        current.push(part);
        if !current.try_exists()? {
            std::fs::create_dir(&current)?;
        }
        ensure!(!current.is_symlink(), "refusing link {}", current.display());
    }
    ensure!(
        dir.canonicalize()?.starts_with(root),
        "{} escapes the output directory",
        dir.display()
    );
    Ok(())
}

/// Like [`write_with`], assuming the parent directory has already been created
/// and verified with [`ensure_safe_dir`].
pub(crate) fn write_with_checked_parent(
    root: &Path,
    rel: &Path,
    replace: bool,
    fill: impl FnOnce(&mut File) -> Result<u64>,
) -> Result<u64> {
    let path = root.join(rel);
    if path.exists() && !replace {
        bail!("already exists (pass --replace to overwrite)");
    }
    // Never truncate or remove an unrelated .partial file (or follow a link).
    let temp = path.with_added_extension(format!("{}.partial", std::process::id()));
    let mut file = File::create_new(&temp)?;
    let result = (|| -> Result<u64> {
        let written = fill(&mut file)?;
        // The rename publishes a complete file. Let the OS batch disk writes.
        drop(file);
        std::fs::rename(&temp, &path)?;
        Ok(written)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// Like [`write_file`], with `fill` writing the contents into the temporary
/// file (for streaming). Returns what `fill` returns.
pub fn write_with(
    root: &Path,
    rel: &Path,
    replace: bool,
    fill: impl FnOnce(&mut File) -> Result<u64>,
) -> Result<u64> {
    let path = root.join(rel);
    let parent = path.parent().context("output without parent")?;
    ensure_safe_dir(root, parent)?;
    write_with_checked_parent(root, rel, replace, fill)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_escaping_paths() {
        assert!(safe_relative("/chr/c1000.chrbnd.dcx").is_ok());
        assert_eq!(
            safe_relative("\\chr\\c1000.chrbnd.dcx").unwrap(),
            PathBuf::from("chr/c1000.chrbnd.dcx")
        );
        assert!(safe_relative("/../etc/passwd").is_err());
        assert!(safe_relative("").is_err());
    }

    #[test]
    fn hash_tag_matches_std_format() {
        let mut buf = [0u8; 17];
        for h in [0u64, 1, 0xf, 0x10, 0xdead_beef, u64::MAX] {
            assert_eq!(format_hash_tag(h, &mut buf), format!("#{h:x}"));
        }
    }

    #[test]
    fn interrupted_write_keeps_previous_file() {
        let out = tempfile::tempdir().unwrap();
        let root = out.path().canonicalize().unwrap();
        let path = Path::new("chr/a.bin");
        write_file(&root, path, b"old", false).unwrap();
        let result = write_with(&root, path, true, |file| {
            file.write_all(b"partial")?;
            bail!(crate::Cancelled)
        });
        assert!(result.unwrap_err().is::<crate::Cancelled>());
        assert_eq!(std::fs::read(root.join(path)).unwrap(), b"old");
        assert!(!root.join("chr/a.bin.partial").exists());
    }

    #[test]
    fn writer_refuses_game_dir_and_symlink_escapes() {
        let game = tempfile::tempdir().unwrap();
        let files = GameFiles::from_archives(crate::GameKind::DarkSouls3, game.path(), Vec::new());
        assert!(output_root(&files, &game.path().join("out/deeper")).is_err());
        assert!(
            !game.path().join("out").exists(),
            "nothing created in the game dir"
        );
        let out = tempfile::tempdir().unwrap();
        let root = output_root(&files, out.path()).unwrap();
        write_file(&root, Path::new("chr/a.bin"), b"one", false).unwrap();
        assert!(write_file(&root, Path::new("chr/a.bin"), b"two", false).is_err());
        write_file(&root, Path::new("chr/a.bin"), b"two", true).unwrap();
        assert_eq!(std::fs::read(root.join("chr/a.bin")).unwrap(), b"two");
        #[cfg(unix)]
        {
            let elsewhere = tempfile::tempdir().unwrap();
            std::os::unix::fs::symlink(elsewhere.path(), root.join("link")).unwrap();
            assert!(write_file(&root, Path::new("link/x.bin"), b"x", false).is_err());
            assert!(!elsewhere.path().join("x.bin").exists());
            let job = Job {
                archive: 0,
                entry: 0,
                output: PathBuf::from("link/y.bin"),
                name: Some("/link/y.bin".into()),
                size: 1,
            };
            let report = run(&files, &[job], &root, &Options::default(), &|_, _| {}).unwrap();
            assert_eq!(report.failed.len(), 1);
            assert!(!elsewhere.path().join("y.bin").exists());
        }
    }
}
