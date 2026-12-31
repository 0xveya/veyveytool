//! Lossless repacking of opened folders (`_veyvey-manifest.json`, Yabber and
//! WitchyBND XML manifests) and converted `.fmg.json` / `.param.csv` /
//! `.param.toml` files, with one-time `.bak` backups and atomic writes.
use crate::manifest::{
    BinderEntryJson, BinderMetaJson, DcxMeta, Manifest, Original, TpfEntryJson, digest,
    find_manifest, inside, read_manifest,
};
use crate::open::FmgJson;
use anyhow::{Context, Result, bail, ensure};
use rayon::prelude::*;
use serde::Serialize;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use veyveytool_formats::{bnd, dcx, fmg};
use veyveytool_params::paramdef::ParamDefSet;
use veyveytool_params::{Layout, encrypt_regulation, text as param_text};
use veyveytool_textures::{
    FloatStruct, Tpf, TpfTexture, dds_info, encode_for_tpf, encode_like, write_tpf,
};

/// Options controlling repacking behavior and safety checks.
#[derive(Clone, Debug)]
pub struct PackOptions {
    /// Destination directory (`None` = beside the input folder/file, like Yabber).
    pub output: Option<PathBuf>,
    /// Keep the existing target file as `<file>.bak` once before overwriting.
    pub backup: bool,
    /// Allow writing inside a detected FromSoftware game installation directory.
    pub allow_game_dir: bool,
    pub paramdefs: Option<Arc<ParamDefSet>>,
    pub jobs: usize,
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Default for PackOptions {
    fn default() -> Self {
        Self {
            output: None,
            backup: true,
            allow_game_dir: false,
            paramdefs: None,
            jobs: 0,
            cancel: None,
        }
    }
}

impl PackOptions {
    fn max_workers(&self) -> usize {
        match self.jobs {
            0 => std::thread::available_parallelism()
                .map_or(2, |n| n.get())
                .min(8),
            n => n,
        }
    }

    fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
    }
}

/// Summary of a repack run.
#[derive(Clone, Debug, Default, Serialize)]
pub struct PackReport {
    pub packed: usize,
    pub bytes: u64,
    pub outputs: Vec<PathBuf>,
    /// Files where KRAK/ZSTD compression fell back to `DCX_DFLT_10000_44_9`.
    pub fallbacks: Vec<String>,
    pub errors: Vec<String>,
    pub cancelled: bool,
}

const GAME_EXES: &[&str] = &[
    "darksoulsremastered.exe",
    "darksouls.exe",
    "darksoulsii.exe",
    "darksoulsiii.exe",
    "sekiro.exe",
    "eldenring.exe",
    "nightreign.exe",
    "armoredcore6.exe",
];

/// Returns `true` if `path` or any ancestor directory contains a FromSoftware game executable.
pub fn is_inside_game_dir(path: &Path) -> bool {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    for ancestor in abs.ancestors() {
        let Ok(entries) = fs::read_dir(ancestor) else {
            continue;
        };
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str()
                && GAME_EXES.iter().any(|exe| name.eq_ignore_ascii_case(exe))
            {
                return true;
            }
        }
    }
    false
}

static PACK_SEQ: AtomicU64 = AtomicU64::new(1);

fn write_target_safely(target: &Path, data: &[u8], options: &PackOptions) -> Result<u64> {
    if !options.allow_game_dir && is_inside_game_dir(target) {
        bail!(
            "refusing to write into game directory {} (pass --allow-game-dir or choose another output folder)",
            target.display()
        );
    }
    let parent = target.parent().context("target without parent directory")?;
    fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    ensure!(
        !target.is_symlink(),
        "refusing symlink {}",
        target.display()
    );
    if options.backup && target.exists() {
        let bak = target.with_added_extension("bak");
        if !bak.exists() {
            fs::copy(target, &bak).with_context(|| format!("backup to {}", bak.display()))?;
        }
    }
    let seq = PACK_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = target.with_added_extension(format!("{}.{seq}.partial", std::process::id()));
    let mut file = File::create_new(&tmp)?;
    let res = (|| -> Result<()> {
        file.write_all(data)?;
        drop(file);
        fs::rename(&tmp, target)?;
        Ok(())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res?;
    Ok(data.len() as u64)
}

/// Repack one manifest folder or converted `.fmg.json`/`.param.csv`/`.param.toml` file.
pub fn pack_path(input: &Path, options: &PackOptions) -> Result<PackReport> {
    if input.is_dir() {
        return pack_dir(input, options);
    }
    if input.is_file() {
        return pack_converted_file(input, options);
    }
    bail!("input path not found: {}", input.display())
}

/// Repack multiple folders or converted files in parallel.
pub fn pack_paths(
    inputs: &[PathBuf],
    options: &PackOptions,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<PackReport> {
    let total = inputs.len();
    if total == 0 {
        return Ok(PackReport::default());
    }
    let done = AtomicUsize::new(0);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(options.max_workers())
        .build()?;
    let parts: Vec<PackReport> = pool.install(|| {
        inputs
            .par_iter()
            .map(|p| {
                if options.cancelled() {
                    return PackReport {
                        cancelled: true,
                        ..Default::default()
                    };
                }
                let res = match pack_path(p, options) {
                    Ok(rep) => rep,
                    Err(e) => PackReport {
                        errors: vec![format!("{}: {e:#}", p.display())],
                        ..Default::default()
                    },
                };
                progress(done.fetch_add(1, Ordering::Relaxed) + 1, total);
                res
            })
            .collect()
    });
    let mut out = PackReport::default();
    for p in parts {
        out.packed += p.packed;
        out.bytes += p.bytes;
        out.outputs.extend(p.outputs);
        out.fallbacks.extend(p.fallbacks);
        out.errors.extend(p.errors);
        out.cancelled |= p.cancelled;
    }
    Ok(out)
}

fn target_dir_for(input: &Path, options: &PackOptions) -> PathBuf {
    match &options.output {
        Some(dir) => dir.clone(),
        None => input.parent().unwrap_or(Path::new(".")).to_path_buf(),
    }
}

/// Where a packed file goes: its name comes from the manifest, the folder from the player.
fn target_file(out_dir: &Path, name: &str) -> Result<PathBuf> {
    ensure!(
        !name.contains(['/', '\\']),
        "{name:?} leads out of the folder"
    );
    inside(out_dir, name)
}

/// The file an entry is packed from, and whether it's as it was in the game.
fn entry_file(dir: &Path, name: &str, original: Option<&Original>) -> Result<(PathBuf, bool)> {
    let path = inside(dir, name)?;
    if let Some(original) = original {
        let kept = inside(dir, &original.path)?;
        if kept.is_file() && (!path.is_file() || digest(&fs::read(&path)?) == original.converted) {
            return Ok((kept, true));
        }
    }
    Ok((path, false))
}

fn pack_dir(dir: &Path, options: &PackOptions) -> Result<PackReport> {
    let manifest = read_manifest(dir)?;
    let out_dir = target_dir_for(dir, options);
    let mut fallbacks = Vec::new();
    match manifest {
        Manifest::Binder {
            filename,
            bdt_filename,
            dcx: dcx_meta,
            meta,
            entries,
        } => {
            let binder = build_binder(dir, &meta, &entries, options, &mut fallbacks)?;
            if binder.meta.kind.is_split() {
                let (hdr_raw, body) = bnd::write_split_full(&binder)?;
                drop(binder);
                let hdr = maybe_compress(&hdr_raw, dcx_meta.as_ref(), &filename, &mut fallbacks)?;
                drop(hdr_raw);
                let hdr_target = target_file(&out_dir, &filename)?;
                let bdt_name = bdt_filename.context("split binder missing bdt_filename")?;
                let bdt_target = target_file(&out_dir, &bdt_name)?;
                let mut bytes = write_target_safely(&hdr_target, &hdr, options)?;
                bytes += write_target_safely(&bdt_target, &body, options)?;
                Ok(PackReport {
                    packed: 1,
                    bytes,
                    outputs: vec![hdr_target, bdt_target],
                    fallbacks,
                    ..Default::default()
                })
            } else {
                let raw = bnd::write_full(&binder)?;
                drop(binder);
                let packed = maybe_compress(&raw, dcx_meta.as_ref(), &filename, &mut fallbacks)?;
                drop(raw);
                let target = target_file(&out_dir, &filename)?;
                let bytes = write_target_safely(&target, &packed, options)?;
                Ok(PackReport {
                    packed: 1,
                    bytes,
                    outputs: vec![target],
                    fallbacks,
                    ..Default::default()
                })
            }
        }
        Manifest::Regulation {
            filename,
            layout,
            iv_hex,
            dcx: dcx_meta,
            meta,
            entries,
        } => {
            let layout = match layout.as_str() {
                "ds3" => Layout::Ds3,
                "er" => Layout::Er,
                other => bail!("unsupported regulation layout {other:?}"),
            };
            let iv = decode_iv(&iv_hex)?;
            let binder = build_binder(dir, &meta, &entries, options, &mut fallbacks)?;
            let raw = bnd::write_full(&binder)?;
            drop(binder);
            let compressed = maybe_compress(&raw, dcx_meta.as_ref(), &filename, &mut fallbacks)?;
            drop(raw);
            let encrypted = encrypt_regulation(&compressed, layout, iv)?;
            let target = target_file(&out_dir, &filename)?;
            let bytes = write_target_safely(&target, &encrypted, options)?;
            Ok(PackReport {
                packed: 1,
                bytes,
                outputs: vec![target],
                fallbacks,
                ..Default::default()
            })
        }
        Manifest::Tpf {
            filename,
            dcx: dcx_meta,
            platform,
            flag2,
            encoding,
            pre_data_pad,
            textures,
        } => {
            let raw = build_tpf_bytes(dir, platform, flag2, encoding, pre_data_pad, &textures)?;
            let packed = maybe_compress(&raw, dcx_meta.as_ref(), &filename, &mut fallbacks)?;
            let target = target_file(&out_dir, &filename)?;
            let bytes = write_target_safely(&target, &packed, options)?;
            Ok(PackReport {
                packed: 1,
                bytes,
                outputs: vec![target],
                fallbacks,
                ..Default::default()
            })
        }
        Manifest::Dcx {
            filename,
            dcx: dcx_meta,
            inner_filename,
        } => {
            let inner = inside(dir, &inner_filename)?;
            let inner = fs::read(&inner).with_context(|| format!("read {}", inner.display()))?;
            let packed = maybe_compress(&inner, Some(&dcx_meta), &filename, &mut fallbacks)?;
            let target = target_file(&out_dir, &filename)?;
            let bytes = write_target_safely(&target, &packed, options)?;
            Ok(PackReport {
                packed: 1,
                bytes,
                outputs: vec![target],
                fallbacks,
                ..Default::default()
            })
        }
    }
}

fn pack_dir_to_bytes(
    dir: &Path,
    options: &PackOptions,
    fallbacks: &mut Vec<String>,
) -> Result<Vec<u8>> {
    let manifest = read_manifest(dir)?;
    match manifest {
        Manifest::Binder {
            filename,
            dcx: dcx_meta,
            meta,
            entries,
            ..
        } => {
            let binder = build_binder(dir, &meta, &entries, options, fallbacks)?;
            let raw = bnd::write_full(&binder)?;
            drop(binder);
            maybe_compress(&raw, dcx_meta.as_ref(), &filename, fallbacks)
        }
        Manifest::Tpf {
            filename,
            dcx: dcx_meta,
            platform,
            flag2,
            encoding,
            pre_data_pad,
            textures,
        } => {
            let raw = build_tpf_bytes(dir, platform, flag2, encoding, pre_data_pad, &textures)?;
            maybe_compress(&raw, dcx_meta.as_ref(), &filename, fallbacks)
        }
        Manifest::Dcx {
            filename,
            dcx: dcx_meta,
            inner_filename,
        } => {
            let inner = fs::read(inside(dir, &inner_filename)?)?;
            maybe_compress(&inner, Some(&dcx_meta), &filename, fallbacks)
        }
        Manifest::Regulation { .. } => bail!("nested regulation repacking is not supported"),
    }
}

fn build_binder(
    dir: &Path,
    meta_json: &BinderMetaJson,
    entries_json: &[BinderEntryJson],
    options: &PackOptions,
    fallbacks: &mut Vec<String>,
) -> Result<bnd::Binder> {
    let meta = meta_json.to_meta()?;
    let load_one = |ej: &BinderEntryJson| -> Result<(bnd::BinderEntryFull, Vec<String>)> {
        let mut local_fb = Vec::new();
        let (path, kept) = entry_file(dir, &ej.disk_path, ej.original.as_ref())?;
        let raw_payload = if kept {
            fs::read(&path).map_err(Into::into)
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        {
            png_file_to_dds(&path, dir, ej.original.as_ref(), 2, 0).map(|(dds, _)| dds)
        } else {
            load_entry_payload(&path, options, &mut local_fb)
        };
        let raw_payload =
            raw_payload.with_context(|| format!("load binder entry {}", ej.disk_path))?;
        let uncompressed_size = raw_payload.len() as u64;
        let data = if let Some(inner_dcx) = &ej.inner_dcx {
            maybe_compress(&raw_payload, Some(inner_dcx), &ej.name, &mut local_fb)?
        } else {
            raw_payload
        };
        Ok((
            bnd::BinderEntryFull {
                id: ej.id,
                name: ej.name.clone(),
                flags: ej.flags,
                data,
                uncompressed_size: Some(uncompressed_size),
            },
            local_fb,
        ))
    };
    let built: Vec<Result<(bnd::BinderEntryFull, Vec<String>)>> = if entries_json.len() > 2 {
        entries_json.par_iter().map(load_one).collect()
    } else {
        entries_json.iter().map(load_one).collect()
    };
    let mut entries = Vec::with_capacity(entries_json.len());
    for item in built {
        let (entry, fb) = item?;
        entries.push(entry);
        fallbacks.extend(fb);
    }
    Ok(bnd::Binder { meta, entries })
}

fn load_entry_payload(
    path: &Path,
    options: &PackOptions,
    fallbacks: &mut Vec<String>,
) -> Result<Vec<u8>> {
    if path.is_dir() && find_manifest(path).is_some() {
        return pack_dir_to_bytes(path, options, fallbacks);
    }
    let lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if lower.ends_with(".fmg.json") {
        let (bytes, _) = pack_fmg_json_bytes(path, fallbacks)?;
        return Ok(bytes);
    }
    if lower.ends_with(".param.csv") || lower.ends_with(".param.toml") {
        return pack_param_text_bytes(path, options);
    }
    ensure!(
        !lower.ends_with(".esd.lua"),
        "an edited state machine can't be packed again"
    );
    fs::read(path).with_context(|| format!("read {}", path.display()))
}

fn build_tpf_bytes(
    dir: &Path,
    platform: u8,
    flag2: u8,
    encoding: u8,
    pre_data_pad: usize,
    textures_json: &[TpfEntryJson],
) -> Result<Vec<u8>> {
    let load_one = |tj: &TpfEntryJson| -> Result<TpfTexture> {
        let (path, _) = entry_file(dir, &tj.disk_path, tj.original.as_ref())?;
        let png = path.with_extension("png");
        let (data, format, mipmaps) = if path.is_file() && path != png {
            let dds = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
            let mips = match tj.mipmaps {
                Some(m) => m,
                None => dds_info(&dds).map_or(1, |i| i.mipmaps as u8),
            };
            (dds, tj.format, mips)
        } else {
            ensure!(png.is_file(), "texture file not found: {}", path.display());
            ensure!(
                tj.tex_type == 0,
                "can't replace a cube map or volume with {}",
                png.display()
            );
            let (dds, format) =
                png_file_to_dds(&png, dir, tj.original.as_ref(), encoding, tj.format)
                    .with_context(|| format!("encode {}", png.display()))?;
            // Some packs use zero even when the DDS has all its smaller sizes.
            let mips = if tj.mipmaps == Some(0) {
                0
            } else {
                dds_info(&dds)?.mipmaps as u8
            };
            (dds, format, mips)
        };
        Ok(TpfTexture {
            name: tj.name.clone(),
            format,
            tex_type: tj.tex_type,
            mipmaps,
            flags1: tj.flags1,
            float_struct: tj.float_struct.as_ref().map(FloatStruct::from),
            data,
        })
    };
    let built: Vec<Result<TpfTexture>> = if textures_json.len() > 1 {
        textures_json.par_iter().map(load_one).collect()
    } else {
        textures_json.iter().map(load_one).collect()
    };
    let textures: Vec<TpfTexture> = built.into_iter().collect::<Result<_>>()?;
    write_tpf(&Tpf {
        platform,
        flag2,
        encoding,
        pre_data_pad,
        textures,
    })
}

/// The DDS of a picture and the format byte to write in its TPF.
fn png_file_to_dds(
    path: &Path,
    dir: &Path,
    original: Option<&Original>,
    encoding: u8,
    format: u8,
) -> Result<(Vec<u8>, u8)> {
    let file = File::open(path).with_context(|| format!("open PNG {}", path.display()))?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info()?;
    let mut buf = vec![0u8; reader.output_buffer_size().context("PNG buffer size")?];
    let info = reader.next_frame(&mut buf)?;
    let raw = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => {
            buf.truncate(info.buffer_size());
            buf
        }
        png::ColorType::Rgb => raw
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect(),
        png::ColorType::Grayscale => raw.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => raw
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&[g, a]| [g, g, g, a])
            .collect(),
        other => bail!("unsupported PNG color type {other:?}"),
    };
    if let Some(original) = original {
        let path = inside(dir, &original.path)?;
        let dds =
            fs::read(&path).with_context(|| format!("read original DDS {}", path.display()))?;
        Ok((encode_like(&dds, info.width, info.height, &rgba)?, format))
    } else {
        encode_for_tpf(encoding, format, info.width, info.height, &rgba)
    }
}

fn pack_converted_file(path: &Path, options: &PackOptions) -> Result<PackReport> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .context("file has no name")?;
    let lower = name.to_ascii_lowercase();
    let out_dir = target_dir_for(path, options);
    let mut fallbacks = Vec::new();
    let (target_name, data) = if lower.ends_with(".fmg.json") {
        let (bytes, has_dcx) = pack_fmg_json_bytes(path, &mut fallbacks)?;
        let stem = &name[..name.len() - ".json".len()];
        let out_name = if has_dcx {
            format!("{stem}.dcx")
        } else {
            stem.to_owned()
        };
        (out_name, bytes)
    } else if lower.ends_with(".param.csv") {
        let bytes = pack_param_text_bytes(path, options)?;
        (name[..name.len() - ".csv".len()].to_owned(), bytes)
    } else if lower.ends_with(".param.toml") {
        let bytes = pack_param_text_bytes(path, options)?;
        (name[..name.len() - ".toml".len()].to_owned(), bytes)
    } else {
        bail!("cannot repack unsupported file {name}");
    };
    let target = out_dir.join(target_name);
    let bytes = write_target_safely(&target, &data, options)?;
    Ok(PackReport {
        packed: 1,
        bytes,
        outputs: vec![target],
        fallbacks,
        ..Default::default()
    })
}

fn pack_fmg_json_bytes(path: &Path, fallbacks: &mut Vec<String>) -> Result<(Vec<u8>, bool)> {
    let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let doc: FmgJson = serde_json::from_str(&text).context("parse FMG JSON")?;
    let parsed = fmg::Fmg {
        version: doc.version,
        big_endian: doc.big_endian,
        trailing_zeros: doc.trailing_zeros,
        entries: doc
            .entries
            .into_iter()
            .map(|e| fmg::FmgEntry {
                id: e.id,
                text: e.text,
            })
            .collect(),
    };
    let raw = parsed.write();
    let has_dcx = doc.dcx.is_some();
    let label = path.display().to_string();
    let data = maybe_compress(&raw, doc.dcx.as_ref(), &label, fallbacks)?;
    Ok((data, has_dcx))
}

fn pack_param_text_bytes(path: &Path, options: &PackOptions) -> Result<Vec<u8>> {
    let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let is_toml = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("toml"));
    let table_no_def = if is_toml {
        param_text::from_toml(&text, None)
    } else {
        param_text::from_csv(&text, None)
    };
    // Look up matching ParamDef using the parsed metadata so edited named fields take effect.
    let meta_hint = table_no_def.as_ref().ok().map(|t| t.meta.clone());
    let def = meta_hint.as_ref().and_then(|m| {
        options
            .paramdefs
            .as_deref()
            .and_then(|defs| defs.get(&m.param_type, m.row_size))
    });
    let table = match (def, table_no_def) {
        (Some(d), _) => {
            if is_toml {
                param_text::from_toml(&text, Some(d))?
            } else {
                param_text::from_csv(&text, Some(d))?
            }
        }
        (None, Ok(t)) => t,
        (None, Err(e)) => return Err(e),
    };
    table.write()
}

fn maybe_compress(
    raw: &[u8],
    meta: Option<&DcxMeta>,
    label: &str,
    fallbacks: &mut Vec<String>,
) -> Result<Vec<u8>> {
    let Some(m) = meta else {
        return Ok(raw.to_vec());
    };
    let hdr = m.to_header()?;
    let (packed, fell_back) = dcx::compress_for_game(raw, &hdr)?;
    if fell_back {
        fallbacks.push(format!("{label}: {} -> DCX_DFLT_10000_44_9", m.preset));
    }
    Ok(packed)
}

fn decode_iv(hex: &str) -> Result<[u8; 16]> {
    let bytes = hex.trim().as_bytes();
    ensure!(bytes.len() == 32, "regulation IV must be 32 hex chars");
    let mut iv = [0u8; 16];
    for (i, pair) in bytes.as_chunks::<2>().0.iter().enumerate() {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        iv[i] = (hi << 4) | lo;
    }
    Ok(iv)
}

fn hex_nibble(b: u8) -> Result<u8> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => bail!("invalid hex digit"),
    }
}
