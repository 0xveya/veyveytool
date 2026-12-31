//! Exhaustive byte-identity and format-coverage verification against locally
//! installed FromSoftware games (DSR, DS2 SotFS, DS3, Elden Ring).
//!
//! Run manually on a machine with Steam installs:
//! `cargo test -p veyveytool-unpacker --test real_games -- --ignored --nocapture`
#![cfg(all(feature = "cli", feature = "oodle", feature = "zstd"))]

use rayon::prelude::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use veyveytool_formats::{bnd, dcx, fmg};
use veyveytool_repack::{
    OpenOptions, PackOptions, ParamDefSet, ParamFormat, ScriptFormat, TextFormat, TextureFormat,
    inspect_capabilities, open_bytes, pack_path,
};
use veyveytool_unpacker::{GameFiles, KeySource};

fn steam_common() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("STEAM_COMMON") {
        let pb = PathBuf::from(p);
        if pb.is_dir() {
            return Some(pb);
        }
    }
    let home = std::env::var_os("HOME")?;
    let p = PathBuf::from(home).join(".local/share/Steam/steamapps/common");
    p.is_dir().then_some(p)
}

fn first_diff(a: &[u8], b: &[u8]) -> Option<String> {
    if a == b {
        return None;
    }
    let min = a.len().min(b.len());
    let pos = a
        .iter()
        .zip(b.iter())
        .position(|(x, y)| x != y)
        .unwrap_or(min);
    let end_a = (pos + 16).min(a.len());
    let end_b = (pos + 16).min(b.len());
    Some(format!(
        "len {} vs {}, first diff @ {pos:#x} ({pos}): orig={:02x?} repacked={:02x?}",
        a.len(),
        b.len(),
        &a[pos..end_a],
        &b[pos..end_b]
    ))
}

#[derive(Default)]
struct Tally {
    ok: usize,
    diffs: Vec<(String, String)>,
    errors: Vec<(String, String)>,
}

impl Tally {
    fn record(&mut self, label: &str, orig: &[u8], repacked: &[u8]) {
        if let Some(d) = first_diff(orig, repacked) {
            self.diffs.push((label.to_owned(), d));
        } else {
            self.ok += 1;
        }
    }

    fn report(&self, title: &str) {
        println!(
            "  [{title}] ok={} diffs={} errors={}",
            self.ok,
            self.diffs.len(),
            self.errors.len()
        );
        for (k, v) in self.diffs.iter().take(12) {
            println!("    DIFF  {k}: {v}");
        }
        for (k, v) in self.errors.iter().take(12) {
            println!("    ERROR {k}: {v}");
        }
    }
}

struct RoundTrip {
    out0: Vec<u8>,
    fallbacks: Vec<String>,
}

fn round_trip_via_repack(
    name: &str,
    data: &[u8],
    bdt: Option<&[u8]>,
    open_opts: &OpenOptions,
    paramdefs: Option<Arc<ParamDefSet>>,
) -> anyhow::Result<RoundTrip> {
    let tmp = tempfile::tempdir()?;
    let open_dir = tmp.path().join("open");
    let pack_dir = tmp.path().join("pack");
    let orep = open_bytes(name, data, bdt, &open_dir, open_opts)?;
    anyhow::ensure!(orep.errors.is_empty(), "open errors: {:?}", orep.errors);
    anyhow::ensure!(!orep.outputs.is_empty(), "no open outputs");
    let popts = PackOptions {
        output: Some(pack_dir),
        backup: false,
        allow_game_dir: false,
        paramdefs,
        jobs: 1,
        cancel: None,
    };
    let prep = pack_path(&orep.outputs[0], &popts)?;
    anyhow::ensure!(prep.errors.is_empty(), "pack errors: {:?}", prep.errors);
    let out0 = std::fs::read(&prep.outputs[0])?;
    Ok(RoundTrip {
        out0,
        fallbacks: prep.fallbacks,
    })
}

#[allow(clippy::too_many_lines)]
fn verify_game_install(label: &str, dir: &Path, max_per_kind: usize) {
    if !dir.is_dir() {
        println!("=== {label}: not installed at {} ===", dir.display());
        return;
    }
    println!("\n=== Verifying {label} ({}) ===", dir.display());
    let files = GameFiles::open(dir, &KeySource::default()).expect("open GameFiles");
    let entries = files.list("");
    println!(
        "  total entries={} loose={} archives={}",
        entries.len(),
        files.is_loose(),
        files.archives.len()
    );

    let mut pdefs = ParamDefSet::default();
    let dsr_pdef = dir.join("paramdef/paramdef.paramdefbnd.dcx");
    if dsr_pdef.is_file() {
        let n = pdefs.load_path(&dsr_pdef).unwrap_or(0);
        println!("  loaded {n} binary paramdefs from {}", dsr_pdef.display());
    }
    let paramdefs = (!pdefs.is_empty()).then(|| Arc::new(pdefs));

    let bnd_tally = Mutex::new(Tally::default());
    let bxf_tally = Mutex::new(Tally::default());
    let tpf_tally = Mutex::new(Tally::default());
    let fmg_tally = Mutex::new(Tally::default());
    let param_csv_tally = Mutex::new(Tally::default());
    let param_toml_tally = Mutex::new(Tally::default());
    let dcx_presets: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());
    let script_kinds: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());

    let mut bnd_paths = Vec::new();
    let mut bxf_paths = Vec::new();
    let mut tpf_paths = Vec::new();
    let mut msg_paths = Vec::new();
    let mut loose_fmg_paths = Vec::new();
    let mut param_paths = Vec::new();
    let mut loose_param_paths = Vec::new();
    let mut script_paths = Vec::new();
    let mut loose_esd_paths = Vec::new();

    for e in &entries {
        let lower = e.to_ascii_lowercase();
        let plain = lower.strip_suffix(".dcx").unwrap_or(&lower);
        if plain.ends_with("bhd") && !lower.ends_with(".bhd") {
            bxf_paths.push(e.clone());
        } else if plain.ends_with(".tpf") {
            tpf_paths.push(e.clone());
        } else if plain.ends_with(".msgbnd") {
            msg_paths.push(e.clone());
        } else if plain.ends_with(".fmg") {
            loose_fmg_paths.push(e.clone());
        } else if plain.ends_with(".parambnd") {
            param_paths.push(e.clone());
        } else if plain.ends_with(".param") {
            loose_param_paths.push(e.clone());
        } else if plain.ends_with(".esd") {
            loose_esd_paths.push(e.clone());
        } else if plain.ends_with(".luabnd")
            || plain.ends_with(".talkesdbnd")
            || plain.ends_with(".esdbnd")
        {
            script_paths.push(e.clone());
        } else if plain.ends_with("bnd") {
            bnd_paths.push(e.clone());
        }
    }

    let cap = |mut v: Vec<String>| -> Vec<String> {
        if max_per_kind > 0 && v.len() > max_per_kind {
            v.truncate(max_per_kind);
        }
        v
    };
    let bnd_paths = cap(bnd_paths);
    let bxf_paths = cap(bxf_paths);
    let tpf_paths = cap(tpf_paths);

    println!(
        "  testing bnd={} bxf={} tpf={} msgbnd={} loose_fmg={} parambnd={} loose_param={} scripts={} loose_esd={}",
        bnd_paths.len(),
        bxf_paths.len(),
        tpf_paths.len(),
        msg_paths.len(),
        loose_fmg_paths.len(),
        param_paths.len(),
        loose_param_paths.len(),
        script_paths.len(),
        loose_esd_paths.len()
    );

    let tpf_opts = OpenOptions {
        textures: TextureFormat::Dds,
        recursive: false,
        jobs: 1,
        ..Default::default()
    };

    // 1. BND3/BND4 whole-game byte-identical round-trip + DCX header inventory
    bnd_paths.par_iter().for_each(|path| {
        let Ok(data) = files.read(path) else { return };
        if let Ok(Some(hdr)) = dcx::inspect(&data) {
            *dcx_presets
                .lock()
                .unwrap()
                .entry(hdr.preset_name())
                .or_insert(0) += 1;
        }
        let Ok(raw) = dcx::decompress(&data) else {
            return;
        };
        if raw.starts_with(b"BND3") || raw.starts_with(b"BND4") {
            match bnd::read_full(&raw).and_then(|b| bnd::write_full(&b)) {
                Ok(repacked) => bnd_tally.lock().unwrap().record(path, &raw, &repacked),
                Err(e) => bnd_tally
                    .lock()
                    .unwrap()
                    .errors
                    .push((path.clone(), format!("{e:#}"))),
            }
            if let Ok(b) = bnd::read_full(&raw) {
                for ent in &b.entries {
                    let e_raw = dcx::decompress_cow(&ent.data)
                        .unwrap_or(std::borrow::Cow::Borrowed(&ent.data));
                    if e_raw.starts_with(b"TPF\0") {
                        let name = ent.name.rsplit(['\\', '/']).next().unwrap_or("tex.tpf");
                        match round_trip_via_repack(name, &e_raw, None, &tpf_opts, None) {
                            Ok(rt) => tpf_tally.lock().unwrap().record(
                                &format!("{path}::{}", ent.name),
                                &e_raw,
                                &rt.out0,
                            ),
                            Err(e) => tpf_tally
                                .lock()
                                .unwrap()
                                .errors
                                .push((format!("{path}::{}", ent.name), format!("{e:#}"))),
                        }
                    }
                    let elow = ent.name.to_ascii_lowercase();
                    if elow.ends_with(".hks") || elow.ends_with(".lua") || elow.ends_with(".luac") {
                        let tag = classify_script_bytes(&elow, &e_raw);
                        *script_kinds.lock().unwrap().entry(tag).or_insert(0) += 1;
                    }
                }
            }
        }
    });

    // 2. BXF3/BXF4 split binders
    bxf_paths.par_iter().for_each(|path| {
        let bdt_path = if path.to_ascii_lowercase().ends_with("bhd") {
            format!("{}bdt", &path[..path.len() - 3])
        } else if path.to_ascii_lowercase().ends_with("bhd.dcx") {
            format!("{}bdt.dcx", &path[..path.len() - 7])
        } else {
            return;
        };
        let (Ok(hdr_data), Ok(bdt_data)) = (files.read(path), files.read(&bdt_path)) else {
            return;
        };
        let Ok(hdr_raw) = dcx::decompress(&hdr_data) else {
            return;
        };
        if !hdr_raw.starts_with(b"BHF3") && !hdr_raw.starts_with(b"BHF4") {
            return;
        }
        match bnd::read_split_full(&hdr_raw, &bdt_data).and_then(|b| bnd::write_split_full(&b)) {
            Ok((rep_hdr, rep_bdt)) => {
                let mut t = bxf_tally.lock().unwrap();
                if let Some(d) = first_diff(&hdr_raw, &rep_hdr) {
                    t.diffs.push((format!("{path} [hdr]"), d));
                } else if let Some(d) = first_diff(&bdt_data, &rep_bdt) {
                    t.diffs.push((format!("{path} [bdt]"), d));
                } else {
                    t.ok += 1;
                }
            }
            Err(e) => bxf_tally
                .lock()
                .unwrap()
                .errors
                .push((path.clone(), format!("{e:#}"))),
        }
    });

    // 3. Standalone TPFs
    tpf_paths.par_iter().for_each(|path| {
        let Ok(data) = files.read(path) else { return };
        if let Ok(Some(hdr)) = dcx::inspect(&data) {
            *dcx_presets
                .lock()
                .unwrap()
                .entry(hdr.preset_name())
                .or_insert(0) += 1;
        }
        let Ok(raw) = dcx::decompress(&data) else {
            return;
        };
        if !raw.starts_with(b"TPF\0") {
            return;
        }
        let name = path.rsplit('/').next().unwrap_or("tex.tpf");
        match round_trip_via_repack(name, &raw, None, &tpf_opts, None) {
            Ok(rt) => tpf_tally.lock().unwrap().record(path, &raw, &rt.out0),
            Err(e) => tpf_tally
                .lock()
                .unwrap()
                .errors
                .push((path.clone(), format!("{e:#}"))),
        }
    });

    // 4. FMGs inside all msgbnds (both raw Fmg::parse/write and JSON round-trip)
    let fmg_opts = OpenOptions {
        text: TextFormat::Json,
        recursive: false,
        jobs: 1,
        ..Default::default()
    };
    msg_paths.par_iter().for_each(|path| {
        let Ok(data) = files.read(path) else { return };
        let Ok(raw) = dcx::decompress(&data) else {
            return;
        };
        let Ok(b) = bnd::read_full(&raw) else { return };
        if let Ok(rep) = bnd::write_full(&b) {
            bnd_tally.lock().unwrap().record(path, &raw, &rep);
        }
        for ent in &b.entries {
            if !ent.name.to_ascii_lowercase().ends_with(".fmg") {
                continue;
            }
            let e_raw =
                dcx::decompress_cow(&ent.data).unwrap_or(std::borrow::Cow::Borrowed(&ent.data));
            let name = ent.name.rsplit(['\\', '/']).next().unwrap_or("msg.fmg");
            match fmg::Fmg::parse(&e_raw) {
                Ok(parsed) => {
                    let rep = parsed.write();
                    fmg_tally.lock().unwrap().record(
                        &format!("{path}::{}", ent.name),
                        &e_raw,
                        &rep,
                    );
                }
                Err(e) => fmg_tally
                    .lock()
                    .unwrap()
                    .errors
                    .push((format!("{path}::{}", ent.name), format!("{e:#}"))),
            }
            // Spot-check JSON round-trip on first entry of each msgbnd
            if ent.id == b.entries[0].id
                && let Ok(rt) = round_trip_via_repack(name, &e_raw, None, &fmg_opts, None)
                && let Some(d) = first_diff(&e_raw, &rt.out0)
            {
                fmg_tally
                    .lock()
                    .unwrap()
                    .diffs
                    .push((format!("{path}::{} [json]", ent.name), d));
            }
        }
    });

    // Loose FMGs (e.g. DS2 SotFS `/menu/text/.../*.fmg`)
    loose_fmg_paths.par_iter().for_each(|path| {
        let Ok(data) = files.read(path) else { return };
        let Ok(raw) = dcx::decompress(&data) else {
            return;
        };
        match fmg::Fmg::parse(&raw) {
            Ok(parsed) => {
                let rep = parsed.write();
                fmg_tally.lock().unwrap().record(path, &raw, &rep);
            }
            Err(e) => fmg_tally
                .lock()
                .unwrap()
                .errors
                .push((path.clone(), format!("{e:#}"))),
        }
    });

    // 5. PARAMs inside parambnds + loose PARAMs (DS2) + regulations
    let csv_opts = OpenOptions {
        params: ParamFormat::Csv,
        recursive: false,
        paramdefs: paramdefs.clone(),
        jobs: 1,
        ..Default::default()
    };
    let toml_opts = OpenOptions {
        params: ParamFormat::Toml,
        recursive: false,
        paramdefs: paramdefs.clone(),
        jobs: 1,
        ..Default::default()
    };
    loose_param_paths.par_iter().for_each(|path| {
        let Ok(data) = files.read(path) else { return };
        let Ok(raw) = dcx::decompress(&data) else {
            return;
        };
        let name = path.rsplit('/').next().unwrap_or("p.param");
        match round_trip_via_repack(name, &raw, None, &csv_opts, paramdefs.clone()) {
            Ok(rt) => param_csv_tally.lock().unwrap().record(path, &raw, &rt.out0),
            Err(e) => param_csv_tally
                .lock()
                .unwrap()
                .errors
                .push((path.clone(), format!("{e:#}"))),
        }
        match round_trip_via_repack(name, &raw, None, &toml_opts, paramdefs.clone()) {
            Ok(rt) => param_toml_tally
                .lock()
                .unwrap()
                .record(path, &raw, &rt.out0),
            Err(e) => param_toml_tally
                .lock()
                .unwrap()
                .errors
                .push((path.clone(), format!("{e:#}"))),
        }
    });
    for path in &param_paths {
        let Ok(data) = files.read(path) else { continue };
        let Ok(raw) = dcx::decompress(&data) else {
            continue;
        };
        let Ok(b) = bnd::read_full(&raw) else {
            continue;
        };
        if let Ok(rep) = bnd::write_full(&b) {
            bnd_tally.lock().unwrap().record(path, &raw, &rep);
        }
        verify_param_entries(
            path,
            &b.entries,
            &csv_opts,
            &toml_opts,
            &paramdefs,
            &param_csv_tally,
            &param_toml_tally,
        );
    }

    // Encrypted regulations (`regulation.bin` for ER, `Data0.bdt` for DS3 only!)
    let reg_candidates: &[&str] = match label {
        "Elden Ring" => &["regulation.bin"],
        "DS3" => &["Data0.bdt"],
        _ => &[],
    };
    for &fname in reg_candidates {
        let reg_path = dir.join(fname);
        if reg_path.is_file() {
            let data = std::fs::read(&reg_path).unwrap();
            let reg_opts = OpenOptions {
                params: ParamFormat::Csv,
                recursive: true,
                paramdefs: paramdefs.clone(),
                jobs: 4,
                ..Default::default()
            };
            match round_trip_via_repack(fname, &data, None, &reg_opts, paramdefs.clone()) {
                Ok(RoundTrip {
                    out0: repacked,
                    fallbacks,
                }) => {
                    println!(
                        "  regulation {fname}: orig={} repacked={} fallbacks={:?}",
                        data.len(),
                        repacked.len(),
                        fallbacks
                    );
                    let t1 = tempfile::tempdir().unwrap();
                    let t2 = tempfile::tempdir().unwrap();
                    let raw_opts = OpenOptions {
                        params: ParamFormat::Raw,
                        recursive: false,
                        jobs: 4,
                        ..Default::default()
                    };
                    let r1 = open_bytes(fname, &data, None, t1.path(), &raw_opts).unwrap();
                    let r2 = open_bytes(fname, &repacked, None, t2.path(), &raw_opts).unwrap();
                    let mut matched = 0usize;
                    let mut mismatched = 0usize;
                    let mut stack = vec![r1.outputs[0].clone()];
                    while let Some(cur) = stack.pop() {
                        for entry in std::fs::read_dir(&cur).unwrap().flatten() {
                            let p = entry.path();
                            if p.is_dir() {
                                stack.push(p);
                                continue;
                            }
                            if entry.file_name() == "_veyvey-manifest.json" {
                                continue;
                            }
                            let rel = p.strip_prefix(&r1.outputs[0]).unwrap();
                            let a = std::fs::read(&p).unwrap();
                            let b = std::fs::read(r2.outputs[0].join(rel)).unwrap();
                            if let Some(d) = first_diff(&a, &b) {
                                mismatched += 1;
                                param_csv_tally
                                    .lock()
                                    .unwrap()
                                    .diffs
                                    .push((format!("{fname}::{}", rel.display()), d));
                            } else {
                                matched += 1;
                                param_csv_tally.lock().unwrap().ok += 1;
                            }
                        }
                    }
                    println!(
                        "  regulation {fname} CSV full round-trip: matched={matched} mismatched={mismatched}"
                    );
                }
                Err(e) => {
                    println!("  regulation {fname} ERROR: {e:#}");
                    param_csv_tally
                        .lock()
                        .unwrap()
                        .errors
                        .push((fname.into(), format!("{e:#}")));
                }
            }
        }
    }

    // 6. Lua / HKS / ESD scripts inspection & decompile check
    let lua_opts = OpenOptions {
        scripts: ScriptFormat::Lua,
        recursive: true,
        jobs: 1,
        ..Default::default()
    };
    loose_esd_paths.par_iter().for_each(|path| {
        let Ok(data) = files.read(path) else { return };
        let Ok(raw) = dcx::decompress(&data) else {
            return;
        };
        let mut tag = classify_script_bytes(&path.to_ascii_lowercase(), &raw);
        let name = path.rsplit('/').next().unwrap_or("talk.esd");
        let tmp = tempfile::tempdir().unwrap();
        let ok =
            open_bytes(name, &raw, None, tmp.path(), &lua_opts).is_ok_and(|r| r.errors.is_empty());
        tag.push_str(&format!("(open_lua={ok})"));
        *script_kinds.lock().unwrap().entry(tag).or_insert(0) += 1;
    });
    script_paths.par_iter().for_each(|path| {
        let Ok(data) = files.read(path) else { return };
        let Ok(raw) = dcx::decompress(&data) else {
            return;
        };
        let Ok(b) = bnd::read_full(&raw) else { return };
        if let Ok(rep) = bnd::write_full(&b) {
            bnd_tally.lock().unwrap().record(path, &raw, &rep);
        }
        for ent in &b.entries {
            let e_raw =
                dcx::decompress_cow(&ent.data).unwrap_or(std::borrow::Cow::Borrowed(&ent.data));
            let elow = ent.name.to_ascii_lowercase();
            let mut tag = classify_script_bytes(&elow, &e_raw);
            let caps = inspect_capabilities(&ent.name, &e_raw);
            if caps.lua_decompile || caps.esd {
                let name = ent.name.rsplit(['\\', '/']).next().unwrap_or("script");
                let tmp = tempfile::tempdir().unwrap();
                let ok = open_bytes(name, &e_raw, None, tmp.path(), &lua_opts)
                    .is_ok_and(|r| r.errors.is_empty());
                tag.push_str(&format!("(open_lua={ok})"));
            }
            *script_kinds.lock().unwrap().entry(tag).or_insert(0) += 1;
        }
    });

    bnd_tally.into_inner().unwrap().report("BND3/BND4");
    bxf_tally.into_inner().unwrap().report("BXF3/BXF4");
    tpf_tally.into_inner().unwrap().report("TPF");
    fmg_tally.into_inner().unwrap().report("FMG");
    param_csv_tally.into_inner().unwrap().report("PARAM CSV");
    param_toml_tally.into_inner().unwrap().report("PARAM TOML");
    println!("  DCX presets: {:?}", dcx_presets.into_inner().unwrap());
    println!("  Scripts: {:?}", script_kinds.into_inner().unwrap());
}

fn classify_script_bytes(name_lower: &str, bytes: &[u8]) -> String {
    let ext = name_lower.rsplit_once('.').map_or("", |(_, e)| e);
    if bytes.starts_with(b"\x1bLua\x50") {
        format!(".{ext}:Lua50")
    } else if bytes.starts_with(b"\x1bLua") {
        let ver = bytes.get(4).copied().unwrap_or(0);
        format!(".{ext}:Lua{ver:#x}")
    } else if bytes.starts_with(b"fSSL") || bytes.starts_with(b"fsSL") {
        format!(".{ext}:ESD")
    } else if std::str::from_utf8(bytes).is_ok() {
        format!(".{ext}:plain-utf8")
    } else {
        format!(".{ext}:other({:02x?})", &bytes[..4.min(bytes.len())])
    }
}

fn verify_param_entries(
    container: &str,
    entries: &[bnd::BinderEntryFull],
    csv_opts: &OpenOptions,
    toml_opts: &OpenOptions,
    paramdefs: &Option<Arc<ParamDefSet>>,
    csv_tally: &Mutex<Tally>,
    toml_tally: &Mutex<Tally>,
) {
    entries.par_iter().for_each(|ent| {
        if !ent.name.to_ascii_lowercase().ends_with(".param") {
            return;
        }
        let raw = dcx::decompress_cow(&ent.data).unwrap_or(std::borrow::Cow::Borrowed(&ent.data));
        let name = ent.name.rsplit(['\\', '/']).next().unwrap_or("p.param");
        let tag = format!("{container}::{}", ent.name);
        match round_trip_via_repack(name, &raw, None, csv_opts, paramdefs.clone()) {
            Ok(rt) => csv_tally.lock().unwrap().record(&tag, &raw, &rt.out0),
            Err(e) => csv_tally
                .lock()
                .unwrap()
                .errors
                .push((tag.clone(), format!("{e:#}"))),
        }
        match round_trip_via_repack(name, &raw, None, toml_opts, paramdefs.clone()) {
            Ok(rt) => toml_tally.lock().unwrap().record(&tag, &raw, &rt.out0),
            Err(e) => toml_tally
                .lock()
                .unwrap()
                .errors
                .push((tag, format!("{e:#}"))),
        }
    });
}

#[test]
#[ignore]
fn verify_all_installed_games_byte_identity() {
    let Some(common) = steam_common() else {
        panic!("Steam common directory not found");
    };
    verify_game_install("DSR", &common.join("DARK SOULS REMASTERED"), 0);
    verify_game_install(
        "DS2 SotFS",
        &common.join("Dark Souls II Scholar of the First Sin/Game"),
        300,
    );
    verify_game_install("DS3", &common.join("DARK SOULS III/Game"), 300);
    verify_game_install("Elden Ring", &common.join("ELDEN RING/Game"), 300);
}

#[test]
#[ignore]
fn verify_real_yabber_and_witchy_xml_repack() {
    let Ok(probe_var) = std::env::var("VEYVEY_XML_PROBE_DIR") else {
        println!("set VEYVEY_XML_PROBE_DIR to test real Yabber/WitchyBND probe folders");
        return;
    };
    let probe = PathBuf::from(probe_var);
    if !probe.is_dir() {
        println!("no probe dir at {}", probe.display());
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    for (sub, orig_rel) in [
        ("work_y/c5369-chrbnd-dcx", "work_y/c5369.chrbnd.dcx"),
        ("work_y/GI_EnvM_m18-tpfbhd", "work_y/GI_EnvM_m18.tpfbhd"),
        ("work_y/menu-msgbnd-dcx", "work_y/menu.msgbnd.dcx"),
        ("work_y/DbgFont14h-tpf-dcx", "work_y/DbgFont14h.tpf.dcx"),
        ("work_w/c5369-chrbnd-dcx", "work_w/c5369.chrbnd.dcx"),
        ("work_w/GI_EnvM_m18-tpfbhd", "work_w/GI_EnvM_m18.tpfbhd"),
        ("work_w/menu-msgbnd-dcx", "work_w/menu.msgbnd.dcx"),
        ("work_w/DbgFont14h-tpf-dcx", "work_w/DbgFont14h.tpf.dcx"),
    ] {
        let folder = probe.join(sub);
        if !folder.is_dir() {
            continue;
        }
        let out_dir = tmp.path().join(sub.replace('/', "_"));
        let popts = PackOptions {
            output: Some(out_dir.clone()),
            ..Default::default()
        };
        let packed = pack_path(&folder, &popts).unwrap_or_else(|e| panic!("repack {sub}: {e:#}"));
        assert!(packed.errors.is_empty(), "{sub}: {:?}", packed.errors);
        let orig = std::fs::read(probe.join(orig_rel)).unwrap();
        let new = std::fs::read(&packed.outputs[0]).unwrap();
        let orig_raw = dcx::decompress(&orig).unwrap();
        let new_raw = dcx::decompress(&new).unwrap();
        println!(
            "  foreign {sub}: diff={:?}",
            first_diff(&orig_raw, &new_raw)
        );
    }
}
