//! End-to-end and isolated real-game format parser benchmark with allocation counting.
//!
//! Run in release mode on a machine with installed Souls games:
//! `cargo run --release --locked -p veyveytool-inspector --example format_bench`
//! Optionally filter sections: `BENCH=er` / `BENCH=dsr` / `BENCH=ds2` / `BENCH=ds3`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;
use veyveytool_formats::{bnd, dcx};
use veyveytool_inspector::{Catalog, Title};
use veyveytool_viewport::Flver;

struct Counting;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);

// SAFETY: forwards to System allocator and counts allocations.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        BYTES.fetch_add(layout.size(), Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new: usize) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        BYTES.fetch_add(new, Relaxed);
        unsafe { System.realloc(ptr, layout, new) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn bench<R>(label: &str, warmup: usize, iters: usize, mut f: impl FnMut() -> (R, u64)) -> R {
    let mut last = None;
    let mut checksum = 0u64;
    for _ in 0..warmup {
        let (r, c) = f();
        checksum = c;
        last = Some(black_box(r));
    }
    let mut times = Vec::with_capacity(iters);
    let a0 = ALLOCS.load(Relaxed);
    let b0 = BYTES.load(Relaxed);
    for _ in 0..iters {
        let t0 = Instant::now();
        let (r, c) = f();
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        checksum = c;
        last = Some(black_box(r));
    }
    let allocs = (ALLOCS.load(Relaxed) - a0) as f64 / iters as f64;
    let kib = (BYTES.load(Relaxed) - b0) as f64 / iters as f64 / 1024.0;
    times.sort_by(f64::total_cmp);
    let median = times[times.len() / 2];
    let min = times[0];
    println!(
        "  {label:<42} med {median:>8.3} ms (min {min:>7.3} ms) | {allocs:>9.0} allocs | {kib:>9.1} KiB | ck={checksum:016x}"
    );
    last.unwrap()
}

fn hash_mix(mut h: u64, v: u64) -> u64 {
    h ^= v;
    h = h.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^ (h >> 32)
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h = bytes.len() as u64;
    let step = (bytes.len() / 256).max(1);
    for &b in bytes.iter().step_by(step) {
        h = hash_mix(h, b as u64);
    }
    h
}

fn main() -> anyhow::Result<()> {
    println!("SIMD: {}", veyveytool_formats::simd::feature_summary());
    let filter = std::env::var("BENCH").unwrap_or_default().to_lowercase();
    let installed = Title::installed();
    println!("Installed games: {}", installed.len());

    for (title, dir) in installed {
        let tag = match title {
            Title::DarkSoulsRemastered => "dsr",
            Title::DarkSouls2Scholar => "ds2",
            Title::DarkSouls3 => "ds3",
            Title::EldenRing => "er",
            _ => "other",
        };
        if !filter.is_empty() && !filter.split(',').any(|t| t == tag) {
            continue;
        }
        println!("\n=== {} ({}) ===", title.label(), dir.display());

        // 1. Archive open (non-loose games) + disk I/O vs CPU breakdown
        if title != Title::DarkSoulsRemastered {
            let kind = match title {
                Title::DarkSouls2Scholar => veyveytool_unpacker::GameKind::DarkSouls2Scholar,
                Title::DarkSouls3 => veyveytool_unpacker::GameKind::DarkSouls3,
                Title::EldenRing => veyveytool_unpacker::GameKind::EldenRing,
                _ => veyveytool_unpacker::GameKind::DarkSoulsPtde,
            };
            let keys = veyveytool_unpacker::KeySource::default();
            // Measure pure disk read of all .bhd files (disk I/O floor)
            let bhd_paths: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)?
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        e.eq_ignore_ascii_case("bhd") || e.eq_ignore_ascii_case("bhd5")
                    })
                })
                .collect();
            let t_io = Instant::now();
            let mut bhd_bytes = 0usize;
            for p in &bhd_paths {
                if let Ok(b) = std::fs::read(p) {
                    bhd_bytes += b.len();
                    black_box(b);
                }
            }
            println!(
                "  [breakdown] disk read {} .bhd ({:.2} MiB)  {:>7.3} ms",
                bhd_paths.len(),
                bhd_bytes as f64 / (1024.0 * 1024.0),
                t_io.elapsed().as_secs_f64() * 1e3
            );
            bench("unpacker::GameFiles::open", 0, 1, || {
                let gf = veyveytool_unpacker::GameFiles::open_as(kind, &dir, &keys).unwrap();
                let ck = gf
                    .archives
                    .iter()
                    .map(|a| a.header.entries.len() as u64)
                    .sum();
                (gf, ck)
            });
        }

        // 2. Full Catalog::open
        let catalog = bench("inspector::Catalog::open", 0, 1, || {
            let cat = Catalog::open_as(title, &dir).unwrap();
            let ck = hash_mix(
                cat.enemies.len() as u64,
                cat.enemies.iter().filter(|e| e.boss).count() as u64,
            );
            (cat, ck)
        });

        // 3. Game-specific isolated format benchmarks
        let src = veyveytool_inspector::source::open(title, &dir)?;

        match title {
            Title::DarkSoulsRemastered => {
                // Params (DSR GameParam.parambnd.dcx)
                if let Ok(raw) = src.read("/param/gameparam/gameparam.parambnd.dcx") {
                    bench("formats::dcx::decompress (DSR DFLT)", 1, 5, || {
                        let d = dcx::decompress(&raw).unwrap();
                        let ck = hash_bytes(&d);
                        (d, ck)
                    });
                    bench("params::GameParams::from_binder (DSR)", 1, 3, || {
                        let p = veyveytool_params::GameParams::from_binder(
                            &raw,
                            veyveytool_params::Layout::Ds1,
                        )
                        .unwrap();
                        let ck = p.npcs().count() as u64;
                        (p, ck)
                    });
                }
                // FLVER + TPF + DDS + Havok Packfile + TAE + Lua on Artorias / Capra (c2240)
                if let Ok(chrbnd_raw) = src.read("/chr/c2240.chrbnd.dcx") {
                    let files = bench("formats::bnd::read (DSR chrbnd)", 1, 5, || {
                        let f = bnd::read(&chrbnd_raw).unwrap();
                        let ck = f.len() as u64;
                        (f, ck)
                    });
                    if let Some(ff) = files
                        .iter()
                        .find(|f| f.name.to_lowercase().ends_with(".flver"))
                    {
                        let flver = bench("flver::Flver::parse (DSR c2240)", 2, 10, || {
                            let m = Flver::parse(&ff.data).unwrap();
                            let ck = hash_mix(m.meshes.len() as u64, m.triangle_count() as u64);
                            (m, ck)
                        });
                        bench("flver::Flver::bind_pose (DSR c2240)", 5, 100, || {
                            let bp = flver.bind_pose();
                            let ck = bp.len() as u64;
                            (bp, ck)
                        });
                    }
                    if let Some(tf) = files
                        .iter()
                        .find(|f| f.name.to_lowercase().ends_with(".tpf"))
                    {
                        let entries = bench("textures::tpf (DSR c2240)", 2, 20, || {
                            let e = veyveytool_textures::tpf(&tf.data).unwrap();
                            let ck = e.len() as u64;
                            (e, ck)
                        });
                        bench("textures::decode_dds all (DSR c2240)", 1, 3, || {
                            let mut ck = 0u64;
                            for (name, dds) in &entries {
                                if let Ok(t) = veyveytool_textures::decode_dds(name, dds, 1024) {
                                    ck = hash_mix(ck, hash_bytes(&t.rgba));
                                }
                            }
                            ((), ck)
                        });
                    }
                }
                if let Ok(anibnd_raw) = src.read("/chr/c2240.anibnd.dcx") {
                    let files = bnd::read(&anibnd_raw)?;
                    if let Some(tae_f) = files
                        .iter()
                        .find(|f| f.name.to_lowercase().ends_with(".tae"))
                    {
                        bench("tae::parse + active_length (DSR c2240)", 2, 20, || {
                            let t = veyveytool_tae::parse(&tae_f.data).unwrap();
                            let mut ck = t.animations.len() as u64;
                            for a in &t.animations {
                                ck = hash_mix(ck, a.active_length(t.flavor).to_bits() as u64);
                            }
                            (t, ck)
                        });
                    }
                    let skel_f = files
                        .iter()
                        .find(|f| f.name.to_lowercase().ends_with("skeleton.hkx"));
                    let anim_fs: Vec<_> = files
                        .iter()
                        .filter(|f| {
                            let l = f.name.to_lowercase();
                            l.ends_with(".hkx") && !l.ends_with("skeleton.hkx")
                        })
                        .take(20)
                        .collect();
                    if let Some(sf) = skel_f {
                        let skel = bench("havok::parse packfile skel (DSR)", 2, 20, || {
                            let h = veyveytool_havok::parse(&sf.data, None).unwrap();
                            let ck = h.skeleton.as_ref().map_or(0, |s| s.bones.len() as u64);
                            (h.skeleton.unwrap(), ck)
                        });
                        let anims = bench("havok::parse 20 packfile anims (DSR)", 1, 5, || {
                            let mut out = Vec::with_capacity(anim_fs.len());
                            let mut ck = 0u64;
                            for af in &anim_fs {
                                if let Ok(h) = veyveytool_havok::parse(&af.data, None)
                                    && let Some(a) = h.animation
                                {
                                    ck = hash_mix(ck, a.frame_count() as u64);
                                    out.push(a);
                                }
                            }
                            (out, ck)
                        });
                        if let Some(a) = anims.first() {
                            bench("havok::pose+world x300 (DSR packfile)", 2, 5, || {
                                let mut ck = 0u64;
                                for i in 0..300 {
                                    let t = a.duration * (i as f32) / 300.0;
                                    let pose = a.pose(&skel, t);
                                    let w = skel.world(&pose);
                                    ck = hash_mix(ck, w[0].w_axis.x.to_bits() as u64);
                                }
                                ((), ck)
                            });
                        }
                    }
                }
                if let Ok(luabnd_raw) = src.read("/script/aicommon.luabnd.dcx") {
                    let files = bnd::read(&luabnd_raw)?;
                    let luas: Vec<_> = files
                        .iter()
                        .filter(|f| f.name.to_lowercase().ends_with(".lua"))
                        .take(15)
                        .collect();
                    bench("luadec::decompile 15 chunks (DSR)", 1, 3, || {
                        let mut ck = 0u64;
                        for f in &luas {
                            if let Ok(fns) = veyveytool_luadec::decompile_chunk(&f.data) {
                                ck = hash_mix(ck, fns.len() as u64);
                                for fv in &fns {
                                    ck = hash_mix(ck, fv.source().len() as u64);
                                }
                            }
                        }
                        ((), ck)
                    });
                }
                let map_id = catalog
                    .maps()
                    .into_iter()
                    .find(|m| m.id == "m10_01_00_00")
                    .or_else(|| catalog.maps().into_iter().next())
                    .map(|m| m.id);
                if let Some(id) = map_id {
                    let layers = veyveytool_inspector::map3d::MapLayers::DEFAULT;
                    let s = bench(&format!("map3d::load Simplified (DSR {id})"), 0, 1, || {
                        let sc = catalog
                            .load_map_scene(
                                &id,
                                veyveytool_inspector::map3d::MapDetail::Simplified,
                                layers,
                            )
                            .unwrap();
                        let ck = sc.stats.triangles as u64;
                        (sc, ck)
                    });
                    println!(
                        "  map3d Simplified stats: models={} inst={} tris={} msb={:.1}ms io={:.1}ms parse={:.1}ms",
                        s.stats.unique_models,
                        s.stats.instances,
                        s.stats.triangles,
                        s.stats.msb_ms,
                        s.stats.io_ms,
                        s.stats.parse_ms
                    );
                    let f = bench(&format!("map3d::load FullRes-512 (DSR {id})"), 0, 1, || {
                        let sc = catalog
                            .load_map_scene(
                                &id,
                                veyveytool_inspector::map3d::MapDetail::FullRes {
                                    max_texture: 512,
                                },
                                layers,
                            )
                            .unwrap();
                        let ck = sc.stats.triangles as u64;
                        (sc, ck)
                    });
                    println!(
                        "  map3d FullRes stats:    models={} inst={} tris={} io={:.1}ms parse={:.1}ms tex={:.1}ms",
                        f.stats.unique_models,
                        f.stats.instances,
                        f.stats.triangles,
                        f.stats.io_ms,
                        f.stats.parse_ms,
                        f.stats.texture_ms
                    );
                }
            }

            Title::DarkSouls2Scholar => {
                // Morpheme NMB + NSA clips
                let ani_path = src
                    .list("/morpheme4/chr/")
                    .into_iter()
                    .find(|p| {
                        p.ends_with(".anibnd.dcx") && (p.contains("c3070") || p.contains("c2010"))
                    })
                    .or_else(|| {
                        src.list("/morpheme4/chr/")
                            .into_iter()
                            .find(|p| p.ends_with(".anibnd.dcx"))
                    });
                if let Some(path) = ani_path
                    && let Ok(raw) = src.read(&path)
                    && let Ok(files) = bnd::read(&raw)
                    && let Some(nmb) = files
                        .iter()
                        .find(|f| f.name.to_lowercase().ends_with(".nmb"))
                {
                    let net = bench("morpheme::network (DS2 .nmb)", 2, 10, || {
                        let n = veyveytool_morpheme::network(&nmb.data).unwrap();
                        let ck = n.skeleton.bones.len() as u64;
                        (n, ck)
                    });
                    let nsas: Vec<_> = files
                        .iter()
                        .filter(|f| f.name.to_lowercase().ends_with(".nsa"))
                        .take(30)
                        .collect();
                    if !nsas.is_empty() {
                        bench(
                            &format!("morpheme::animation x{} (DS2 .nsa)", nsas.len()),
                            1,
                            5,
                            || {
                                let mut ck = 0u64;
                                for f in &nsas {
                                    if let Ok(a) = veyveytool_morpheme::animation(&f.data, &net) {
                                        let pose = a.pose(&net.skeleton, a.duration * 0.5);
                                        ck = hash_mix(ck, a.frame_count() as u64);
                                        ck = hash_mix(ck, pose[0].rotation.x.to_bits() as u64);
                                    }
                                }
                                ((), ck)
                            },
                        );
                    }
                }
                // ESD parse + functions
                let esds = src.list("/ezstate/");
                let esd_path = esds
                    .iter()
                    .find(|p| {
                        p.contains("ai333000") || p.contains("ai307000") || p.ends_with(".esd")
                    })
                    .cloned();
                if let Some(path) = esd_path
                    && let Ok(raw) = src.read(&path)
                {
                    let raw = dcx::decompress(&raw)?;
                    let esd = bench("esd::parse (DS2)", 2, 10, || {
                        let e = veyveytool_esd::parse(&raw).unwrap();
                        let ck = e.groups.len() as u64;
                        (e, ck)
                    });
                    bench("esd::functions (DS2)", 1, 5, || {
                        let fns = veyveytool_esd::functions(&esd, &|id| id >= 1000);
                        let mut ck = fns.len() as u64;
                        for f in &fns {
                            ck = hash_mix(ck, f.source().len() as u64);
                        }
                        (fns, ck)
                    });
                }
            }

            Title::DarkSouls3 => {
                // DS3 boss model + encounter
                if let Some(e) = catalog.find("gundyr").or_else(|| catalog.enemies.first()) {
                    bench("inspector::load_encounter (DS3 Gundyr)", 0, 1, || {
                        let d = catalog.load_encounter(e.id).unwrap();
                        let ck = d.scripts.len() as u64;
                        (d, ck)
                    });
                    bench("inspector::model (DS3 Gundyr)", 0, 1, || {
                        let m = catalog.model(e.chr).unwrap();
                        let ck = m.rig.flver.triangle_count() as u64;
                        (m, ck)
                    });
                }
                let ds3_map = catalog
                    .maps()
                    .into_iter()
                    .find(|m| m.id == "m30_00_00_00")
                    .or_else(|| catalog.maps().into_iter().next())
                    .map(|m| m.id);
                if let Some(id) = ds3_map {
                    let layers = veyveytool_inspector::map3d::MapLayers::DEFAULT;
                    let s = bench(&format!("map3d::load Simplified (DS3 {id})"), 0, 1, || {
                        let sc = catalog
                            .load_map_scene(
                                &id,
                                veyveytool_inspector::map3d::MapDetail::Simplified,
                                layers,
                            )
                            .unwrap();
                        let ck = sc.stats.triangles as u64;
                        (sc, ck)
                    });
                    println!(
                        "  map3d Simplified stats: models={} inst={} tris={} msb={:.1}ms io={:.1}ms parse={:.1}ms",
                        s.stats.unique_models,
                        s.stats.instances,
                        s.stats.triangles,
                        s.stats.msb_ms,
                        s.stats.io_ms,
                        s.stats.parse_ms
                    );
                    let f = bench(&format!("map3d::load FullRes-512 (DS3 {id})"), 0, 1, || {
                        let sc = catalog
                            .load_map_scene(
                                &id,
                                veyveytool_inspector::map3d::MapDetail::FullRes {
                                    max_texture: 512,
                                },
                                layers,
                            )
                            .unwrap();
                        let ck = sc.stats.triangles as u64;
                        (sc, ck)
                    });
                    println!(
                        "  map3d FullRes stats:    models={} inst={} tris={} io={:.1}ms parse={:.1}ms tex={:.1}ms",
                        f.stats.unique_models,
                        f.stats.instances,
                        f.stats.triangles,
                        f.stats.io_ms,
                        f.stats.parse_ms,
                        f.stats.texture_ms
                    );
                }
            }

            Title::EldenRing => {
                // Regulation.bin AES-256-CBC + ZSTD + BND4 + PARAM
                if let Ok(reg_raw) = std::fs::read(dir.join("regulation.bin")) {
                    let dec = bench("params::decrypt_regulation (ER)", 1, 3, || {
                        let d = veyveytool_params::decrypt_regulation(
                            &reg_raw,
                            veyveytool_params::Layout::Er,
                        )
                        .unwrap();
                        let ck = hash_bytes(&d);
                        (d, ck)
                    });
                    bench("params::GameParams::from_binder (ER)", 1, 3, || {
                        let p = veyveytool_params::GameParams::from_binder(
                            &dec,
                            veyveytool_params::Layout::Er,
                        )
                        .unwrap();
                        let ck = p.npcs().count() as u64;
                        (p, ck)
                    });
                }

                // ER FLVER + TPF/BC7 + Havok Tagfile + Compendium + Spline on Margit (c2110) or Radagon (c2190)
                let chr_id = if src.exists("/chr/c2110.chrbnd.dcx") {
                    2110u32
                } else {
                    2190u32
                };
                if let Ok(chrbnd_raw) = src.read(&format!("/chr/c{chr_id:04}.chrbnd.dcx")) {
                    let decomp = bench("formats::dcx::decompress (ER KRAK)", 1, 3, || {
                        let d = dcx::decompress(&chrbnd_raw).unwrap();
                        let ck = hash_bytes(&d);
                        (d, ck)
                    });
                    let files = bench("formats::bnd::read (ER chrbnd)", 1, 3, || {
                        let f = bnd::read(&decomp).unwrap();
                        let ck = f.len() as u64;
                        (f, ck)
                    });
                    if let Some(ff) = files
                        .iter()
                        .find(|f| f.name.to_lowercase().ends_with(".flver"))
                    {
                        bench("flver::Flver::parse (ER boss)", 1, 5, || {
                            let m = Flver::parse(&ff.data).unwrap();
                            let ck = hash_mix(m.meshes.len() as u64, m.triangle_count() as u64);
                            (m, ck)
                        });
                    }
                }

                if let Ok(anibnd_raw) = src.read(&format!("/chr/c{chr_id:04}.anibnd.dcx")) {
                    let mut files = bnd::read(&anibnd_raw)?;
                    if let Some(div0) = src
                        .list(&format!("/chr/c{chr_id:04}_div"))
                        .into_iter()
                        .find(|p| p.ends_with(".anibnd.dcx"))
                        && let Ok(div_raw) = src.read(&div0)
                        && let Ok(div_files) = bnd::read(&div_raw)
                    {
                        files.extend(div_files);
                    }
                    if let Some(tae_f) = files
                        .iter()
                        .find(|f| f.name.to_lowercase().ends_with(".tae"))
                    {
                        bench("tae::parse + active_length (ER boss)", 2, 10, || {
                            let t = veyveytool_tae::parse(&tae_f.data).unwrap();
                            let mut ck = t.animations.len() as u64;
                            for a in &t.animations {
                                ck = hash_mix(ck, a.active_length(t.flavor).to_bits() as u64);
                            }
                            (t, ck)
                        });
                    }
                    let comp = files
                        .iter()
                        .find(|f| f.name.to_lowercase().ends_with(".compendium"))
                        .map(|f| f.data.as_slice());
                    let skel_f = files
                        .iter()
                        .find(|f| f.name.to_lowercase().ends_with("skeleton.hkx"));
                    let anim_fs: Vec<_> = files
                        .iter()
                        .filter(|f| {
                            let l = f.name.to_lowercase();
                            l.ends_with(".hkx") && !l.ends_with("skeleton.hkx")
                        })
                        .take(20)
                        .collect();
                    if let Some(sf) = skel_f {
                        let skel = bench("havok::parse tagfile skel (ER)", 1, 5, || {
                            let h = veyveytool_havok::parse(&sf.data, comp).unwrap();
                            let ck = h.skeleton.as_ref().map_or(0, |s| s.bones.len() as u64);
                            (h.skeleton.unwrap(), ck)
                        });
                        let anims = bench("havok::parse 20 tagfile+spline (ER)", 1, 3, || {
                            let mut out = Vec::with_capacity(anim_fs.len());
                            let mut ck = 0u64;
                            for af in &anim_fs {
                                if let Ok(h) = veyveytool_havok::parse(&af.data, comp)
                                    && let Some(a) = h.animation
                                {
                                    ck = hash_mix(ck, a.frame_count() as u64);
                                    out.push(a);
                                }
                            }
                            (out, ck)
                        });
                        if let Some(a) = anims.first() {
                            bench("havok::pose+world x300 (ER spline)", 2, 5, || {
                                let mut ck = 0u64;
                                for i in 0..300 {
                                    let t = a.duration * (i as f32) / 300.0;
                                    let pose = a.pose(&skel, t);
                                    let w = skel.world(&pose);
                                    ck = hash_mix(ck, w[0].w_axis.x.to_bits() as u64);
                                }
                                ((), ck)
                            });
                        }
                    }
                }

                // ER MATBIN albedo lookup batch
                if let Ok(mb_raw) = src.read("/material/allmaterial.matbinbnd.dcx") {
                    let files = bnd::read(&mb_raw)?;
                    let sample: Vec<_> = files.iter().take(2000).collect();
                    bench("textures::matbin_albedo x2000 (ER)", 1, 5, || {
                        let mut ck = 0u64;
                        for f in &sample {
                            if let Some(s) = veyveytool_textures::matbin_albedo(&f.data) {
                                ck = hash_mix(ck, s.len() as u64);
                            }
                        }
                        ((), ck)
                    });
                }

                // ER FXR + SFX on real commoneffects sample
                if let Ok(sfx_raw) = src.read("/sfx/sfxbnd_commoneffects.ffxbnd.dcx") {
                    let files = bnd::read(&sfx_raw)?;
                    let fxrs: Vec<_> = files
                        .iter()
                        .filter(|f| f.name.to_lowercase().ends_with(".fxr"))
                        .take(200)
                        .collect();
                    let parsed_fxrs: Vec<Arc<veyveytool_fxr::Fxr>> =
                        bench("fxr::read x200 (ER commoneffects)", 1, 5, || {
                            let mut out = Vec::with_capacity(fxrs.len());
                            let mut ck = 0u64;
                            for f in &fxrs {
                                if let Ok(fx) = veyveytool_fxr::read(&f.data) {
                                    ck = hash_mix(ck, fx.id as u64);
                                    out.push(Arc::new(fx));
                                }
                            }
                            (out, ck)
                        });
                    bench("sfx::play x200 fxrs x5 ages (ER)", 1, 3, || {
                        let mut sprites = Vec::with_capacity(1024);
                        let mut ck = 0u64;
                        let resolve = |_: i32| None;
                        let transform = |_: f32| veyveytool_viewport::glam::Mat4::IDENTITY;
                        let ctx = veyveytool_sfx::Context {
                            resolve: &resolve,
                            transform: &transform,
                            stop: 10.0,
                            limit: 2000,
                        };
                        for fx in &parsed_fxrs {
                            for step in 0..5 {
                                sprites.clear();
                                let age = 0.05 + step as f32 * 0.25;
                                veyveytool_sfx::play(fx, age, &ctx, 42, &mut sprites);
                                ck = hash_mix(ck, sprites.len() as u64);
                            }
                        }
                        ((), ck)
                    });
                }

                // ER End-to-end encounter + model + effects (two bosses to measure caching)
                if let Some(e) = catalog.find("margit").or_else(|| catalog.find("radagon")) {
                    let enc = bench("inspector::load_encounter (ER boss)", 0, 1, || {
                        let d = catalog.load_encounter(e.id).unwrap();
                        let ck = d.scripts.len() as u64;
                        (d, ck)
                    });
                    let model = bench("inspector::model (ER boss)", 0, 1, || {
                        let m = catalog.model(e.chr).unwrap();
                        let ck = m.rig.flver.triangle_count() as u64;
                        (m, ck)
                    });
                    let mut ids = std::collections::BTreeSet::new();
                    if let Some(tae) = &enc.tae {
                        for a in &tae.animations {
                            ids.extend(model.effect_ids(&a.events, enc.enemy.behavior_variation));
                        }
                    }
                    if !ids.is_empty() {
                        bench("inspector::effects 1st boss (ER)", 0, 1, || {
                            let ef = catalog.effects(e.chr, &ids).unwrap();
                            let ck = hash_mix(ef.fxr.len() as u64, ef.textures.len() as u64);
                            (ef, ck)
                        });
                        bench("inspector::effects 2nd call (ER)", 0, 1, || {
                            let ef = catalog.effects(e.chr, &ids).unwrap();
                            let ck = hash_mix(ef.fxr.len() as u64, ef.textures.len() as u64);
                            (ef, ck)
                        });
                    }
                }
                let er_map = catalog
                    .maps()
                    .into_iter()
                    .find(|m| m.id == "m10_00_00_00")
                    .or_else(|| catalog.maps().into_iter().next())
                    .map(|m| m.id);
                if let Some(id) = er_map {
                    let layers = veyveytool_inspector::map3d::MapLayers::DEFAULT;
                    let s = bench(&format!("map3d::load Simplified (ER {id})"), 0, 1, || {
                        let sc = catalog
                            .load_map_scene(
                                &id,
                                veyveytool_inspector::map3d::MapDetail::Simplified,
                                layers,
                            )
                            .unwrap();
                        let ck = sc.stats.triangles as u64;
                        (sc, ck)
                    });
                    println!(
                        "  map3d Simplified stats: models={} inst={} tris={} msb={:.1}ms io={:.1}ms parse={:.1}ms",
                        s.stats.unique_models,
                        s.stats.instances,
                        s.stats.triangles,
                        s.stats.msb_ms,
                        s.stats.io_ms,
                        s.stats.parse_ms
                    );
                    let f = bench(&format!("map3d::load FullRes-512 (ER {id})"), 0, 1, || {
                        let sc = catalog
                            .load_map_scene(
                                &id,
                                veyveytool_inspector::map3d::MapDetail::FullRes {
                                    max_texture: 512,
                                },
                                layers,
                            )
                            .unwrap();
                        let ck = sc.stats.triangles as u64;
                        (sc, ck)
                    });
                    println!(
                        "  map3d FullRes stats:    models={} inst={} tris={} io={:.1}ms parse={:.1}ms tex={:.1}ms",
                        f.stats.unique_models,
                        f.stats.instances,
                        f.stats.triangles,
                        f.stats.io_ms,
                        f.stats.parse_ms,
                        f.stats.texture_ms
                    );
                }
            }

            _ => {}
        }
    }
    #[cfg(feature = "sqlite-cache")]
    if let Ok(session) = veyveytool_storage::session()
        && let Ok(stats) = session.cache_stats()
    {
        println!(
            "\nSQLite session cache: {} entries | {:.2} MiB raw -> {:.2} MiB stored ({:.1}% of raw) | {} hits | budget {:.0} MiB",
            stats.entries,
            stats.raw_bytes as f64 / (1024.0 * 1024.0),
            stats.stored_bytes as f64 / (1024.0 * 1024.0),
            if stats.raw_bytes > 0 {
                (stats.stored_bytes as f64 / stats.raw_bytes as f64) * 100.0
            } else {
                0.0
            },
            stats.hits,
            stats.budget_bytes as f64 / (1024.0 * 1024.0),
        );
        for k in stats.by_kind {
            println!(
                "  kind={:<10} entries={:<3} raw={:6.2} MiB -> stored={:6.2} MiB  hits={}",
                k.kind,
                k.entries,
                k.raw_bytes as f64 / (1024.0 * 1024.0),
                k.stored_bytes as f64 / (1024.0 * 1024.0),
                k.hits,
            );
        }
    }
    Ok(())
}
