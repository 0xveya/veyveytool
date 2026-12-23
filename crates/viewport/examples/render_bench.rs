//! Time and count allocations of posing + drawing frames of a real model:
//! `render_bench <chrbnd> <anibnd> <anim id substring> [frames] [width height]`.
//! Release build: `cargo run --release -p veyveytool-viewport --example render_bench -- ...`.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use veyveytool_formats::{bnd, dcx};
use veyveytool_viewport::*;

struct Counting;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);

// SAFETY: forwards to the system allocator and only counts.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        BYTES.fetch_add(layout.size(), Relaxed);
        // SAFETY: the caller upholds the same contract.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller upholds the same contract.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new: usize) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        BYTES.fetch_add(new, Relaxed);
        // SAFETY: the caller upholds the same contract.
        unsafe { System.realloc(ptr, layout, new) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// Resident set size in KiB (Linux), 0 elsewhere.
fn rss_kib() -> u64 {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok())
        .map_or(0, |pages| pages * 4)
}

fn files(path: &str) -> anyhow::Result<Vec<bnd::BinderFile>> {
    let raw = std::fs::read(path)?;
    let data = if raw.starts_with(b"DCX") {
        dcx::decompress(&raw)?
    } else {
        raw
    };
    bnd::read(&data)
}

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let chr = files(&a[0])?;
    let ani = files(&a[1])?;
    let frames: usize = a.get(3).map_or(Ok(300), |f| f.parse())?;
    let width: usize = a.get(4).map_or(Ok(640), |w| w.parse())?;
    let height: usize = a.get(5).map_or(Ok(480), |h| h.parse())?;
    let flver_file = chr
        .iter()
        .find(|f| f.name.to_lowercase().ends_with(".flver"))
        .expect("flver");
    let flver = Flver::parse(&flver_file.data)?;
    let skeleton = ani
        .iter()
        .find(|f| f.name.to_lowercase().ends_with("skeleton.hkx"))
        .map(|f| veyveytool_havok::parse(&f.data, None))
        .transpose()?
        .and_then(|h| h.skeleton);
    let anim = ani
        .iter()
        .find(|f| f.name.contains(&a[2]) && f.name.to_lowercase().ends_with(".hkx"))
        .map(|f| veyveytool_havok::parse(&f.data, None))
        .transpose()?
        .and_then(|h| h.animation)
        .expect("animation");
    let rig = Rig::new(flver, skeleton);
    let camera = Camera::fit(rig.bounds(&rig.default_masks()));
    let mut renderer = Renderer::new(width, height);
    let overlay = Overlay {
        player: Some((3.0, 30.0)),
        masks: rig.default_masks(),
        ..Default::default()
    };
    // Warm up buffers and caches.
    for i in 0..10 {
        let t = anim.duration * i as f32 / 10.0;
        let bones = rig.bones_at(Some(&anim), t);
        renderer.draw(&rig, &bones, root_motion(Some(&anim), t), &camera, &overlay);
    }
    // BENCH=pose or BENCH=draw times one half (draw reuses one pose).
    let only = std::env::var("BENCH").unwrap_or_default();
    let fixed = rig.bones_at(Some(&anim), 0.0);
    let mut times = Vec::with_capacity(frames);
    let rss_before = rss_kib();
    // Global-heap traffic only: arena pages are mappings, reported via RSS.
    let (allocs, bytes) = (ALLOCS.load(Relaxed), BYTES.load(Relaxed));
    for i in 0..frames {
        let t = anim.duration * (i % 60) as f32 / 60.0;
        let start = std::time::Instant::now();
        if only == "draw" {
            renderer.draw(&rig, &fixed, root_motion(Some(&anim), t), &camera, &overlay);
        } else {
            let bones = rig.bones_at(Some(&anim), t);
            if only != "pose" {
                renderer.draw(&rig, &bones, root_motion(Some(&anim), t), &camera, &overlay);
            }
        }
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    let allocs = ALLOCS.load(Relaxed) - allocs;
    let bytes = BYTES.load(Relaxed) - bytes;
    let rss_after = rss_kib();
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    println!(
        "{frames} frames {width}x{height}: mean {mean:.3} ms, median {:.3} ms, p95 {:.3} ms; heap {:.1} allocations/frame, {:.1} KiB/frame; RSS {rss_before} -> {rss_after} KiB",
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        allocs as f64 / frames as f64,
        bytes as f64 / frames as f64 / 1024.0
    );
    Ok(())
}
