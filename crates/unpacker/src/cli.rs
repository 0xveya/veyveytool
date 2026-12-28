//! `veyveytool unpack`: the nuxe command line on every platform.
use crate::{Archive, GameFiles, GameKind, KeySource, unpack};
use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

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

#[derive(Subcommand, Debug)]
pub enum Action {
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
        } => {
            let files = open(&common)?;
            // The same checked writer as `unpack`: not inside the game
            // directory, no symlink escapes, no partial files.
            let root = unpack::output_root(&files, &output)?;
            for path in paths {
                let mut data = files.read(&path)?;
                if decompress && veyveytool_formats::dcx::is_compressed(&data) {
                    data = veyveytool_formats::dcx::decompress(&data)?;
                }
                let normalized = crate::bhd5::normalize(&path);
                let mut rel = unpack::safe_relative(&normalized)?;
                if decompress && let Some(s) = rel.to_str().and_then(|s| s.strip_suffix(".dcx")) {
                    rel = PathBuf::from(s);
                }
                let target = root.join(&rel);
                unpack::write_file(&root, &rel, &data, replace)
                    .with_context(|| target.display().to_string())?;
                println!("{}\t{} bytes", target.display(), data.len());
            }
        }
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
            // Ctrl+C stops after the files being written (no partial files).
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            {
                let cancel = cancel.clone();
                let _ = ctrlc::set_handler(move || {
                    cancel.store(true, std::sync::atomic::Ordering::Relaxed)
                });
            }
            let options = unpack::Options {
                filters,
                archives,
                indexed,
                replace,
                decompress,
                jobs,
                dry_run,
                cancel: Some(cancel.clone()),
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
