//! Scratch arenas for short-lived containers.
//!
//! An [`Arena`] hands out memory by bumping a cursor through chunks of
//! anonymous, page-backed memory (`mmap` on Unix, `VirtualAlloc` on Windows,
//! through `memmap2`). Freeing is a no-op; [`Arena::reset`] rewinds the cursor
//! and keeps the pages, so the next job reuses memory that is already
//! committed instead of going back to the global allocator.
//!
//! It implements [`allocator_api2::alloc::Allocator`], so standard-shaped
//! containers work on stable Rust: [`Vec<T, &Arena>`](allocator_api2::vec::Vec).
//! The borrow checker keeps them from outliving the arena, which is what makes
//! reset safe.
//!
//! [`scratch`] lends the current thread a pooled arena for one call and resets
//! it afterwards, and the [`scratch`](macro@scratch) attribute does that for a
//! whole function, moving the `let` bindings marked `#[scratch]` onto it.
//!
//! Use it for per-frame or per-job temporaries (pose and skinning buffers,
//! projected vertices, evaluator work lists); keep results that outlive the
//! call in ordinary owned containers.
use allocator_api2::alloc::{AllocError, Allocator, Layout};
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;

// Lets the #[scratch] expansion name this crate from inside it too.
extern crate self as veyveytool_arena;

pub use allocator_api2::vec::Vec as AVec;
pub use veyveytool_arena_macros::scratch;

/// A vector whose buffer lives in an [`Arena`].
pub type ArenaVec<'a, T> = allocator_api2::vec::Vec<T, &'a Arena>;

/// Smallest chunk mapped for an arena (larger requests get their own chunk).
pub const CHUNK: usize = 1 << 20;

/// One mapping. Only raw pointers into it are ever formed while allocations
/// are live: no `&[u8]` / `&mut [u8]` over the whole chunk.
struct Chunk {
    _map: memmap2::MmapRaw,
    base: usize,
    len: usize,
}

/// A bump allocator over page-backed chunks. Not `Sync`: one thread at a time.
pub struct Arena {
    chunks: RefCell<Vec<Chunk>>,
    /// Index of the chunk being bumped and the offset inside it.
    current: Cell<usize>,
    offset: Cell<usize>,
}

impl Default for Arena {
    fn default() -> Self {
        Self::new()
    }
}

impl Arena {
    pub fn new() -> Self {
        Self {
            chunks: RefCell::new(Vec::new()),
            current: Cell::new(0),
            offset: Cell::new(0),
        }
    }

    /// Bytes mapped so far (address space; pages are committed on first touch).
    pub fn mapped(&self) -> usize {
        self.chunks.borrow().iter().map(|c| c.len).sum()
    }

    /// Rewinds the arena so its pages are reused. Taking `&mut self` proves no
    /// container still borrows it.
    pub fn reset(&mut self) {
        self.current.set(0);
        self.offset.set(0);
    }

    /// Base and length of the current chunk, if any.
    fn current_chunk(&self) -> Option<(usize, usize)> {
        let chunks = self.chunks.borrow();
        chunks.get(self.current.get()).map(|c| (c.base, c.len))
    }

    fn bump(&self, layout: Layout) -> Option<NonNull<[u8]>> {
        loop {
            let (base, len) = self.current_chunk()?;
            // Chunk-relative arithmetic: offsets never exceed `len`.
            let start = base.checked_add(self.offset.get())?;
            let aligned = start.checked_next_multiple_of(layout.align())? - base;
            if let Some(end) = aligned.checked_add(layout.size())
                && end <= len
            {
                self.offset.set(end);
                let ptr = NonNull::new((base + aligned) as *mut u8)?;
                return Some(NonNull::slice_from_raw_parts(ptr, layout.size()));
            }
            if self.current.get() + 1 < self.chunks.borrow().len() {
                // Reuse the next chunk kept from before a reset.
                self.current.set(self.current.get() + 1);
                self.offset.set(0);
            } else {
                return None;
            }
        }
    }

    fn add_chunk(&self, layout: Layout) -> Result<(), AllocError> {
        let size = layout
            .size()
            .checked_add(layout.align())
            .ok_or(AllocError)?
            .max(CHUNK)
            .checked_next_power_of_two()
            .ok_or(AllocError)?;
        let map: memmap2::MmapRaw = memmap2::MmapOptions::new()
            .len(size)
            .map_anon()
            .map_err(|_| AllocError)?
            .into();
        let chunk = Chunk {
            base: map.as_mut_ptr() as usize,
            len: map.len(),
            _map: map,
        };
        // Mappings never move when the list of handles reallocates; the list is
        // borrowed only briefly and never while calling out.
        let mut chunks = self.chunks.try_borrow_mut().map_err(|_| AllocError)?;
        chunks.push(chunk);
        self.current.set(chunks.len() - 1);
        self.offset.set(0);
        Ok(())
    }

    /// Whether `[ptr, ptr + size)` is the most recent allocation in the current chunk.
    fn is_last(&self, ptr: NonNull<u8>, size: usize) -> Option<(usize, usize)> {
        let (base, len) = self.current_chunk()?;
        let start = (ptr.as_ptr() as usize).checked_sub(base)?;
        (start < len && start.checked_add(size)? == self.offset.get()).then_some((start, len))
    }
}

// SAFETY: memory returned by `allocate` lies inside one live mapping, is
// disjoint from every other live allocation (the cursor only moves past it,
// and only the most recent block is ever given back or grown in place), and
// stays valid until the arena is reset (which needs `&mut Arena`, so no
// allocation can be alive) or dropped. Mappings never move. Only raw pointers
// into mappings are created.
unsafe impl Allocator for &Arena {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        if layout.size() == 0 {
            let dangling = NonNull::new(layout.align() as *mut u8).ok_or(AllocError)?;
            return Ok(NonNull::slice_from_raw_parts(dangling, 0));
        }
        match self.bump(layout) {
            Some(block) => Ok(block),
            None => {
                Arena::add_chunk(self, layout)?;
                self.bump(layout).ok_or(AllocError)
            }
        }
    }

    unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
        // Give back the most recent allocation (common for growing vectors).
        if layout.size() != 0
            && let Some((start, _)) = self.is_last(ptr, layout.size())
        {
            self.offset.set(start);
        }
    }

    unsafe fn grow(
        &self,
        ptr: NonNull<u8>,
        old: Layout,
        new: Layout,
    ) -> Result<NonNull<[u8]>, AllocError> {
        // Extend in place when this is the latest allocation and it still fits.
        if old.size() > 0
            && new.align() <= old.align()
            && let Some((start, len)) = self.is_last(ptr, old.size())
            && let Some(end) = start.checked_add(new.size())
            && end <= len
        {
            self.offset.set(end);
            return Ok(NonNull::slice_from_raw_parts(ptr, new.size()));
        }
        let block = self.allocate(new)?;
        // SAFETY: both blocks are valid for `old.size()` bytes and distinct
        // (the new block was bumped past the old one or lies in a new chunk).
        unsafe {
            std::ptr::copy_nonoverlapping(ptr.as_ptr(), block.as_ptr() as *mut u8, old.size());
            self.deallocate(ptr, old);
        }
        Ok(block)
    }
}

thread_local! {
    static POOL: RefCell<Vec<Arena>> = const { RefCell::new(Vec::new()) };
}

/// Runs `f` with a pooled arena for this thread and resets it afterwards, so
/// repeated calls reuse the same pages. Nested calls get their own arena.
pub fn scratch<R>(f: impl FnOnce(&Arena) -> R) -> R {
    let mut arena = POOL
        .with(|pool| pool.borrow_mut().pop())
        .unwrap_or_default();
    let result = f(&arena);
    arena.reset();
    POOL.with(|pool| pool.borrow_mut().push(arena));
    result
}

/// `iterator.collect_in(&arena)`: collect into an arena-backed vector.
pub trait CollectIn: Iterator + Sized {
    fn collect_in(self, arena: &Arena) -> ArenaVec<'_, Self::Item> {
        let mut out = ArenaVec::with_capacity_in(self.size_hint().0, arena);
        out.extend(self);
        out
    }
}

impl<I: Iterator> CollectIn for I {}

/// `vec![value; n]` in an arena.
pub fn filled<T: Clone>(arena: &Arena, value: T, n: usize) -> ArenaVec<'_, T> {
    let mut out = ArenaVec::with_capacity_in(n, arena);
    out.resize(n, value);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectors_grow_reset_and_reuse_pages() {
        let mut arena = Arena::new();
        {
            let mut v = ArenaVec::new_in(&arena);
            for i in 0..100_000u64 {
                v.push(i);
            }
            assert_eq!(v.iter().sum::<u64>(), 99_999 * 100_000 / 2);
            let w: ArenaVec<u32> = (0..10).collect_in(&arena);
            assert_eq!(w.len(), 10);
        }
        let mapped = arena.mapped();
        assert!(mapped >= 800_000);
        arena.reset();
        {
            let v = filled(&arena, 7u8, 500_000);
            assert!(v.iter().all(|b| *b == 7));
        }
        assert_eq!(arena.mapped(), mapped, "reset reuses the mapped pages");
    }

    #[test]
    fn alignment_and_large_requests() {
        let arena = Arena::new();
        let a: ArenaVec<u8> = (0..3u8).collect_in(&arena);
        let b: ArenaVec<u128> = (0..3u128).collect_in(&arena);
        assert_eq!(b.as_ptr() as usize % std::mem::align_of::<u128>(), 0);
        let big = filled(&arena, 1u8, 3 * CHUNK);
        assert_eq!(big.len(), 3 * CHUNK);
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

    #[scratch]
    fn sum_of_squares(n: u64) -> u64 {
        #[scratch]
        let squares: Vec<u64> = (0..n).map(|i| i * i).collect();
        #[scratch]
        let mut extra = Vec::with_capacity(4);
        extra.push(1u64);
        #[scratch]
        let zeros = vec![0u64; 16];
        squares.iter().sum::<u64>() + extra[0] + zeros.iter().sum::<u64>()
    }

    #[test]
    fn attribute_moves_marked_bindings_onto_the_scratch_arena() {
        assert_eq!(sum_of_squares(4), 1 + 4 + 9 + 1);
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
        assert_eq!(shadowing_the_generated_name_is_harmless(), 5);
    }

    #[test]
    fn freed_last_block_is_reused_and_growth_stays_in_place() {
        let arena = Arena::new();
        let mut v: ArenaVec<u8> = ArenaVec::with_capacity_in(16, &arena);
        let first = v.as_ptr();
        v.extend(std::iter::repeat_n(1u8, 4096));
        assert_eq!(v.as_ptr(), first, "the latest block grows in place");
        drop(v);
        let w: ArenaVec<u8> = ArenaVec::with_capacity_in(8, &arena);
        assert_eq!(w.as_ptr(), first, "the freed latest block is reused");
    }
}
