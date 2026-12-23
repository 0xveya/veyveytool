use super::*;
use std::fmt::Write as _;

#[test]
fn vectors_grow_reset_and_reuse_pages() {
    #[cfg(miri)]
    let (push_count, fill_count) = (512u64, 1024usize);
    #[cfg(not(miri))]
    let (push_count, fill_count) = (100_000u64, 500_000usize);
    let mut arena = if cfg!(miri) {
        Arena::with_config(ArenaConfig::small())
    } else {
        Arena::new()
    };
    {
        let mut v = ArenaVec::new_in(&arena);
        for i in 0..push_count {
            v.push(i);
        }
        assert_eq!(v.iter().sum::<u64>(), (push_count - 1) * push_count / 2);
        let w: ArenaVec<u32> = (0..10).collect_in(&arena);
        assert_eq!(w.len(), 10);
    }
    let mapped = arena.mapped();
    assert!(mapped >= (push_count as usize) * 8);
    arena.reset();
    {
        let v = filled(&arena, 7u8, fill_count);
        assert!(v.iter().all(|b| *b == 7));
    }
    assert_eq!(arena.mapped(), mapped, "reset reuses the mapped pages");
}

#[test]
fn alignment_and_large_requests() {
    let arena = if cfg!(miri) {
        Arena::with_config(ArenaConfig::small().fixed_chunk(4096))
    } else {
        Arena::new()
    };
    let a: ArenaVec<u8> = (0..3u8).collect_in(&arena);
    let b: ArenaVec<u128> = (0..3u128).collect_in(&arena);
    assert_eq!(b.as_ptr() as usize % std::mem::align_of::<u128>(), 0);
    let big_len = if cfg!(miri) { 8192 } else { 3 * CHUNK };
    let big = filled(&arena, 1u8, big_len);
    assert_eq!(big.len(), big_len);
    assert_eq!(a.as_slice(), &[0, 1, 2]);
}

#[test]
fn scratch_pools_and_nests() {
    let outer = scratch(|a| {
        let v: ArenaVec<u32> = (0..1000).collect_in(a);
        let inner = scratch(|b| {
            let w: ArenaVec<u32> = (0..10).collect_in(b);
            w.iter().sum::<u32>()
        });
        v.iter().sum::<u32>() + inner
    });
    assert_eq!(outer, 499_500 + 45);
}

#[test]
fn scratch_is_panic_safe_and_returns_arena_to_pool() {
    let _ = std::panic::catch_unwind(|| {
        scratch_small(|a| {
            let _v = filled(a, 1u8, 1024);
            panic!("boom");
        });
    });
    let ok = scratch_small(|a| {
        assert_eq!(a.used(), 0, "arena was reset on unwind");
        assert!(a.mapped() >= 64 << 10, "arena was returned to pool");
        42
    });
    assert_eq!(ok, 42);
}

#[test]
fn mark_and_rewind_reclaim_space() {
    let mut arena = Arena::with_config(ArenaConfig::small());
    let _ = arena.alloc_slice_fill(1u8, 128);
    let m = arena.mark();
    let _ = arena.alloc_slice_fill(2u8, 4096);
    assert!(arena.used() >= 4096);
    arena.rewind(m);
    assert!(arena.used() < 512);
}

#[test]
fn reset_policies_trim_or_release_excess_chunks() {
    if cfg!(miri) {
        let mut arena = Arena::with_config(
            ArenaConfig::small()
                .fixed_chunk(4096)
                .reset_policy(ResetPolicy::KeepUpTo(8192)),
        );
        {
            let _a = filled(&arena, 1u8, 3500);
            let _b = filled(&arena, 2u8, 3500);
            let _c = filled(&arena, 3u8, 3500);
            let _d = filled(&arena, 4u8, 3500);
        }
        assert!(arena.mapped() >= 16_384);
        arena.reset();
        assert!(arena.mapped() <= 8192, "KeepUpTo trims trailing chunks");
        return;
    }
    let mut arena = Arena::with_config(
        ArenaConfig::parser()
            .fixed_chunk(1 << 20)
            .reset_policy(ResetPolicy::KeepUpTo(2 << 20)),
    );
    {
        let _a = filled(&arena, 1u8, 900_000);
        let _b = filled(&arena, 2u8, 900_000);
        let _c = filled(&arena, 3u8, 900_000);
        let _d = filled(&arena, 4u8, 900_000);
    }
    assert!(arena.mapped() >= 4 << 20);
    arena.reset();
    assert!(arena.mapped() <= 2 << 20, "KeepUpTo trims trailing chunks");

    let mut streaming = Arena::with_config(ArenaConfig::streaming());
    {
        let _big = filled(&streaming, 5u8, 20 << 20);
    }
    streaming.reset();
    let z = streaming.alloc_slice_zeroed::<u32>(256);
    assert!(z.iter().all(|&x| x == 0));
}

#[test]
fn allocate_zeroed_handles_fresh_and_dirty_regions() {
    let mut arena = if cfg!(miri) {
        Arena::with_config(ArenaConfig::small())
    } else {
        Arena::with_config(ArenaConfig::frame())
    };
    {
        let dirty = arena.alloc_slice_fill(0xAAu8, 4096);
        assert!(dirty.iter().all(|&b| b == 0xAA));
    }
    arena.reset();
    {
        // Overlaps dirty 4096 bytes AND extends into fresh OS-zeroed bytes.
        let z = arena.alloc_slice_zeroed::<u8>(8192);
        assert!(z.iter().all(|&b| b == 0));
    }
}

#[test]
fn arena_string_map_set_box_and_slices() {
    scratch_small(|a| {
        let mut s = a.string_with_capacity(32);
        write!(&mut s, "boss_{}", 2240).unwrap();
        assert_eq!(s, "boss_2240");
        let interned = a.alloc_str(&s);
        assert_eq!(interned, "boss_2240");

        let mut map = a.map_with_capacity(8);
        map.insert(interned, 99u32);
        assert_eq!(map.get("boss_2240"), Some(&99));

        let mut set = a.set_with_capacity(8);
        set.insert(7u32);
        assert!(set.contains(&7));

        let boxed = a.alloc_box(String::from("dropped cleanly"));
        assert_eq!(&*boxed, "dropped cleanly");

        let copied = a.alloc_slice_copy(&[10u32, 20, 30]);
        assert_eq!(copied, &[10, 20, 30]);
    });
}

#[scratch]
fn sum_of_squares(n: u64) -> u64 {
    #[scratch]
    let squares: Vec<u64> = (0..n).map(|i| i * i).collect();
    #[scratch]
    let mut extra = Vec::with_capacity(4);
    extra.push(1u64);
    #[scratch]
    let zeros = vec![0u64; 16];
    #[scratch]
    let list = vec![10u64, 20, 30];
    squares.iter().sum::<u64>() + extra[0] + zeros.iter().sum::<u64>() + list.iter().sum::<u64>()
}

#[test]
fn attribute_moves_marked_bindings_onto_the_scratch_arena() {
    assert_eq!(sum_of_squares(4), 1 + 4 + 9 + 1 + 60);
}

#[scratch(small, arena = a)]
fn named_arena_and_containers(label: &str) -> usize {
    #[scratch]
    let mut map = HashMap::with_capacity(4);
    map.insert(label, 1usize);
    #[scratch]
    let mut s = String::with_capacity(16);
    s.push_str(label);
    let extra = a.alloc_slice_copy(&[1usize, 2, 3]);
    map[label] + s.len() + extra.len()
}

#[test]
fn attribute_supports_profiles_named_arena_and_maps() {
    assert_eq!(named_arena_and_containers("ds1"), 1 + 3 + 3);
}

#[scratch]
fn turbofish_keeps_its_type() -> usize {
    #[scratch]
    let mut v = Vec::<u64>::new();
    v.push(42);
    #[scratch]
    let w = Vec::<u16>::with_capacity(3);
    #[scratch]
    let c = (0..3).collect::<Vec<u64>>();
    std::mem::size_of_val(&v[0]) + w.capacity().min(3) + std::mem::size_of_val(&c[0])
}

#[scratch]
fn opaque(n: u32) -> impl Iterator<Item = u32> {
    #[scratch]
    let total: Vec<u32> = (0..n).collect();
    let sum = total.iter().sum::<u32>();
    std::iter::once(sum)
}

#[scratch]
fn returns_borrowed(items: &[u32]) -> Option<&u32> {
    #[scratch]
    let idx: Vec<usize> = (0..items.len()).collect();
    idx.first().map(|&i| &items[i])
}

#[scratch]
fn shadowing_the_generated_name_is_harmless() -> usize {
    let __veyveytool_scratch = 5usize;
    #[scratch]
    let v = vec![1u8; __veyveytool_scratch];
    v.len()
}

#[test]
fn macro_edge_cases() {
    assert_eq!(turbofish_keeps_its_type(), 8 + 3 + 8);
    assert_eq!(opaque(4).collect::<Vec<_>>(), [6]);
    assert_eq!(returns_borrowed(&[7, 8]), Some(&7));
    assert_eq!(shadowing_the_generated_name_is_harmless(), 5);
}

#[test]
fn freed_last_block_is_reused_and_growth_and_shrink_stay_in_place() {
    let arena = Arena::new();
    let mut v: ArenaVec<u8> = ArenaVec::with_capacity_in(16, &arena);
    let first = v.as_ptr();
    v.extend(std::iter::repeat_n(1u8, 4096));
    assert_eq!(v.as_ptr(), first, "the latest block grows in place");
    v.truncate(32);
    v.shrink_to_fit();
    assert_eq!(v.as_ptr(), first, "shrinking stays in place");
    drop(v);
    let w: ArenaVec<u8> = ArenaVec::with_capacity_in(8, &arena);
    assert_eq!(w.as_ptr(), first, "the freed latest block is reused");
}

#[test]
fn uninit_slice_is_aligned_and_writable() {
    #[repr(C, align(64))]
    struct Line([u8; 64]);
    let check = |a: &Arena| {
        let lines = a.alloc_slice_uninit::<Line>(3);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines.as_ptr() as usize % 64, 0);
        let first = lines[0].write(Line([7; 64]));
        assert_eq!(first.0[63], 7);
        assert!(a.alloc_slice_uninit::<Line>(0).is_empty());
    };
    if cfg!(miri) {
        scratch_small(check);
    } else {
        scratch_frame(check);
    }
}

#[test]
fn grow_zeroed_and_non_last_deallocate() {
    let mut arena = Arena::with_config(ArenaConfig::small());
    let first = arena.alloc_slice_fill(0xBBu8, 128);
    assert_eq!(first[0], 0xBB);
    let _ = first;
    arena.reset();
    // Grow in place across dirty and fresh bytes, and exercise non-last dealloc.
    let layout_small = Layout::from_size_align(32, 8).unwrap();
    let layout_big = Layout::from_size_align(256, 8).unwrap();
    let p1 = (&arena).allocate_zeroed(layout_small).unwrap().cast();
    // SAFETY: `p1` is a live allocation from `arena` with `layout_small`.
    let p1 = unsafe { (&arena).grow_zeroed(p1, layout_small, layout_big).unwrap() };
    // SAFETY: `p1` is valid and zeroed for `layout_big.size()` bytes.
    assert!(unsafe { p1.as_ref() }.iter().all(|&b| b == 0));
    let p2 = (&arena).allocate(layout_small).unwrap().cast();
    // Deallocating a non-last block is a no-op; deallocating the last rewinds.
    // SAFETY: `p1` and `p2` are live allocations from `arena`.
    unsafe {
        (&arena).deallocate(p1.cast(), layout_big);
        (&arena).deallocate(p2, layout_small);
    }
}
