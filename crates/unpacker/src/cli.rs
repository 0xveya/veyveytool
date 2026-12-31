//! `veyveytool unpack`: the nuxe command line and binder/asset open/pack tools.
use crate::cli_repack::{OpenArgs, PackArgs};
use crate::{Archive, GameFiles, GameKind, KeySource, unpack};
use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use std::ffi::OsString;
use std::path::PathBuf;

pub use crate::cli_repack::run_auto;

#[derive(Parser, Debug)]
#[command(
    name = "unpack",
    about = "Inspect and extract FromSoftware BDT archives"
)]
pub struct Command {
    #[command(subcommand)]
    pub action: Action,
}

#[derive(Args, Debug, Clone)]
pub struct Common {
    /// Game directory (the folder with the exe) or one `.bhd`/`.bhd5` header.
    pub input: PathBuf,
    /// A BinderKeys checkout overriding the bundled keys and dictionaries.
    #[arg(long)]
    pub keys: Option<PathBuf>,
}

#[derive(Args, Debug)]
pub struct Compare {
    #[command(flatten)]
    common: Common,
    #[arg(long, short)]
    output: PathBuf,
    /// Select paths or #hash globs (repeatable).
    #[arg(long = "filter", short)]
    filters: Vec<String>,
    #[arg(long = "archive")]
    archives: Vec<String>,
    #[arg(long, short, default_value_t = 0)]
    jobs: usize,
    #[arg(long)]
    indexed: bool,
    #[arg(long)]
    json: bool,
}

#[derive(Subcommand, Debug)]
pub enum Action {
    /// Compare a directory without writing to it.
    #[command(visible_alias = "diff")]
    Status(Compare),
    /// Restore missing and different files, leaving extras untouched.
    Update(Compare),
    /// Show archives, encryption and dictionary coverage as JSON.
    Inspect(Common),
    /// List entries (resolved name, hash, size), optionally filtered.
    List {
        #[command(flatten)]
        common: Common,
        /// Globs on resolved paths (`/chr/c2240*`) or `#hash`.
        #[arg(long = "filter", short)]
        filters: Vec<String>,
        /// Print entries without a known name too.
        #[arg(long)]
        unnamed: bool,
    },
    /// Copy single files by path, e.g. `/script/aicommon.luabnd.dcx`.
    Extract {
        #[command(flatten)]
        common: Common,
        /// Paths inside the game.
        #[arg(required = true)]
        paths: Vec<String>,
        #[arg(long, short)]
        output: PathBuf,
        /// Decompress DCX files.
        #[arg(long)]
        decompress: bool,
        #[arg(long)]
        replace: bool,
    },
    /// Unpack a whole game, some archives, or a filtered selection.
    Unpack {
        #[command(flatten)]
        common: Common,
        #[arg(long, short)]
        output: PathBuf,
        /// Only matching entries (repeatable): selective unpacking.
        #[arg(long = "filter", short)]
        filters: Vec<String>,
        /// Only these archives (`Data1`, `LqChrEbl.bhd`, ...).
        #[arg(long = "archive")]
        archives: Vec<String>,
        /// nuxe-style `<archive>/<bucket>/<index>.bin` names.
        #[arg(long)]
        indexed: bool,
        #[arg(long)]
        decompress: bool,
        #[arg(long)]
        replace: bool,
        /// Worker threads (default: cores, at most 8).
        #[arg(long, short, default_value_t = 0)]
        jobs: usize,
        /// Plan only.
        #[arg(long)]
        dry_run: bool,
    },
    /// Open binders, TPFs, textures, scripts, FMGs, PARAMs or DCX files.
    Open(OpenArgs),
    /// Repack opened manifest folders or edited FMG/PARAM files back into game files.
    Pack(PackArgs),
    /// Drag-and-drop auto mode: open files or repack manifest folders beside themselves.
    #[command(external_subcommand)]
    Auto(Vec<OsString>),
}

/// Open a game directory, or a single header inside one.
fn open(common: &Common) -> Result<GameFiles> {
    let keys = KeySource {
        dir: common.keys.clone(),
    };
    let input = &common.input;
    if input.is_file() {
        let dir = input.parent().context("header without a directory")?;
        let game =
            GameKind::detect(dir).or_else(|_| GameKind::detect(dir.parent().unwrap_or(dir)))?;
        let game_dir = if GameKind::detect(dir).is_ok() {
            dir
        } else {
            dir.parent().unwrap_or(dir)
        };
        let archive = Archive::open_path(game, game_dir, input, &keys)?;
        return Ok(GameFiles::from_archives(game, game_dir, vec![archive]));
    }
    GameFiles::open(input, &keys)
}

pub fn run(command: Command) -> Result<()> {
    match command.action {
        Action::Status(args) => compare(args, false)?,
        Action::Update(args) => compare(args, true)?,
        Action::Open(args) => crate::cli_repack::run_open(args, cancellation()?)?,
        Action::Pack(args) => crate::cli_repack::run_pack(args, cancellation()?)?,
        Action::Auto(raw) => {
            let paths = crate::cli_repack::parse_auto_paths(&raw)?;
            crate::cli_repack::run_auto(&paths)?;
        }
        Action::Inspect(common) => {
            let files = open(&common)?;
            let archives: Vec<_> = files
                .archives
                .iter()
                .map(|a| {
                    let named = a.header.entries.iter().filter(|e| a.name_of(e).is_some()).count();
                    serde_json::json!({
                        "archive": a.name,
                        "encrypted_header": a.encrypted_header,
                        "buckets": a.header.buckets,
                        "entries": a.header.entries.len(),
                        "named": named,
                        "encrypted_entries": a.header.entries.iter().filter(|e| a.is_encrypted(e)).count(),
                        "bytes": a.header.entries.iter().map(|e| e.len()).sum::<u64>(),
                    })
                })
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "game": files.game.label(),
                    "format": files.game.format(),
                    "loose": files.is_loose(),
                    "archives": archives,
                    "skipped": files.skipped,
                }))?
            );
        }
        Action::List {
            common,
            filters,
            unnamed,
        } => {
            let files = open(&common)?;
            if files.is_loose() {
                let norm_filters: Vec<String> =
                    filters.iter().map(|f| crate::bhd5::normalize(f)).collect();
                for (path, real) in files.loose_entries() {
                    if !norm_filters.is_empty()
                        && !norm_filters.iter().any(|f| crate::glob_match(f, &path))
                    {
                        continue;
                    }
                    let len = real.metadata().map_or(0, |m| m.len());
                    println!("{path}\t-\t{len}\tloose");
                }
                return Ok(());
            }
            let options = unpack::Options {
                filters,
                ..Default::default()
            };
            for job in unpack::plan(&files, &options)? {
                if job.name.is_none() && !unnamed {
                    continue;
                }
                let archive = &files.archives[job.archive];
                let entry = &archive.header.entries[job.entry];
                println!(
                    "{}\t{:#x}\t{}\t{}",
                    job.name.as_deref().unwrap_or("?"),
                    entry.hash,
                    entry.len(),
                    archive.name
                );
            }
        }
        Action::Extract {
            common,
            paths,
            output,
            decompress,
            replace,
        } => run_extract(&common, &paths, &output, decompress, replace)?,
        Action::Unpack {
            common,
            output,
            filters,
            archives,
            indexed,
            decompress,
            replace,
            jobs,
            dry_run,
        } => {
            let files = open(&common)?;
            let cancel = cancellation()?;
            let options = unpack::Options {
                filters,
                archives,
                indexed,
                replace,
                decompress,
                jobs,
                dry_run,
                cancel: Some(cancel),
                ..Default::default()
            };
            let plan = unpack::plan(&files, &options)?;
            let started = std::time::Instant::now();
            let last = std::sync::atomic::AtomicUsize::new(0);
            let report = unpack::run(&files, &plan, &output, &options, &|done, total| {
                let percent = done * 100 / total.max(1);
                if last.swap(percent, std::sync::atomic::Ordering::Relaxed) != percent {
                    eprint!("\r{done}/{total} files ({percent}%)");
                }
            })?;
            eprintln!();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "game": files.game.label(),
                    "output": output,
                    "planned": report.planned,
                    "written": report.written,
                    "unnamed": report.unnamed,
                    "bytes": report.bytes,
                    "seconds": started.elapsed().as_secs_f64(),
                    "failed": report.failed.iter().take(20).collect::<Vec<_>>(),
                    "failed_count": report.failed.len(),
                    "cancelled": report.cancelled,
                }))?
            );
            if report.cancelled {
                anyhow::bail!(
                    "Stopped after {} of {} files",
                    report.written,
                    report.planned
                );
            }
            if !report.failed.is_empty() {
                anyhow::bail!("{} files failed", report.failed.len());
            }
        }
    }
    Ok(())
}

pub(crate) fn cancellation() -> Result<std::sync::Arc<std::sync::atomic::AtomicBool>> {
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = cancel.clone();
    let _ = ctrlc::set_handler(move || flag.store(true, std::sync::atomic::Ordering::Relaxed));
    Ok(cancel)
}

fn compare(args: Compare, update: bool) -> Result<()> {
    use crate::compare::{Cache, State};
    let files = open(&args.common)?;
    let options = unpack::Options {
        archives: args.archives,
        filters: args.filters,
        indexed: args.indexed,
        replace: update,
        jobs: args.jobs,
        cancel: Some(cancellation()?),
        ..Default::default()
    };
    let diff = Cache::default().scan(&files, &args.output, &options, &|_, _| {})?;
    let report = if update {
        let changes = diff.changes(true);
        Some(unpack::run(
            &files,
            &changes,
            &args.output,
            &options,
            &|_, _| {},
        )?)
    } else {
        None
    };
    if args.json {
        let archives: Vec<_> = files.archives.iter().map(|a| &a.name).collect();
        #[derive(serde::Serialize)]
        struct Output<'a> {
            archives: Vec<&'a String>,
            skipped: &'a [String],
            #[serde(flatten)]
            diff: &'a crate::compare::Diff,
            report: Option<&'a unpack::Report>,
        }
        let mut stdout = std::io::BufWriter::new(std::io::stdout().lock());
        serde_json::to_writer(
            &mut stdout,
            &Output {
                archives,
                skipped: &files.skipped,
                diff: &diff,
                report: report.as_ref(),
            },
        )?;
        std::io::Write::write_all(&mut stdout, b"\n")?;
        std::io::Write::flush(&mut stdout)?;
    } else {
        for error in &files.skipped {
            eprintln!("Skipped: {error}");
        }
        let mut same = 0;
        for item in &diff.entries {
            if item.state == State::Same {
                same += 1;
            } else {
                println!("{:?}\t{}", item.state, item.job.output.display());
            }
        }
        for path in &diff.extra {
            println!("Extra\t{}", path.display());
        }
        println!("{same} same, {} unknown names", diff.unnamed);
        if let Some(report) = &report {
            println!("{} files written, {} bytes", report.written, report.bytes);
            for error in &report.failed {
                eprintln!("{error}");
            }
        }
    }
    if let Some(report) = report {
        anyhow::ensure!(!report.cancelled, "cancelled");
        anyhow::ensure!(
            report.failed.is_empty(),
            "{} writes failed",
            report.failed.len()
        );
    }
    Ok(())
}

fn run_extract(
    common: &Common,
    paths: &[String],
    output: &std::path::Path,
    decompress: bool,
    replace: bool,
) -> Result<()> {
    use rayon::prelude::*;
    use rustc_hash::FxHashSet;
    use std::io::Write as _;

    let files = open(common)?;
    // The same checked writer as `unpack`: not inside the game
    // directory, no symlink escapes, no partial files.
    let root = unpack::output_root(&files, output)?;

    struct ExtractItem {
        index: usize,
        rel: PathBuf,
        loc: crate::Location,
    }
    let mut items = Vec::with_capacity(paths.len());
    let mut verified_parents: FxHashSet<PathBuf> = FxHashSet::default();
    let mut seen_rels: FxHashSet<PathBuf> = FxHashSet::default();
    let mut has_dups = false;
    for (index, path) in paths.iter().enumerate() {
        let loc = files
            .locate(path)
            .with_context(|| format!("{path} not found"))?;
        let normalized = crate::bhd5::normalize(path);
        let mut rel = unpack::safe_relative(&normalized)?;
        if decompress && let Some(s) = rel.to_str().and_then(|s| s.strip_suffix(".dcx")) {
            rel = PathBuf::from(s);
        }
        if !seen_rels.insert(rel.clone()) {
            has_dups = true;
        }
        if let Some(parent_rel) = rel.parent()
            && verified_parents.insert(parent_rel.to_path_buf())
        {
            unpack::ensure_safe_dir(&root, &root.join(parent_rel))?;
        }
        items.push(ExtractItem { index, rel, loc });
    }

    // Sort archive items by `(archive, offset)` and prefetch lazy AES blocks.
    let mut by_archive: Vec<Vec<usize>> = vec![Vec::new(); files.archives.len()];
    for item in &items {
        if let crate::Location::Archive { archive, entry } = item.loc {
            by_archive[archive].push(entry);
        }
    }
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

    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_unstable_by_key(|&i| match items[i].loc {
        crate::Location::Archive { archive, entry } => (
            0u8,
            archive,
            files.archives[archive].header.entries[entry].offset,
        ),
        crate::Location::Loose(_) => (1u8, 0, i as u64),
    });

    let extract_one = |item: &ExtractItem| -> Result<(usize, PathBuf, u64)> {
        let target = root.join(&item.rel);
        let written = match &item.loc {
            crate::Location::Loose(real) if !decompress => {
                // In-kernel copy (`copy_file_range` on Linux) avoids userspace copies.
                unpack::write_with_checked_parent(&root, &item.rel, replace, |dst| {
                    let mut src = std::fs::File::open(real)
                        .with_context(|| format!("read {}", real.display()))?;
                    Ok(std::io::copy(&mut src, dst)?)
                })
                .with_context(|| target.display().to_string())?
            }
            crate::Location::Loose(real) => {
                let data =
                    std::fs::read(real).with_context(|| format!("read {}", real.display()))?;
                let payload = veyveytool_formats::dcx::decompress_cow(&data)?;
                unpack::write_with_checked_parent(&root, &item.rel, replace, |dst| {
                    dst.write_all(&payload)?;
                    Ok(payload.len() as u64)
                })
                .with_context(|| target.display().to_string())?
            }
            crate::Location::Archive { archive, entry } if !decompress => {
                let archive = &files.archives[*archive];
                let entry = &archive.header.entries[*entry];
                let mut buf = Vec::new();
                unpack::write_with_checked_parent(&root, &item.rel, replace, |dst| {
                    archive.copy_entry_fast(entry, dst, &mut buf, &|| false)
                })
                .with_context(|| target.display().to_string())?
            }
            crate::Location::Archive { archive, entry } => {
                let archive = &files.archives[*archive];
                let entry = &archive.header.entries[*entry];
                let data = archive.read_entry_fast(entry)?;
                let payload = veyveytool_formats::dcx::decompress_cow(&data)?;
                unpack::write_with_checked_parent(&root, &item.rel, replace, |dst| {
                    dst.write_all(&payload)?;
                    Ok(payload.len() as u64)
                })
                .with_context(|| target.display().to_string())?
            }
        };
        Ok((item.index, target, written))
    };

    let mut results: Vec<(usize, PathBuf, u64)> = if order.len() <= 1 || has_dups {
        order
            .into_iter()
            .map(|i| extract_one(&items[i]))
            .collect::<Result<_>>()?
    } else {
        order
            .into_par_iter()
            .map(|i| extract_one(&items[i]))
            .collect::<Result<_>>()?
    };
    results.sort_unstable_by_key(|(idx, _, _)| *idx);
    for (_, target, written) in results {
        println!("{}\t{written} bytes", target.display());
    }
    Ok(())
}
