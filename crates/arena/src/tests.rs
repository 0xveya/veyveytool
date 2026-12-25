use super::*;
use std::fmt::Write as _;

fn chunks_of(size: usize, reset: ResetPolicy) -> Profile {
    Profile {
        first: size,
        largest: size,
        reset,
        ..Profile::SMALL
    }
}

#[test]
fn vectors_grow_reset_and_reuse_pages() {
    #[cfg(miri)]
    let (push_count, fill_count) = (512u64, 1024usize);
    #[cfg(not(miri))]
    let (push_count, fill_count) = (100_000u64, 500_000usize);
    let mut arena = if cfg!(miri) {
        Arena::with_profile(Profile::SMALL)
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
        Arena::with_profile(chunks_of(4096, ResetPolicy::KeepAll))
    } else {
        Arena::new()
    };
    let a: ArenaVec<u8> = (0..3u8).collect_in(&arena);
    let b: ArenaVec<u128> = (0..3u128).collect_in(&arena);
    assert_eq!(b.as_ptr() as usize % std::mem::align_of::<u128>(), 0);
    let big_len = if cfg!(miri) { 8192 } else { 3 << 20 };
    let big = filled(&arena, 1u8, big_len);
    assert_eq!(big.len(), big_len);
    assert_eq!(a.as_slice(), &[0, 1, 2]);
}

#[test]
fn scratch_pools_and_nests() {
    let outer = scratch_parser(|a| {
        let v: ArenaVec<u32> = (0..1000).collect_in(a);
        let inner = scratch_parser(|b| {
            let w: ArenaVec<u32> = (0..10).collect_in(b);
            w.iter().sum::<u32>()
        });
        v.iter().sum::<u32>() + inner
    });
    assert_eq!(outer, 499_500 + 45);
}

#[test]
fn unused_shared_arenas_are_released() {
    // Other tests borrow from the same pools, so it may take a few tries.
    let released = (0..1000).any(|_| {
        scratch_parser(|a| (0..1000u32).collect_in(a).len());
        release_idle();
        std::thread::sleep(std::time::Duration::from_millis(1));
        release_idle()
    });
    assert!(released);
    assert_eq!(scratch_streaming(|a| a.alloc_slice_zeroed::<u8>(9)[8]), 0);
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
fn reset_policies_trim_or_release_excess_chunks() {
    if cfg!(miri) {
        let mut arena = Arena::with_profile(chunks_of(4096, ResetPolicy::KeepUpTo(8192)));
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
    let mut arena = Arena::with_profile(Profile {
        largest: 1 << 20,
        reset: ResetPolicy::KeepUpTo(2 << 20),
        ..Profile::PARSER
    });
    {
        let _a = filled(&arena, 1u8, 900_000);
        let _b = filled(&arena, 2u8, 900_000);
        let _c = filled(&arena, 3u8, 900_000);
        let _d = filled(&arena, 4u8, 900_000);
    }
    assert!(arena.mapped() >= 4 << 20);
    arena.reset();
    assert!(arena.mapped() <= 2 << 20, "KeepUpTo trims trailing chunks");

    let mut streaming = Arena::with_profile(Profile::STREAMING);
    {
        let _big = filled(&streaming, 5u8, 20 << 20);
    }
    streaming.reset();
    let z = streaming.alloc_slice_zeroed::<u32>(256);
    assert!(z.iter().all(|&x| x == 0));
}

#[test]
fn one_big_allocation_is_not_kept_past_the_limit() {
    const KIB: usize = 1 << 10;
    for (reset, kept) in [
        (ResetPolicy::KeepUpTo(16 * KIB), 16 * KIB),
        (ResetPolicy::ReleasePagesAbove(16 * KIB), 64 * KIB),
    ] {
        let mut arena = Arena::with_profile(chunks_of(4 * KIB, reset));
        drop(filled(&arena, 1u8, 100 * KIB));
        assert!(arena.mapped() >= 100 * KIB);
        arena.reset();
        assert!(arena.mapped() <= kept, "{reset:?} keeps {}", arena.mapped());
        assert_eq!(*filled(&arena, 2u8, 100), [2; 100]);
    }
}

#[test]
fn allocate_zeroed_handles_fresh_and_dirty_regions() {
    let mut arena = if cfg!(miri) {
        Arena::with_profile(Profile::SMALL)
    } else {
        Arena::with_profile(Profile::FRAME)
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
fn strings_maps_sets_and_slices() {
    scratch_small(|a| {
        let mut s = a.string_with_capacity(32);
        write!(&mut s, "boss_{}", 2240).unwrap();
        assert_eq!(s.as_str(), "boss_2240");
        let interned = a.alloc_str(&s);
        assert_eq!(interned, "boss_2240");
        s.truncate(4);
        s.push('é');
        assert_eq!(s.into_str(), "bossé");
        assert_eq!(a.alloc_str(""), "");

        let mut map = a.map_with_capacity(8);
        map.insert(interned, 99u32);
        assert_eq!(map.get("boss_2240"), Some(&99));

        let mut set = a.set();
        set.insert(7u32);
        assert!(set.contains(&7));

        let filled = a.alloc_slice_fill(true, 3);
        assert_eq!(filled, [true; 3]);
    });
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
    let mut arena = Arena::with_profile(Profile::SMALL);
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

#[test]
#[should_panic(expected = "is_char_boundary")]
fn a_string_is_not_cut_inside_a_character() {
    scratch_small(|a| {
        let mut s = a.string_with_capacity(2);
        s.push('é');
        s.truncate(1);
    });
}

#[test]
#[cfg(not(miri))]
fn a_big_buffer_gets_a_chunk_that_fits() {
    let arena = Arena::with_profile(Profile::STREAMING);
    for _ in 0..3 {
        arena.alloc_slice_uninit::<u8>(65 << 20);
    }
    let first = Profile::STREAMING.first;
    let lens: Vec<usize> = arena
        .chunks
        .borrow()
        .iter()
        .map(|chunk| chunk.len)
        .collect();
    assert_eq!(lens.len(), 4);
    for len in &lens[1..] {
        assert!((65 << 20..=(65 << 20) + first).contains(len), "{lens:?}");
    }
}

#[test]
#[cfg(not(miri))]
fn released_pages_are_zeroed_again_when_asked_for() {
    let mut arena = Arena::with_profile(Profile::STREAMING);
    for _ in 0..3 {
        // The second chunk is past what stays in memory.
        for size in [4 << 20, 20 << 20] {
            let bytes = arena.alloc_slice_zeroed::<u8>(size);
            assert!(bytes.iter().all(|&byte| byte == 0));
            bytes.fill(0xaa);
        }
        arena.reset();
    }
}

#[test]
#[cfg(target_os = "linux")]
#[cfg(not(miri))]
fn only_a_chunk_that_was_used_is_released() {
    let mut arena = Arena::with_profile(Profile::STREAMING);
    let use_big_chunk = |arena: &mut Arena| {
        arena.alloc_slice_fill(1u8, 4 << 20);
        arena.alloc_slice_fill(1u8, 20 << 20);
        arena.reset();
    };
    use_big_chunk(&mut arena);
    // The second chunk is empty and zero now. Marked behind the arena's back,
    // it shows whether a reset gave its pages away once more.
    let mark = arena.chunks.borrow()[1].base;
    // SAFETY: the chunk is mapped and nothing else uses it.
    unsafe { mark.write(7) };
    arena.alloc_slice_fill(1u8, 100);
    arena.reset();
    assert_eq!(arena.chunks.borrow().len(), 2);
    // SAFETY: as above.
    assert_eq!(unsafe { mark.read() }, 7, "left alone");
    use_big_chunk(&mut arena);
    // SAFETY: as above.
    assert_eq!(unsafe { mark.read() }, 0, "released after it was used");
}

#[test]
#[cfg(windows)]
fn windows_takes_the_pages_of_a_mapping_back() {
    use windows_sys::Win32::System::Memory::DiscardVirtualMemory;
    let chunk = Chunk::new_mmap(1 << 20).unwrap();
    // SAFETY: the mapping is alive and nothing else uses it.
    let error = unsafe {
        chunk.base.write_bytes(1, chunk.len);
        DiscardVirtualMemory(chunk.base.as_ptr().cast(), chunk.len)
    };
    assert_eq!(error, 0);
}
