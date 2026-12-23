//! Times the arena against `bumpalo` and the global allocator on what the
//! parsers, per-frame code, and situational single-box paths do. Each figure
//! is the fastest of many runs.
use allocator_api2::alloc::{Allocator, Global};
use allocator_api2::boxed::Box as ABox;
use allocator_api2::vec::Vec;
use hashbrown::HashMap;
use rustc_hash::FxBuildHasher;
use std::alloc::Layout;
use std::hint::black_box;
use std::time::{Duration, Instant};
use veyveytool_arena::{Arena, ArenaConfig, scratch_small};

const ALLOCATIONS: usize = 20_000;

/// Many small values of mixed alignment that live until the end.
fn small<A: Allocator + Copy>(alloc: A) {
    for i in 0..ALLOCATIONS {
        let layout = [
            Layout::new::<u8>(),
            Layout::new::<[u32; 3]>(),
            Layout::new::<u64>(),
        ][i % 3];
        black_box(alloc.allocate(layout).unwrap());
    }
}

fn growing_vectors<A: Allocator + Copy>(alloc: A) {
    let mut kept = Vec::new_in(alloc);
    for size in 0..200u32 {
        let mut one = Vec::new_in(alloc);
        one.extend(0..size);
        kept.push(one);
    }
    black_box(&kept);
}

fn pushed_vector<A: Allocator + Copy>(alloc: A) {
    let mut values = Vec::new_in(alloc);
    for i in 0..ALLOCATIONS {
        values.push(black_box(i));
    }
    black_box(&values);
}

fn map<A: Allocator + Copy>(alloc: A) {
    let mut map = HashMap::with_hasher_in(FxBuildHasher, alloc);
    for i in 0..4_000u32 {
        map.insert(i.wrapping_mul(0x9e37_79b9), i);
    }
    black_box(&map);
}

fn zeroed<A: Allocator + Copy>(alloc: A) {
    for _ in 0..64 {
        let layout = Layout::array::<u32>(4096).unwrap();
        black_box(alloc.allocate_zeroed(layout).unwrap());
    }
}

/// Many short-lived boxed nodes (e.g. AST / graph nodes) dropped together.
fn short_lived_boxes<A: Allocator + Copy>(alloc: A) {
    let mut nodes = Vec::with_capacity_in(2_000, alloc);
    for i in 0..2_000u64 {
        nodes.push(ABox::new_in([i, i.wrapping_mul(3), i ^ 0x55, 0], alloc));
    }
    black_box(&nodes);
}

fn fastest(mut run: impl FnMut()) -> Duration {
    let until = Instant::now() + Duration::from_millis(700);
    let mut best = Duration::MAX;
    while Instant::now() < until {
        let start = Instant::now();
        run();
        best = best.min(start.elapsed());
    }
    best
}

fn row(name: &str, times: [Option<Duration>; 3]) {
    let [arena, bumpalo, global] = times.map(|t| {
        t.map_or("-".into(), |t| {
            format!("{:.1}", t.as_nanos() as f64 / 1000.0)
        })
    });
    println!("{name:<28}{arena:>10}{bumpalo:>10}{global:>10}");
}

macro_rules! compare {
    ($name:literal, $work:ident) => {{
        let mut arena = Arena::new();
        let ours = fastest(|| {
            $work(&arena);
            arena.reset();
        });
        let mut bump = bumpalo::Bump::new();
        let theirs = fastest(|| {
            $work(&bump);
            bump.reset();
        });
        row($name, [Some(ours), Some(theirs), None]);
    }};
    ($name:literal, $work:ident, global) => {{
        let mut arena = Arena::new();
        let ours = fastest(|| {
            $work(&arena);
            arena.reset();
        });
        let mut bump = bumpalo::Bump::new();
        let theirs = fastest(|| {
            $work(&bump);
            bump.reset();
        });
        let global = fastest(|| $work(Global));
        row($name, [Some(ours), Some(theirs), Some(global)]);
    }};
}

fn main() {
    println!(
        "{:<28}{:>10}{:>10}{:>10}",
        "µs", "arena", "bumpalo", "global"
    );
    // The global allocator would leak what these two never free.
    compare!("20000 small values", small);
    let typed_ours = {
        let mut arena = Arena::new();
        fastest(|| {
            for i in 0..ALLOCATIONS as u64 {
                black_box(arena.alloc_copy(i));
            }
            arena.reset();
        })
    };
    let typed_theirs = {
        let mut bump = bumpalo::Bump::new();
        fastest(|| {
            for i in 0..ALLOCATIONS as u64 {
                black_box(bump.alloc(i));
            }
            bump.reset();
        })
    };
    row(
        "20000 typed u64",
        [Some(typed_ours), Some(typed_theirs), None],
    );
    compare!("64 zeroed 16 KiB (reused)", zeroed);
    let fresh_ours = fastest(|| {
        let arena = Arena::with_config(ArenaConfig::parser());
        zeroed(&arena);
    });
    let fresh_theirs = fastest(|| {
        let bump = bumpalo::Bump::with_capacity(1 << 20);
        zeroed(&bump);
    });
    row(
        "64 zeroed 16 KiB (fresh)",
        [Some(fresh_ours), Some(fresh_theirs), None],
    );
    compare!("200 growing vectors", growing_vectors, global);
    compare!("20000 pushes", pushed_vector, global);
    compare!("map of 4000", map, global);
    compare!("2000 short-lived boxes", short_lived_boxes, global);
    let enter = fastest(|| {
        for _ in 0..1000 {
            scratch_small(|arena| black_box(arena.alloc_slice_fill(1u8, 64)[0]));
        }
    });
    let theirs = fastest(|| {
        for _ in 0..1000 {
            let bump = bumpalo::Bump::new();
            black_box(bump.alloc_slice_fill_copy(64, 1u8)[0]);
        }
    });
    row("1000 scratches", [Some(enter), Some(theirs), None]);
    // Situational case where plain `Box` wins: a single escaping heap value
    // that outlives the function (building in an arena + copying out adds a
    // scratch round-trip and extra copy over allocating directly on the heap).
    let escaping_arena = fastest(|| {
        for i in 0..1000u64 {
            let b: Box<[u64; 8]> = scratch_small(|arena| {
                let tmp = arena.alloc_copy([i; 8]);
                Box::new(*tmp)
            });
            black_box(b);
        }
    });
    let escaping_box = fastest(|| {
        for i in 0..1000u64 {
            black_box(Box::new([i; 8]));
        }
    });
    row(
        "1000 single escaping Box",
        [Some(escaping_arena), None, Some(escaping_box)],
    );
}
