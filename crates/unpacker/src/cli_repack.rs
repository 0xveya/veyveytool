//! CLI subcommands `open`, `pack`, and drag-and-drop auto dispatch shared by
//! `veyveytool-unpack` and `veyveytool unpack`.
use crate::{GameFiles, GameKind, KeySource, bhd5, glob_match, unpack};
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, ValueEnum};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use veyveytool_repack::{
    FileKind, Layout, OpenOptions, OpenReport, PackOptions, PackReport, ParamDefSet, ParamFormat,
    ScriptFormat, TextFormat, TextureFormat, classify_path, is_packable_path, open_bytes,
    open_paths, pack_paths,
};

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
pub enum TextureArg {
    #[default]
    Dds,
    Png,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
pub enum ScriptArg {
    #[default]
    Raw,
    Lua,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
pub enum TextArg {
    #[default]
    Raw,
    Json,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
pub enum ParamArg {
    #[default]
    Raw,
    Csv,
    Toml,
}

#[derive(Args, Debug)]
pub struct OpenArgs {
    /// Files, folders, or game directories to open.
    #[arg(required = true)]
    pub inputs: Vec<PathBuf>,
    /// Output folder (omit to write beside each input file; required for archived game dirs).
    #[arg(long, short)]
    pub output: Option<PathBuf>,
    /// How textures inside TPF/DDS files are written.
    #[arg(long, value_enum, default_value_t = TextureArg::Dds)]
    pub textures: TextureArg,
    /// How Lua 5.0 and ESD scripts are written.
    #[arg(long, value_enum, default_value_t = ScriptArg::Raw)]
    pub scripts: ScriptArg,
    /// How FMG message files are written.
    #[arg(long, value_enum, default_value_t = TextArg::Raw)]
    pub text: TextArg,
    /// How PARAM tables are written.
    #[arg(long, value_enum, default_value_t = ParamArg::Raw)]
    pub params: ParamArg,
    /// Only extract these asset kinds (textures, scripts, text, params, animations, models, maps).
    #[arg(long = "only", value_delimiter = ',')]
    pub only: Vec<String>,
    /// Filter paths by glob when opening a game directory or folder (repeatable).
    #[arg(long = "filter", short)]
    pub filters: Vec<String>,
    /// Do not open nested binders, TPFs, scripts, FMGs or PARAMs inside binders.
    #[arg(long)]
    pub no_recursive: bool,
    /// Keep standalone non-container DCX files compressed.
    #[arg(long)]
    pub raw_dcx: bool,
    /// ParamDef `.paramdefbnd[.dcx]`, `.paramdef`, or Paramdex XML file/folder (repeatable).
    #[arg(long = "paramdef")]
    pub paramdefs: Vec<PathBuf>,
    /// BinderKeys checkout overriding bundled keys when opening archived games.
    #[arg(long)]
    pub keys: Option<PathBuf>,
    /// Worker threads (default: cores, at most 8).
    #[arg(long, short, default_value_t = 0)]
    pub jobs: usize,
    /// Machine-readable JSON summary.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct PackArgs {
    /// Opened manifest folders (`_veyvey-manifest.json`, `_yabber-*.xml`, `_witchy-*.xml`)
    /// or converted `.fmg.json` / `.param.csv` / `.param.toml` files.
    #[arg(required = true)]
    pub inputs: Vec<PathBuf>,
    /// Destination folder (omit to write beside each input folder/file).
    #[arg(long, short)]
    pub output: Option<PathBuf>,
    /// Do not create a `.bak` copy of an existing target file.
    #[arg(long)]
    pub no_backup: bool,
    /// Allow writing directly into a detected FromSoftware game directory.
    #[arg(long)]
    pub allow_game_dir: bool,
    /// ParamDef `.paramdefbnd[.dcx]`, `.paramdef`, or Paramdex XML file/folder (repeatable).
    #[arg(long = "paramdef")]
    pub paramdefs: Vec<PathBuf>,
    /// Worker threads (default: cores, at most 8).
    #[arg(long, short, default_value_t = 0)]
    pub jobs: usize,
    /// Machine-readable JSON summary.
    #[arg(long)]
    pub json: bool,
}

pub(crate) fn run_open(args: OpenArgs, cancel: Arc<AtomicBool>) -> Result<()> {
    let only = parse_kinds(&args.only)?;
    let paramdefs = load_paramdefs(&args.paramdefs, &args.inputs)?;
    let opts = OpenOptions {
        textures: match args.textures {
            TextureArg::Dds => TextureFormat::Dds,
            TextureArg::Png => TextureFormat::Png,
        },
        scripts: match args.scripts {
            ScriptArg::Raw => ScriptFormat::Raw,
            ScriptArg::Lua => ScriptFormat::Lua,
        },
        text: match args.text {
            TextArg::Raw => TextFormat::Raw,
            TextArg::Json => TextFormat::Json,
        },
        params: match args.params {
            ParamArg::Raw => ParamFormat::Raw,
            ParamArg::Csv => ParamFormat::Csv,
            ParamArg::Toml => ParamFormat::Toml,
        },
        decompress_dcx: !args.raw_dcx,
        recursive: !args.no_recursive,
        only,
        jobs: args.jobs,
        replace: true,
        paramdefs,
        cancel: Some(cancel),
    };

    let started = std::time::Instant::now();
    let mut total = OpenReport::default();
    let mut plain_inputs = Vec::new();
    let keys = KeySource { dir: args.keys };

    for input in &args.inputs {
        if input.is_dir() && GameKind::detect(input).is_ok() {
            let files = GameFiles::open(input, &keys)?;
            if !files.is_loose() {
                let out = args.output.as_deref().context(
                    "opening an archived game directory requires `-o <OUTPUT>` outside the game",
                )?;
                let rep = open_archived_game(&files, out, &args.filters, &opts)?;
                merge_open(&mut total, rep);
                continue;
            }
            // Loose game install (DSR): apply optional `--filter` on top of loose files.
            if !args.filters.is_empty() {
                let out = args
                    .output
                    .as_deref()
                    .context("opening a game directory with `--filter` requires `-o <OUTPUT>`")?;
                let rep = open_loose_filtered(&files, out, &args.filters, &opts)?;
                merge_open(&mut total, rep);
                continue;
            }
        }
        plain_inputs.push(input.clone());
    }

    if !plain_inputs.is_empty() {
        let rep = open_paths(&plain_inputs, args.output.as_deref(), &opts, &|_, _| {})?;
        merge_open(&mut total, rep);
    }

    print_open_report(&total, started.elapsed().as_secs_f64(), args.json)?;
    ensure!(!total.cancelled, "cancelled");
    ensure!(
        total.errors.is_empty(),
        "{} files failed",
        total.errors.len()
    );
    Ok(())
}

pub(crate) fn run_pack(args: PackArgs, cancel: Arc<AtomicBool>) -> Result<()> {
    let paramdefs = load_paramdefs(&args.paramdefs, &args.inputs)?;
    let opts = PackOptions {
        output: args.output,
        backup: !args.no_backup,
        allow_game_dir: args.allow_game_dir,
        paramdefs,
        jobs: args.jobs,
        cancel: Some(cancel),
    };
    let started = std::time::Instant::now();
    let report = pack_paths(&args.inputs, &opts, &|_, _| {})?;
    print_pack_report(&report, started.elapsed().as_secs_f64(), args.json)?;
    ensure!(!report.cancelled, "cancelled");
    ensure!(
        report.errors.is_empty(),
        "{} packs failed",
        report.errors.len()
    );
    Ok(())
}

/// Auto-dispatch for drag-and-drop onto the executable: pack manifest folders
/// or converted text files, and open containers beside themselves.
pub fn run_auto(paths: &[PathBuf]) -> Result<()> {
    ensure!(!paths.is_empty(), "no paths given");
    let cancel = super::cli::cancellation()?;
    let mut to_pack = Vec::new();
    let mut to_open = Vec::new();
    for p in paths {
        if is_packable_path(p) {
            to_pack.push(p.clone());
        } else {
            to_open.push(p.clone());
        }
    }
    let paramdefs = load_paramdefs(&[], paths)?;
    let mut errors = Vec::new();
    if !to_open.is_empty() {
        let opts = OpenOptions {
            textures: TextureFormat::Dds,
            scripts: ScriptFormat::Raw,
            text: TextFormat::Json,
            params: ParamFormat::Raw,
            decompress_dcx: true,
            recursive: true,
            paramdefs: paramdefs.clone(),
            cancel: Some(cancel.clone()),
            ..Default::default()
        };
        let rep = open_paths(&to_open, None, &opts, &|_, _| {})?;
        println!(
            "Opened {} ({} files, {} bytes)",
            rep.opened, rep.written, rep.bytes
        );
        errors.extend(rep.errors);
    }
    if !to_pack.is_empty() {
        let opts = PackOptions {
            output: None,
            backup: true,
            allow_game_dir: false,
            paramdefs,
            cancel: Some(cancel),
            ..Default::default()
        };
        let rep = pack_paths(&to_pack, &opts, &|_, _| {})?;
        println!("Packed {} ({} bytes)", rep.packed, rep.bytes);
        for fb in &rep.fallbacks {
            eprintln!("Note: {fb}");
        }
        errors.extend(rep.errors);
    }
    for e in &errors {
        eprintln!("{e}");
    }
    ensure!(errors.is_empty(), "{} operations failed", errors.len());
    Ok(())
}

fn parse_kinds(raw: &[String]) -> Result<Vec<FileKind>> {
    let mut out = Vec::new();
    for item in raw {
        let kind = FileKind::parse(item).with_context(|| {
            format!(
                "unknown kind {item:?} (expected textures, scripts, text, params, animations, models, maps, other)"
            )
        })?;
        if !out.contains(&kind) {
            out.push(kind);
        }
    }
    Ok(out)
}

fn load_paramdefs(explicit: &[PathBuf], inputs: &[PathBuf]) -> Result<Option<Arc<ParamDefSet>>> {
    let mut defs = ParamDefSet::default();
    for p in explicit {
        defs.load_path(p)
            .with_context(|| format!("load paramdef {}", p.display()))?;
    }
    // Auto-load DSR's bundled paramdef binder if opening from a DSR directory.
    for input in inputs {
        for ancestor in input.ancestors() {
            let cand = ancestor.join("paramdef/paramdef.paramdefbnd.dcx");
            if cand.is_file() {
                let _ = defs.load_path(&cand);
                break;
            }
        }
    }
    // Seed built-in known combat/map definitions for games without a shipped paramdefbnd.
    if defs.is_empty() {
        for layout in [Layout::Er, Layout::Ds3, Layout::Ds1] {
            let builtin = ParamDefSet::builtin(layout);
            if defs.is_empty() {
                defs = builtin;
            }
        }
    }
    Ok((!defs.is_empty()).then(|| Arc::new(defs)))
}

fn open_archived_game(
    files: &GameFiles,
    output: &Path,
    filters: &[String],
    options: &OpenOptions,
) -> Result<OpenReport> {
    let root = unpack::output_root(files, output)?;
    let plan_opts = unpack::Options {
        filters: filters.to_vec(),
        ..Default::default()
    };
    let mut jobs = unpack::plan(files, &plan_opts)?;
    if !options.only.is_empty() {
        jobs.retain(|j| {
            let path = j.name.as_deref().unwrap_or_default();
            options.only.contains(&classify_path(path))
        });
    }
    let mut by_archive: Vec<Vec<usize>> = vec![Vec::new(); files.archives.len()];
    for job in &jobs {
        by_archive[job.archive].push(job.entry);
    }
    files
        .archives
        .par_iter()
        .zip(&by_archive)
        .try_for_each(|(arch, entries)| {
            if !entries.is_empty() {
                arch.prefetch_aes_blocks(entries)?;
            }
            anyhow::Ok(())
        })?;

    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(options.workers(jobs.len()))
        .build()?;
    let done = AtomicUsize::new(0);
    let parts: Vec<OpenReport> = pool.install(|| {
        jobs.par_iter()
            .map(|job| {
                if options
                    .cancel
                    .as_ref()
                    .is_some_and(|c| c.load(Ordering::Relaxed))
                {
                    return OpenReport {
                        cancelled: true,
                        ..Default::default()
                    };
                }
                let arch = &files.archives[job.archive];
                let entry = &arch.header.entries[job.entry];
                let name = job
                    .output
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("entry.bin");
                let dst = root.join(job.output.parent().unwrap_or(Path::new("")));
                let res = arch
                    .read_entry_fast(entry)
                    .and_then(|data| {
                        let sibling_bdt = job.name.as_deref().and_then(|n| {
                            let lower = n.to_ascii_lowercase();
                            if lower.ends_with("bhd") {
                                let bdt_path = format!("{}bdt", &n[..n.len() - 3]);
                                files.read(&bdt_path).ok()
                            } else {
                                None
                            }
                        });
                        open_bytes(name, &data, sibling_bdt.as_deref(), &dst, options)
                    })
                    .unwrap_or_else(|e| OpenReport {
                        errors: vec![format!("{}: {e:#}", job.output.display())],
                        ..Default::default()
                    });
                done.fetch_add(1, Ordering::Relaxed);
                res
            })
            .collect()
    });

    let mut report = OpenReport::default();
    for p in parts {
        merge_open(&mut report, p);
    }
    Ok(report)
}

fn open_loose_filtered(
    files: &GameFiles,
    output: &Path,
    filters: &[String],
    options: &OpenOptions,
) -> Result<OpenReport> {
    let root = unpack::output_root(files, output)?;
    let norm_filters: Vec<String> = filters.iter().map(|f| bhd5::normalize(f)).collect();
    let matched: Vec<(PathBuf, PathBuf)> = files
        .loose_entries()
        .into_iter()
        .filter(|(norm, _)| norm_filters.iter().any(|f| glob_match(f, norm)))
        .filter(|(norm, _)| options.only.is_empty() || options.only.contains(&classify_path(norm)))
        .filter_map(|(_, real)| {
            let rel = real.strip_prefix(&files.dir).ok()?;
            let dst = root.join(rel.parent().unwrap_or(Path::new("")));
            Some((real, dst))
        })
        .collect();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(options.workers(matched.len()))
        .build()?;
    let parts: Vec<OpenReport> = pool.install(|| {
        matched
            .par_iter()
            .map(|(src, dst)| {
                veyveytool_repack::open_file(src, dst, options).unwrap_or_else(|e| OpenReport {
                    errors: vec![format!("{}: {e:#}", src.display())],
                    ..Default::default()
                })
            })
            .collect()
    });
    let mut report = OpenReport::default();
    for p in parts {
        merge_open(&mut report, p);
    }
    Ok(report)
}

fn merge_open(dst: &mut OpenReport, src: OpenReport) {
    dst.opened += src.opened;
    dst.written += src.written;
    dst.bytes += src.bytes;
    dst.outputs.extend(src.outputs);
    dst.errors.extend(src.errors);
    dst.cancelled |= src.cancelled;
}

fn print_open_report(report: &OpenReport, seconds: f64, json: bool) -> Result<()> {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "opened": report.opened,
                "written": report.written,
                "bytes": report.bytes,
                "outputs": report.outputs,
                "seconds": seconds,
                "errors": report.errors,
                "cancelled": report.cancelled,
            }))?
        );
    } else {
        println!(
            "Opened {} item(s): {} files, {} bytes in {:.3}s",
            report.opened, report.written, report.bytes, seconds
        );
        for err in &report.errors {
            eprintln!("{err}");
        }
    }
    Ok(())
}

fn print_pack_report(report: &PackReport, seconds: f64, json: bool) -> Result<()> {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "packed": report.packed,
                "bytes": report.bytes,
                "outputs": report.outputs,
                "fallbacks": report.fallbacks,
                "seconds": seconds,
                "errors": report.errors,
                "cancelled": report.cancelled,
            }))?
        );
    } else {
        println!(
            "Packed {} file(s), {} bytes in {:.3}s",
            report.packed, report.bytes, seconds
        );
        for fb in &report.fallbacks {
            eprintln!("Note: {fb}");
        }
        for err in &report.errors {
            eprintln!("{err}");
        }
    }
    Ok(())
}

/// Inspect `args` to check if a user invoked drag-and-drop paths directly.
pub fn parse_auto_paths(args: &[std::ffi::OsString]) -> Result<Vec<PathBuf>> {
    if args.is_empty() {
        bail!("no paths given");
    }
    let paths: Vec<PathBuf> = args.iter().map(PathBuf::from).collect();
    for p in &paths {
        ensure!(
            p.exists(),
            "unknown command or missing path: {}",
            p.display()
        );
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use crate::cli::{Action, Command};
    use clap::Parser;
    use veyveytool_formats::bnd::{Binder, BinderEntryFull, BinderKind, BinderMeta, write_full};
    use veyveytool_formats::dcx;

    #[test]
    fn cli_open_pack_and_drag_drop_auto_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let orig = write_full(&Binder {
            meta: BinderMeta {
                kind: BinderKind::Bnd3,
                version: "07D7R6".into(),
                raw_format: 0x74,
                big_endian: false,
                bit_big_endian: false,
                unicode: false,
                flag1: false,
                flag2: false,
                extended: 0,
                unk0f: 0,
                unk18: 0,
                data_alignment: 16,
            },
            entries: vec![BinderEntryFull {
                id: 10,
                name: "hello.txt".into(),
                flags: 0x02,
                data: b"world".to_vec(),
                uncompressed_size: Some(5),
            }],
        })
        .unwrap();
        let file = dir.path().join("demo.bnd.dcx");
        std::fs::write(&file, dcx::compress_dflt(&orig)).unwrap();

        // Drag-and-drop file onto CLI -> parses as Action::Auto and opens beside itself.
        let cmd = Command::try_parse_from(["unpack", file.to_str().unwrap()]).unwrap();
        assert!(matches!(cmd.action, Action::Auto(_)));
        crate::cli::run(cmd).unwrap();
        let folder = dir.path().join("demo-bnd-dcx");
        assert!(folder.join("hello.txt").is_file());

        // Drag-and-drop opened folder -> repacks beside itself with `.bak`.
        let cmd2 = Command::try_parse_from(["unpack", folder.to_str().unwrap()]).unwrap();
        assert!(matches!(cmd2.action, Action::Auto(_)));
        crate::cli::run(cmd2).unwrap();
        assert!(dir.path().join("demo.bnd.dcx.bak").is_file());
        assert_eq!(
            dcx::decompress(&std::fs::read(&file).unwrap()).unwrap(),
            orig
        );

        // Explicit `open` and `pack` subcommands with `-o`.
        let out = dir.path().join("explicit-out");
        let open_cmd = Command::try_parse_from([
            "unpack",
            "open",
            file.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
            "--only",
            "other",
        ])
        .unwrap();
        crate::cli::run(open_cmd).unwrap();
        assert!(out.join("demo-bnd-dcx/hello.txt").is_file());

        let repacked = dir.path().join("explicit-pack");
        let pack_cmd = Command::try_parse_from([
            "unpack",
            "pack",
            out.join("demo-bnd-dcx").to_str().unwrap(),
            "-o",
            repacked.to_str().unwrap(),
        ])
        .unwrap();
        crate::cli::run(pack_cmd).unwrap();
        assert_eq!(
            dcx::decompress(&std::fs::read(repacked.join("demo.bnd.dcx")).unwrap()).unwrap(),
            orig
        );
    }
}
