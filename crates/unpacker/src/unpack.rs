//! Planning and running extraction: whole games, single archives or a
//! filtered selection ("selective unpack"), in parallel and without ever
//! writing outside the output directory.
use super::{Archive, GameFiles, glob_match};
use anyhow::{Context, Result, bail, ensure};
use std::collections::HashSet;
use std::fs::File;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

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
    /// Set to stop: workers finish the file they are writing and stop.
    pub cancel: Option<std::sync::Arc<AtomicBool>>,
}

#[derive(Clone, Debug)]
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
    std::fs::create_dir_all(output).with_context(|| format!("create {}", output.display()))?;
    Ok(output.canonicalize()?)
}

/// Turn a dictionary path into a relative output path, refusing anything
/// that could escape the output root.
pub fn safe_relative(path: &str) -> Result<PathBuf> {
    let trimmed = path.trim_start_matches(['/', '\\']);
    let mut out = PathBuf::new();
    for component in Path::new(&trimmed.replace('\\', "/")).components() {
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

pub fn plan(files: &GameFiles, options: &Options) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    let mut seen = HashSet::new();
    // Later archives override earlier ones; iterate newest first so the
    // live copy of a file wins its destination.
    for (a, archive) in files.archives.iter().enumerate().rev() {
        if !options.archives.is_empty()
            && !options.archives.iter().any(|w| {
                archive.name.eq_ignore_ascii_case(w) || stem(&archive.name).eq_ignore_ascii_case(w)
            })
        {
            continue;
        }
        for (e, entry) in archive.header.entries.iter().enumerate() {
            let name = archive.name_of(entry).map(str::to_owned);
            let hash_tag = format!("#{:x}", entry.hash);
            if !options.filters.is_empty()
                && !options.filters.iter().any(|f| {
                    let f = if f.starts_with('#') {
                        f.to_lowercase()
                    } else {
                        super::bhd5::normalize(f)
                    };
                    name.as_deref().is_some_and(|n| glob_match(&f, n)) || glob_match(&f, &hash_tag)
                })
            {
                continue;
            }
            let rel = match (&name, options.indexed) {
                (Some(name), false) => safe_relative(name)?,
                _ => PathBuf::from(stem(&archive.name))
                    .join(entry.bucket.to_string())
                    .join(format!("{}.bin", entry.index)),
            };
            let rel = if name.is_none() && !options.indexed {
                PathBuf::from("_unknown")
                    .join(stem(&archive.name))
                    .join(format!("{:016x}.bin", entry.hash))
            } else {
                rel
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
                name,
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
    let root = output_root(files, output)?;
    let cancelled = || {
        options
            .cancel
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
    };
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let bytes = AtomicU64::new(0);
    let stop = AtomicBool::new(false);
    let failures = std::sync::Mutex::new(Vec::new());
    let jobs_n = match options.jobs {
        0 => std::thread::available_parallelism()
            .map_or(2, |n| n.get())
            .min(8),
        n => n,
    }
    .min(jobs.len().max(1));
    std::thread::scope(|scope| {
        for _ in 0..jobs_n {
            scope.spawn(|| {
                let mut handles: Vec<Option<File>> =
                    (0..files.archives.len()).map(|_| None).collect();
                // One reusable chunk buffer per worker (bounded memory).
                let mut buffer = Vec::with_capacity(1 << 20);
                while !stop.load(Ordering::Relaxed) && !cancelled() {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = jobs.get(i) else { break };
                    let archive: &Archive = &files.archives[job.archive];
                    let result = (|| -> Result<u64> {
                        let handle = match &mut handles[job.archive] {
                            Some(h) => h,
                            slot => slot.insert(File::open(&archive.data_path)?),
                        };
                        let entry = &archive.header.entries[job.entry];
                        if !options.decompress {
                            // Plain copy: stream through this worker's buffer.
                            return write_with(&root, &job.output, options.replace, |file| {
                                let mut out = std::io::BufWriter::with_capacity(1 << 16, file);
                                let written = archive.copy_entry(
                                    handle,
                                    entry,
                                    &mut out,
                                    &mut buffer,
                                    &cancelled,
                                )?;
                                out.flush()?;
                                Ok(written)
                            });
                        }
                        let mut data = archive.read_entry(handle, entry)?;
                        if veyveytool_formats::dcx::is_compressed(&data) {
                            data = veyveytool_formats::dcx::decompress(&data)?;
                        }
                        write_file(&root, &job.output, &data, options.replace)?;
                        Ok(data.len() as u64)
                    })();
                    match result {
                        Ok(n) => {
                            bytes.fetch_add(n, Ordering::Relaxed);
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
    std::fs::create_dir_all(parent)?;
    // Symlinked directories inside the output could point elsewhere.
    ensure!(
        parent.canonicalize()?.starts_with(root),
        "{} escapes the output directory",
        rel.display()
    );
    if path.exists() && !replace {
        bail!("already exists (pass --replace to overwrite)");
    }
    let temp = path.with_extension(format!(
        "{}partial",
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| format!("{e}."))
            .unwrap_or_default()
    ));
    let result = (|| -> Result<u64> {
        let mut file = File::create(&temp)?;
        let written = fill(&mut file)?;
        file.sync_data().ok();
        std::fs::rename(&temp, &path)?;
        Ok(written)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_escaping_paths() {
        assert!(safe_relative("/chr/c1000.chrbnd.dcx").is_ok());
        assert!(safe_relative("/../etc/passwd").is_err());
        assert!(safe_relative("").is_err());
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
        }
    }
}
