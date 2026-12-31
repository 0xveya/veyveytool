//! Parallel, low-memory extraction and format conversion for binders, TPFs,
//! textures, scripts, FMGs, PARAMs and DCX files.
use crate::browse::detect_regulation_layout;
use crate::kind::{FileKind, classify_path, strip_dcx};
use crate::manifest::{
    BinderEntryJson, BinderMetaJson, DcxMeta, FloatStructJson, Manifest, NATIVE_MANIFEST,
    ORIGINALS, Original, TpfEntryJson, digest, sibling_bdt_name,
};
use anyhow::{Context, Result, bail, ensure};
use rayon::prelude::*;
use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use veyveytool_formats::{bnd, dcx, fmg};
use veyveytool_params::paramdef::ParamDefSet;
use veyveytool_params::table::ParamTable;
use veyveytool_params::{Layout, decrypt_regulation_raw, text as param_text};
use veyveytool_textures::{decode_dds, read_tpf_slices};

/// How textures (`.tpf` / `.dds`) are written on extraction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextureFormat {
    /// Keep original `.dds` bytes for lossless repacking.
    #[default]
    Dds,
    /// Decode full-resolution DDS textures to `.png`.
    Png,
}

/// How Lua/ESD scripts are written on extraction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScriptFormat {
    /// Keep compiled bytecode / raw bytes.
    #[default]
    Raw,
    /// Decompile Lua 5.0 chunks and ESD state machines to readable Lua.
    Lua,
}

/// How `.fmg` message files are written on extraction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextFormat {
    #[default]
    Raw,
    Json,
}

/// How `.param` tables are written on extraction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParamFormat {
    #[default]
    Raw,
    Csv,
    Toml,
}

/// Settings controlling how files and containers are opened.
#[derive(Clone, Debug)]
pub struct OpenOptions {
    pub textures: TextureFormat,
    pub scripts: ScriptFormat,
    pub text: TextFormat,
    pub params: ParamFormat,
    pub decompress_dcx: bool,
    pub recursive: bool,
    /// Restrict extraction to these kinds (empty = all kinds).
    pub only: Vec<FileKind>,
    /// Worker thread count (`0` = available cores, capped at 8).
    pub jobs: usize,
    pub replace: bool,
    pub paramdefs: Option<Arc<ParamDefSet>>,
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Default for OpenOptions {
    fn default() -> Self {
        Self {
            textures: TextureFormat::Dds,
            scripts: ScriptFormat::Raw,
            text: TextFormat::Raw,
            params: ParamFormat::Raw,
            decompress_dcx: true,
            recursive: true,
            only: Vec::new(),
            jobs: 0,
            replace: true,
            paramdefs: None,
            cancel: None,
        }
    }
}

impl OpenOptions {
    pub fn max_workers(&self) -> usize {
        match self.jobs {
            0 => std::thread::available_parallelism()
                .map_or(2, |n| n.get())
                .min(8),
            n => n,
        }
    }

    pub fn workers(&self, items: usize) -> usize {
        self.max_workers().min(items.max(1))
    }

    fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
    }

    fn matches_kind(&self, kind: FileKind) -> bool {
        self.only.is_empty() || self.only.contains(&kind)
    }
}

/// Summary of an open/extract run.
#[derive(Clone, Debug, Default, Serialize)]
pub struct OpenReport {
    pub opened: usize,
    pub written: usize,
    pub bytes: u64,
    pub outputs: Vec<PathBuf>,
    pub errors: Vec<String>,
    pub cancelled: bool,
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

#[derive(Serialize, Deserialize)]
pub(crate) struct FmgJson {
    pub version: u8,
    pub big_endian: bool,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub trailing_zeros: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dcx: Option<DcxMeta>,
    pub entries: Vec<FmgEntryJson>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct FmgEntryJson {
    pub id: i32,
    pub text: Option<String>,
}

/// Yabber-style folder name for an unpacked container (`c1000.chrbnd.dcx` -> `c1000-chrbnd-dcx`).
pub fn unpacked_folder_name(filename: &str) -> String {
    let base = filename.rsplit(['/', '\\']).next().unwrap_or(filename);
    let clean = base.replace('.', "-");
    if clean.is_empty() {
        "unpacked".to_owned()
    } else {
        clean
    }
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Create `dir` safely without traversing symlinks outside `root`.
pub(crate) fn ensure_dir_in(root: &Path, dir: &Path) -> Result<()> {
    let rel = dir
        .strip_prefix(root)
        .context("target directory escapes output root")?;
    let mut cur = root.to_path_buf();
    for comp in rel.components() {
        ensure!(
            matches!(comp, Component::Normal(_)),
            "unsafe output path component"
        );
        cur.push(comp);
        if !cur.try_exists()?
            && let Err(e) = fs::create_dir(&cur)
            && e.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(e.into());
        }
        ensure!(!cur.is_symlink(), "refusing symlink {}", cur.display());
    }
    Ok(())
}

/// Write `data` to `target` (verified inside `root`). When `target` does not
/// yet exist, uses `File::create_new` directly (one metadata op, refuses
/// symlinks); when replacing an existing file, writes atomically via a sibling
/// `.partial` file and `rename`.
pub(crate) fn write_atomic_in(
    root: &Path,
    target: &Path,
    data: &[u8],
    replace: bool,
) -> Result<u64> {
    let parent = target.parent().context("output without parent")?;
    ensure_dir_in(root, parent)?;
    write_in_ready_dir(target, data, replace)
}

/// Write `data` to `target` assuming its parent directory was already safely
/// created inside the output root.
fn write_in_ready_dir(target: &Path, data: &[u8], replace: bool) -> Result<u64> {
    match File::create_new(target) {
        Ok(mut file) => {
            if let Err(e) = file.write_all(data) {
                drop(file);
                let _ = fs::remove_file(target);
                return Err(e.into());
            }
            Ok(data.len() as u64)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if !replace {
                bail!("{} already exists", target.display());
            }
            ensure!(
                !target.is_symlink(),
                "refusing symlink {}",
                target.display()
            );
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let tmp = target.with_added_extension(format!("{}.{seq}.partial", std::process::id()));
            let mut file = File::create_new(&tmp)?;
            let write_res = (|| -> Result<()> {
                file.write_all(data)?;
                drop(file);
                fs::rename(&tmp, target)?;
                Ok(())
            })();
            if write_res.is_err() {
                let _ = fs::remove_file(&tmp);
            }
            write_res?;
            Ok(data.len() as u64)
        }
        Err(e) => Err(e.into()),
    }
}

/// Convert an internal FromSoftware path (e.g. `N:\FRPG\data\chr\c1000.flver`) into a safe relative path.
pub(crate) fn safe_binder_rel(raw: &str, fallback_id: i32, index: usize) -> PathBuf {
    let mut s = raw.trim();
    // Strip Windows drive prefix like `N:\` or `C:/`.
    if s.len() >= 2 && s.as_bytes()[1] == b':' && s.as_bytes()[0].is_ascii_alphabetic() {
        s = &s[2..];
    }
    let s = s.trim_start_matches(['\\', '/']);
    let replaced = s.replace('\\', "/");
    let mut out = PathBuf::new();
    for comp in Path::new(&replaced).components() {
        if let Component::Normal(part) = comp {
            out.push(writable(&part.to_string_lossy()));
        }
    }
    if out.as_os_str().is_empty() {
        out.push(format!("{fallback_id}_{index}.bin"));
    }
    out
}

/// A name that can be written on Windows and Linux.
fn writable(name: &str) -> String {
    let mut clean = name.replace(
        |c: char| c.is_control() || matches!(c, ':' | '<' | '>' | '"' | '|' | '?' | '*'),
        "_",
    );
    if clean.ends_with(['.', ' ']) {
        clean.push('_');
    }
    let stem = clean.split('.').next().unwrap_or_default();
    let device = ["con", "prn", "aux", "nul"]
        .iter()
        .any(|d| stem.eq_ignore_ascii_case(d))
        || (stem.len() == 4
            && stem.is_ascii()
            && (stem[..3].eq_ignore_ascii_case("com") || stem[..3].eq_ignore_ascii_case("lpt"))
            && stem.as_bytes()[3].is_ascii_digit());
    if device {
        clean.insert(0, '_');
    }
    clean
}

fn dedup_rel(used: &mut FxHashSet<String>, rel: PathBuf) -> PathBuf {
    let key = rel.to_string_lossy().to_ascii_lowercase();
    if used.insert(key) {
        return rel;
    }
    let parent = rel.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = rel
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file")
        .to_owned();
    let ext = rel.extension().and_then(|s| s.to_str()).map(str::to_owned);
    for n in 2..100_000 {
        let name = match &ext {
            Some(e) => format!("{stem}_{n}.{e}"),
            None => format!("{stem}_{n}"),
        };
        let cand = parent.join(name);
        if used.insert(cand.to_string_lossy().to_ascii_lowercase()) {
            return cand;
        }
    }
    rel
}

/// Encode RGBA8 pixels to PNG using `fdeflate` fast compression.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity((width as usize * height as usize).min(1 << 20));
    let mut enc = png::Encoder::new(&mut out, width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    enc.set_filter(png::Filter::Sub);
    let mut writer = enc.write_header()?;
    writer.write_image_data(rgba)?;
    writer.finish()?;
    Ok(out)
}

/// Open one file from disk into `output_dir`.
pub fn open_file(path: &Path, output_dir: &Path, options: &OpenOptions) -> Result<OpenReport> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .context("input has no file name")?;
    let data = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let bdt_path = find_sibling_bdt(path);
    let bdt = match &bdt_path {
        Some(p) => Some(fs::read(p).with_context(|| format!("read {}", p.display()))?),
        None => None,
    };
    let bdt_name = bdt_path
        .as_ref()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(str::to_owned);
    open_bytes_inner(name, &data, bdt.as_deref(), bdt_name, output_dir, options)
}

/// Open in-memory bytes (e.g. straight from a BHD5/BDT archive) into `output_dir`.
pub fn open_bytes(
    name: &str,
    data: &[u8],
    sibling_bdt: Option<&[u8]>,
    output_dir: &Path,
    options: &OpenOptions,
) -> Result<OpenReport> {
    let bdt_name = sibling_bdt.map(|_| sibling_bdt_name(name));
    open_bytes_inner(name, data, sibling_bdt, bdt_name, output_dir, options)
}

/// Open one or more files or directories in parallel. When `output_dir` is
/// `None`, each file is opened beside itself (Yabber drag-and-drop convention).
pub fn open_paths(
    inputs: &[PathBuf],
    output_dir: Option<&Path>,
    options: &OpenOptions,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<OpenReport> {
    let tasks = collect_input_files(inputs, output_dir, options)?;
    let total = tasks.len();
    if total == 0 {
        return Ok(OpenReport::default());
    }
    let done = AtomicUsize::new(0);
    // Keep all worker threads available even when `total == 1` so opening a
    // single large binder or TPF parallelizes its internal entries/textures.
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(options.max_workers())
        .build()?;
    let per_file: Vec<OpenReport> = pool.install(|| {
        tasks
            .into_par_iter()
            .map(|(src, dst_dir)| {
                if options.cancelled() {
                    return OpenReport {
                        cancelled: true,
                        ..Default::default()
                    };
                }
                let res = match open_file(&src, &dst_dir, options) {
                    Ok(rep) => rep,
                    Err(e) => OpenReport {
                        errors: vec![format!("{}: {e:#}", src.display())],
                        ..Default::default()
                    },
                };
                progress(done.fetch_add(1, Ordering::Relaxed) + 1, total);
                res
            })
            .collect()
    });

    let mut report = OpenReport::default();
    for r in per_file {
        report.opened += r.opened;
        report.written += r.written;
        report.bytes += r.bytes;
        report.outputs.extend(r.outputs);
        report.errors.extend(r.errors);
        report.cancelled |= r.cancelled;
    }
    Ok(report)
}

fn collect_input_files(
    inputs: &[PathBuf],
    output_dir: Option<&Path>,
    options: &OpenOptions,
) -> Result<Vec<(PathBuf, PathBuf)>> {
    let mut raw_files = Vec::new();
    for input in inputs {
        if input.is_file() {
            let dst = match output_dir {
                Some(out) => out.to_path_buf(),
                None => input.parent().unwrap_or(Path::new(".")).to_path_buf(),
            };
            raw_files.push((input.clone(), dst));
        } else if input.is_dir() {
            for entry in walkdir::WalkDir::new(input)
                .follow_links(false)
                .into_iter()
                .flatten()
            {
                if !entry.file_type().is_file() {
                    continue;
                }
                let p = entry.path();
                let rel_parent = p
                    .strip_prefix(input)
                    .ok()
                    .and_then(Path::parent)
                    .unwrap_or(Path::new(""));
                let dst = match output_dir {
                    Some(out) => out.join(rel_parent),
                    None => p.parent().unwrap_or(Path::new(".")).to_path_buf(),
                };
                raw_files.push((p.to_path_buf(), dst));
            }
        } else {
            bail!("input path not found: {}", input.display());
        }
    }
    // Skip `.bdt` siblings whose `.bhd` header is also in the batch.
    let paired_bdts: FxHashSet<PathBuf> = raw_files
        .iter()
        .filter_map(|(p, _)| find_sibling_bdt(p))
        .collect();
    let mut out = Vec::with_capacity(raw_files.len());
    for (src, dst) in raw_files {
        if paired_bdts.contains(&src) {
            continue;
        }
        let name = src.to_string_lossy();
        if !options.only.is_empty() && !options.matches_kind(classify_path(&name)) {
            continue;
        }
        out.push((src, dst));
    }
    Ok(out)
}

fn find_sibling_bdt(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    let lower = name.to_ascii_lowercase();
    if !lower.ends_with("bhd") && !lower.ends_with("bhd.dcx") {
        return None;
    }
    let candidate = path.with_file_name(sibling_bdt_name(name));
    if candidate.is_file() {
        return Some(candidate);
    }
    // Case-insensitive lookup for mixed-case game folders on Linux.
    let parent = path.parent()?;
    let wanted = sibling_bdt_name(name);
    fs::read_dir(parent).ok()?.flatten().find_map(|e| {
        e.file_name()
            .to_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(&wanted))
            .then(|| e.path())
    })
}

fn open_bytes_inner(
    name: &str,
    data: &[u8],
    sibling_bdt: Option<&[u8]>,
    bdt_name: Option<String>,
    output_dir: &Path,
    options: &OpenOptions,
) -> Result<OpenReport> {
    fs::create_dir_all(output_dir).with_context(|| format!("create {}", output_dir.display()))?;
    let root = output_dir.canonicalize()?;

    // 1. Encrypted regulation (`regulation.bin` / `Data0.bdt`)
    if let Some(layout) = detect_regulation_layout(name, data) {
        return open_regulation(name, data, layout, &root, options);
    }

    let dcx_hdr = dcx::inspect(data)?;
    let raw = dcx::decompress_cow(data)?;

    // 2. BND3 / BND4 / BHF3 / BHF4 (zero-copy borrowed slices)
    if raw.starts_with(b"BND3") || raw.starts_with(b"BND4") {
        let binder = bnd::read_slices(&raw)?;
        return open_binder(name, None, dcx_hdr, binder, None, &root, options);
    }
    if raw.starts_with(b"BHF3") || raw.starts_with(b"BHF4") {
        let body = sibling_bdt.context("split binder header requires its sibling .bdt file")?;
        let binder = bnd::read_split_slices(&raw, body)?;
        return open_binder(name, bdt_name, dcx_hdr, binder, None, &root, options);
    }

    // 3. TPF texture pack
    if raw.starts_with(b"TPF\0") {
        return open_tpf(name, dcx_hdr, &raw, &root, options);
    }

    // 4. Standalone DDS -> PNG or raw
    if raw.starts_with(b"DDS ") {
        return open_dds_leaf(name, &raw, &root, options);
    }

    // 5. Standalone FMG -> JSON or raw
    let plain_name = strip_dcx(name);
    let ext = plain_name
        .rsplit_once('.')
        .map_or("", |(_, e)| e)
        .to_ascii_lowercase();
    if ext == "fmg" && options.text == TextFormat::Json {
        return open_fmg_leaf(plain_name, dcx_hdr, &raw, &root, options);
    }

    // 6. Standalone PARAM -> CSV/TOML or raw
    if ext == "param" && options.params != ParamFormat::Raw {
        return open_param_leaf(plain_name, &raw, &root, options);
    }

    // 7. Standalone Lua 5.0 / ESD script
    if options.scripts == ScriptFormat::Lua {
        if is_lua(&raw) {
            return open_lua_leaf(plain_name, &raw, &root, options);
        }
        if is_esd(&raw) {
            return open_esd_leaf(plain_name, &raw, &root, options);
        }
    }

    // 8. Plain DCX container (non-binder, non-TPF)
    if let Some(hdr) = dcx_hdr
        && options.decompress_dcx
    {
        return open_dcx_leaf(name, hdr, &raw, &root, options);
    }

    // 9. Raw pass-through
    let target = root.join(safe_binder_rel(name, 0, 0));
    let bytes = write_atomic_in(&root, &target, data, options.replace)?;
    Ok(OpenReport {
        opened: 1,
        written: 1,
        bytes,
        outputs: vec![target],
        ..Default::default()
    })
}

fn open_regulation(
    name: &str,
    data: &[u8],
    layout: Layout,
    root: &Path,
    options: &OpenOptions,
) -> Result<OpenReport> {
    let iv = &data[..16];
    let mut iv_hex = String::with_capacity(32);
    for &b in iv {
        iv_hex.push_str(&format!("{b:02x}"));
    }
    let dec = decrypt_regulation_raw(data, layout)?;
    let inner_dcx = dcx::inspect(&dec)?;
    let raw = dcx::decompress_cow(&dec)?;
    let binder = bnd::read_slices(&raw)?;
    let reg = Some((layout, iv_hex));
    open_binder(name, None, inner_dcx, binder, reg, root, options)
}

fn open_binder(
    name: &str,
    bdt_name: Option<String>,
    dcx_hdr: Option<dcx::DcxHeader>,
    binder: bnd::BinderSlice<'_>,
    regulation: Option<(Layout, String)>,
    root: &Path,
    options: &OpenOptions,
) -> Result<OpenReport> {
    let folder = root.join(unpacked_folder_name(name));
    ensure_dir_in(root, &folder)?;
    let folder_canon = folder.canonicalize()?;

    let mut used = FxHashSet::default();
    let mut created_dirs = FxHashSet::default();
    let planned: Vec<(usize, bnd::BinderEntrySlice<'_>, PathBuf)> = binder
        .entries
        .into_iter()
        .enumerate()
        .map(|(i, e)| {
            let rel = dedup_rel(&mut used, safe_binder_rel(&e.name, e.id, i));
            (i, e, rel)
        })
        .collect();
    for (_, _, rel) in &planned {
        if let Some(parent) = rel.parent()
            && !parent.as_os_str().is_empty()
            && created_dirs.insert(parent.to_path_buf())
        {
            ensure_dir_in(&folder_canon, &folder_canon.join(parent))?;
        }
    }

    let total_entries = planned.len();
    let process_one =
        |(_i, entry, rel): (usize, bnd::BinderEntrySlice<'_>, PathBuf)| -> Result<(BinderEntryJson, OpenReport)> {
            if options.cancelled() {
                return Ok((
                    BinderEntryJson {
                        id: entry.id,
                        flags: entry.flags,
                        name: entry.name,
                        disk_path: rel.to_string_lossy().replace('\\', "/"),
                        inner_dcx: None,
                        original: None,
                    },
                    OpenReport {
                        cancelled: true,
                        ..Default::default()
                    },
                ));
            }
            let inner_dcx = if entry.flags & 1 != 0 && dcx::is_compressed(entry.data) {
                dcx::inspect(entry.data)?
            } else {
                None
            };
            let payload: std::borrow::Cow<'_, [u8]> = if inner_dcx.is_some() {
                std::borrow::Cow::Owned(dcx::decompress(entry.data)?)
            } else {
                std::borrow::Cow::Borrowed(entry.data)
            };
            let entry_file_name = rel
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("entry.bin");
            let kind = classify_path(entry_file_name);
            let parent_dir = folder_canon.join(rel.parent().unwrap_or(Path::new("")));
            let (disk_rel, original, sub_rep) = write_binder_entry(
                &folder_canon,
                &parent_dir,
                &rel,
                entry_file_name,
                &payload,
                kind,
                options,
            )?;
            Ok((
                BinderEntryJson {
                    id: entry.id,
                    flags: entry.flags,
                    name: entry.name,
                    disk_path: disk_rel.to_string_lossy().replace('\\', "/"),
                    inner_dcx: inner_dcx.as_ref().map(DcxMeta::from),
                    original,
                },
                sub_rep,
            ))
        };

    let results: Vec<Result<(BinderEntryJson, OpenReport)>> = if total_entries > 2 {
        planned.into_par_iter().map(process_one).collect()
    } else {
        planned.into_iter().map(process_one).collect()
    };

    let mut manifest_entries = Vec::with_capacity(total_entries);
    let mut report = OpenReport {
        opened: 1,
        outputs: vec![folder.clone()],
        ..Default::default()
    };
    for res in results {
        match res {
            Ok((me, sub)) => {
                manifest_entries.push(me);
                report.written += sub.written;
                report.bytes += sub.bytes;
                report.errors.extend(sub.errors);
                report.cancelled |= sub.cancelled;
            }
            Err(e) => report.errors.push(format!("{e:#}")),
        }
    }
    if report.cancelled || manifest_entries.len() < total_entries {
        // Packing a folder that lacks files would lose them in the game.
        remove_manifest(&folder_canon);
        return Ok(report);
    }

    let manifest = match regulation {
        Some((layout, iv_hex)) => Manifest::Regulation {
            filename: name.to_owned(),
            layout: match layout {
                Layout::Ds3 => "ds3".into(),
                Layout::Er => "er".into(),
                Layout::Ds1 => "ds1".into(),
            },
            iv_hex,
            dcx: dcx_hdr.as_ref().map(DcxMeta::from),
            meta: BinderMetaJson::from(&binder.meta),
            entries: manifest_entries,
        },
        None => Manifest::Binder {
            filename: name.to_owned(),
            bdt_filename: bdt_name,
            dcx: dcx_hdr.as_ref().map(DcxMeta::from),
            meta: BinderMetaJson::from(&binder.meta),
            entries: manifest_entries,
        },
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
    let m_bytes = write_atomic_in(
        &folder_canon,
        &folder_canon.join(NATIVE_MANIFEST),
        &manifest_bytes,
        true,
    )?;
    report.bytes += m_bytes;
    Ok(report)
}

fn remove_manifest(folder: &Path) {
    let _ = fs::remove_file(folder.join(NATIVE_MANIFEST));
}

/// Writes a converted file and keeps the one it was made from.
fn write_converted(
    folder: &Path,
    target: &Path,
    converted: &[u8],
    rel: &Path,
    raw: &[u8],
    replace: bool,
) -> Result<(Original, u64)> {
    let kept = Path::new(ORIGINALS).join(rel);
    let mut bytes = write_atomic_in(folder, &folder.join(target), converted, replace)?;
    bytes += write_atomic_in(folder, &folder.join(&kept), raw, replace)?;
    let original = Original {
        path: kept.to_string_lossy().replace('\\', "/"),
        converted: digest(converted),
    };
    Ok((original, bytes))
}

fn lua_text(raw: &[u8]) -> Result<String> {
    Ok(veyveytool_luadec::lua::read(raw)?.whole().text)
}

fn esd_text(raw: &[u8]) -> Result<String> {
    let esd = veyveytool_esd::parse(raw)?;
    Ok(veyveytool_statecode::Code::new(&esd).whole().text)
}

fn dds_to_png(name: &str, dds: &[u8]) -> Result<Vec<u8>> {
    let decoded = decode_dds(name, dds, u32::MAX)?;
    encode_png(decoded.width, decoded.height, &decoded.rgba)
}

fn is_lua(raw: &[u8]) -> bool {
    raw.starts_with(b"\x1bLua\x50")
}

fn is_esd(raw: &[u8]) -> bool {
    raw.starts_with(b"fSSL") || raw.starts_with(b"fsSL")
}

type Written = (PathBuf, Option<Original>, OpenReport);

fn write_binder_entry(
    folder_root: &Path,
    parent_dir: &Path,
    rel: &Path,
    entry_name: &str,
    payload: &[u8],
    kind: FileKind,
    options: &OpenOptions,
) -> Result<Written> {
    let mut errors = Vec::new();
    if options.recursive && options.matches_kind(kind) {
        match open_binder_entry(folder_root, parent_dir, rel, entry_name, payload, options) {
            Ok(Some(written)) => return Ok(written),
            Ok(None) => {}
            // Kept as it is, so that nothing is missing when it's packed again.
            Err(e) => errors.push(format!("{}: {e:#}", rel.display())),
        }
    }
    let target = folder_root.join(rel);
    let bytes = write_in_ready_dir(&target, payload, options.replace)?;
    Ok((
        rel.to_path_buf(),
        None,
        OpenReport {
            written: 1,
            bytes,
            errors,
            ..Default::default()
        },
    ))
}

/// Opens or converts a file of a binder. `None` if it's written as it is.
fn open_binder_entry(
    folder_root: &Path,
    parent_dir: &Path,
    rel: &Path,
    entry_name: &str,
    payload: &[u8],
    options: &OpenOptions,
) -> Result<Option<Written>> {
    let plain = strip_dcx(entry_name);
    let ext = plain
        .rsplit_once('.')
        .map_or("", |(_, e)| e)
        .to_ascii_lowercase();
    let peek = dcx::decompress_cow(payload)?;
    let folder = || {
        rel.parent()
            .unwrap_or(Path::new(""))
            .join(unpacked_folder_name(entry_name))
    };
    if peek.starts_with(b"BND3") || peek.starts_with(b"BND4") {
        let sub = open_bytes(entry_name, payload, None, parent_dir, options)?;
        return Ok(Some((folder(), None, sub)));
    }
    if peek.starts_with(b"TPF\0") {
        let dcx_hdr = dcx::inspect(payload)?;
        let sub = open_tpf(entry_name, dcx_hdr, &peek, parent_dir, options)?;
        return Ok(Some((folder(), None, sub)));
    }
    if ext == "fmg" && options.text == TextFormat::Json {
        let dcx_hdr = dcx::inspect(payload)?;
        let sub = open_fmg_leaf(plain, dcx_hdr, &peek, parent_dir, options)?;
        let out = rel.with_file_name(plain).with_added_extension("json");
        return Ok(Some((out, None, sub)));
    }
    if ext == "param" && options.params != ParamFormat::Raw {
        let sub = open_param_leaf(plain, &peek, parent_dir, options)?;
        let suffix = match options.params {
            ParamFormat::Csv => "csv",
            ParamFormat::Toml => "toml",
            ParamFormat::Raw => unreachable!(),
        };
        let out = rel.with_file_name(plain).with_added_extension(suffix);
        return Ok(Some((out, None, sub)));
    }
    let scripts = options.scripts == ScriptFormat::Lua;
    let (target, converted) = if peek.starts_with(b"DDS ") && options.textures == TextureFormat::Png
    {
        (
            rel.with_file_name(plain).with_extension("png"),
            dds_to_png(plain, &peek)?,
        )
    } else if scripts && is_lua(&peek) {
        (rel.with_file_name(plain), lua_text(&peek)?.into_bytes())
    } else if scripts && is_esd(&peek) {
        (
            rel.with_file_name(plain).with_added_extension("lua"),
            esd_text(&peek)?.into_bytes(),
        )
    } else {
        return Ok(None);
    };
    let (original, bytes) = write_converted(
        folder_root,
        &target,
        &converted,
        rel,
        payload,
        options.replace,
    )?;
    let report = OpenReport {
        opened: 1,
        written: 1,
        bytes,
        ..Default::default()
    };
    Ok(Some((target, Some(original), report)))
}

fn open_tpf(
    name: &str,
    dcx_hdr: Option<dcx::DcxHeader>,
    raw_tpf: &[u8],
    root: &Path,
    options: &OpenOptions,
) -> Result<OpenReport> {
    let tpf = read_tpf_slices(raw_tpf)?;
    let folder = root.join(unpacked_folder_name(name));
    fs::create_dir_all(&folder)?;
    let folder_canon = folder.canonicalize()?;

    let mut used = FxHashSet::default();
    let mut created_dirs = FxHashSet::default();
    let planned: Vec<(veyveytool_textures::TpfTextureSlice<'_>, PathBuf)> = tpf
        .textures
        .into_iter()
        .enumerate()
        .map(|(i, tex)| {
            let base = if tex.name.is_empty() {
                format!("tex_{i}")
            } else {
                tex.name.clone()
            };
            let file_name = match options.textures {
                TextureFormat::Dds => {
                    if base.to_ascii_lowercase().ends_with(".dds") {
                        base
                    } else {
                        format!("{base}.dds")
                    }
                }
                TextureFormat::Png => {
                    let stem = base
                        .strip_suffix(".dds")
                        .or_else(|| base.strip_suffix(".DDS"))
                        .unwrap_or(&base);
                    format!("{stem}.png")
                }
            };
            let rel = dedup_rel(&mut used, safe_binder_rel(&file_name, i as i32, i));
            (tex, rel)
        })
        .collect();
    for (_, rel) in &planned {
        if let Some(parent) = rel.parent()
            && !parent.as_os_str().is_empty()
            && created_dirs.insert(parent.to_path_buf())
        {
            ensure_dir_in(&folder_canon, &folder_canon.join(parent))?;
        }
    }

    let count = planned.len();
    let extract_tex = |(tex, rel): (veyveytool_textures::TpfTextureSlice<'_>, PathBuf)| -> Result<(TpfEntryJson, u64, Option<String>)> {
        let raw = |rel: &Path| write_in_ready_dir(&folder_canon.join(rel), tex.data, options.replace);
        let (rel, original, written, error) = match options.textures {
            TextureFormat::Dds => {
                let written = raw(&rel)?;
                (rel, None, written, None)
            }
            TextureFormat::Png => match dds_to_png(&tex.name, tex.data) {
                Ok(png) => {
                    let dds = rel.with_extension("dds");
                    let (original, written) = write_converted(
                        &folder_canon,
                        &rel,
                        &png,
                        &dds,
                        tex.data,
                        options.replace,
                    )?;
                    (rel, Some(original), written, None)
                }
                Err(e) => {
                    let error = format!("{}: {e:#}", rel.display());
                    let dds = rel.with_extension("dds");
                    let written = raw(&dds)?;
                    (dds, None, written, Some(error))
                }
            },
        };
        Ok((
            TpfEntryJson {
                name: tex.name,
                disk_path: rel.to_string_lossy().replace('\\', "/"),
                format: tex.format,
                tex_type: tex.tex_type,
                mipmaps: Some(tex.mipmaps),
                flags1: tex.flags1,
                float_struct: tex.float_struct.as_ref().map(FloatStructJson::from),
                original,
            },
            written,
            error,
        ))
    };

    let results: Vec<Result<(TpfEntryJson, u64, Option<String>)>> = if count > 1 {
        planned.into_par_iter().map(extract_tex).collect()
    } else {
        planned.into_iter().map(extract_tex).collect()
    };

    let mut manifest_textures = Vec::with_capacity(count);
    let mut report = OpenReport {
        opened: 1,
        outputs: vec![folder],
        ..Default::default()
    };
    for res in results {
        match res {
            Ok((entry, n, error)) => {
                manifest_textures.push(entry);
                report.errors.extend(error);
                report.written += 1;
                report.bytes += n;
            }
            Err(e) => report.errors.push(format!("{e:#}")),
        }
    }
    if manifest_textures.len() < count {
        remove_manifest(&folder_canon);
        return Ok(report);
    }

    let manifest = Manifest::Tpf {
        filename: name.to_owned(),
        dcx: dcx_hdr.as_ref().map(DcxMeta::from),
        platform: tpf.platform,
        flag2: tpf.flag2,
        encoding: tpf.encoding,
        pre_data_pad: tpf.pre_data_pad,
        textures: manifest_textures,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
    report.bytes += write_atomic_in(
        &folder_canon,
        &folder_canon.join(NATIVE_MANIFEST),
        &manifest_bytes,
        true,
    )?;
    Ok(report)
}

fn open_dds_leaf(name: &str, dds: &[u8], root: &Path, options: &OpenOptions) -> Result<OpenReport> {
    fs::create_dir_all(root)?;
    let root = root.canonicalize()?;
    let rel = safe_binder_rel(strip_dcx(name), 0, 0);
    let (target, data) = if options.textures == TextureFormat::Png {
        (root.join(rel.with_extension("png")), dds_to_png(name, dds)?)
    } else {
        (root.join(rel), dds.to_vec())
    };
    let bytes = write_atomic_in(&root, &target, &data, options.replace)?;
    Ok(OpenReport {
        opened: 1,
        written: 1,
        bytes,
        outputs: vec![target],
        ..Default::default()
    })
}

fn open_fmg_leaf(
    name: &str,
    dcx_hdr: Option<dcx::DcxHeader>,
    raw: &[u8],
    root: &Path,
    options: &OpenOptions,
) -> Result<OpenReport> {
    fs::create_dir_all(root)?;
    let root = root.canonicalize()?;
    let parsed = fmg::Fmg::parse(raw)?;
    let doc = FmgJson {
        version: parsed.version,
        big_endian: parsed.big_endian,
        trailing_zeros: parsed.trailing_zeros,
        dcx: dcx_hdr.as_ref().map(DcxMeta::from),
        entries: parsed
            .entries
            .into_iter()
            .map(|e| FmgEntryJson {
                id: e.id,
                text: e.text,
            })
            .collect(),
    };
    let json = serde_json::to_vec_pretty(&doc)?;
    let rel = safe_binder_rel(name, 0, 0).with_added_extension("json");
    let target = root.join(rel);
    let bytes = write_atomic_in(&root, &target, &json, options.replace)?;
    Ok(OpenReport {
        opened: 1,
        written: 1,
        bytes,
        outputs: vec![target],
        ..Default::default()
    })
}

fn open_param_leaf(
    name: &str,
    raw: &[u8],
    root: &Path,
    options: &OpenOptions,
) -> Result<OpenReport> {
    fs::create_dir_all(root)?;
    let root = root.canonicalize()?;
    let table = ParamTable::parse(raw)?;
    let def = options
        .paramdefs
        .as_deref()
        .and_then(|defs| defs.get(&table.meta.param_type, table.meta.row_size));
    let (ext, text) = match options.params {
        ParamFormat::Csv => ("csv", param_text::to_csv(&table, def)?),
        ParamFormat::Toml => ("toml", param_text::to_toml(&table, def)?),
        ParamFormat::Raw => unreachable!(),
    };
    let rel = safe_binder_rel(name, 0, 0).with_added_extension(ext);
    let target = root.join(rel);
    let bytes = write_atomic_in(&root, &target, text.as_bytes(), options.replace)?;
    Ok(OpenReport {
        opened: 1,
        written: 1,
        bytes,
        outputs: vec![target],
        ..Default::default()
    })
}

fn open_lua_leaf(name: &str, raw: &[u8], root: &Path, options: &OpenOptions) -> Result<OpenReport> {
    fs::create_dir_all(root)?;
    let root = root.canonicalize()?;
    let text = lua_text(raw)?;
    let rel = safe_binder_rel(name, 0, 0);
    let target = root.join(rel);
    let bytes = write_atomic_in(&root, &target, text.as_bytes(), options.replace)?;
    Ok(OpenReport {
        opened: 1,
        written: 1,
        bytes,
        outputs: vec![target],
        ..Default::default()
    })
}

fn open_esd_leaf(name: &str, raw: &[u8], root: &Path, options: &OpenOptions) -> Result<OpenReport> {
    fs::create_dir_all(root)?;
    let root = root.canonicalize()?;
    let text = esd_text(raw)?;
    let rel = safe_binder_rel(name, 0, 0).with_added_extension("lua");
    let target = root.join(rel);
    let bytes = write_atomic_in(&root, &target, text.as_bytes(), options.replace)?;
    Ok(OpenReport {
        opened: 1,
        written: 1,
        bytes,
        outputs: vec![target],
        ..Default::default()
    })
}

fn open_dcx_leaf(
    name: &str,
    hdr: dcx::DcxHeader,
    raw: &[u8],
    root: &Path,
    options: &OpenOptions,
) -> Result<OpenReport> {
    let folder = root.join(unpacked_folder_name(name));
    ensure_dir_in(root, &folder)?;
    let folder_canon = folder.canonicalize()?;
    let inner = safe_binder_rel(strip_dcx(name), 0, 0);
    let target = folder_canon.join(&inner);
    let mut bytes = write_atomic_in(&folder_canon, &target, raw, options.replace)?;
    let manifest = Manifest::Dcx {
        filename: name.to_owned(),
        dcx: DcxMeta::from(&hdr),
        inner_filename: inner.to_string_lossy().replace('\\', "/"),
    };
    let m_bytes = serde_json::to_vec_pretty(&manifest)?;
    bytes += write_atomic_in(
        &folder_canon,
        &folder_canon.join(NATIVE_MANIFEST),
        &m_bytes,
        true,
    )?;
    Ok(OpenReport {
        opened: 1,
        written: 1,
        bytes,
        outputs: vec![folder],
        ..Default::default()
    })
}
