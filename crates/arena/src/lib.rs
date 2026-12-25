//! Bump arenas for short-lived containers, with a profile for each kind of work.
//!
//! [`scratch_small`], [`scratch_parser`], [`scratch_streaming`] and
//! [`scratch_frame`] lend an [`Arena`] from a pool, set up for that use: how big
//! its chunks are, where they come from and what a reset keeps. The small ones
//! belong to each thread. The big ones are shared by all of them, and
//! [`release_idle`] frees those that aren't needed any more.
//!
//! An allocation in the active chunk aligns the cursor, compares it with the
//! end and stores it. The latest allocation grows, shrinks and is freed in
//! place. Zeroed memory is only cleared where the chunk was written before,
//! because pages fresh from the system are zero already.

use allocator_api2::alloc::{AllocError, Allocator, Layout};
use std::cell::{Cell, RefCell};
use std::fmt;
use std::mem::MaybeUninit;
use std::ops::Deref;
use std::ptr::NonNull;

pub use rustc_hash::FxBuildHasher;

/// A vector whose buffer lives in an [`Arena`].
pub type ArenaVec<'a, T> = allocator_api2::vec::Vec<T, &'a Arena>;

/// A hash map whose table lives in an [`Arena`], defaulting to fast [`FxBuildHasher`].
pub type ArenaHashMap<'a, K, V, S = FxBuildHasher> = hashbrown::HashMap<K, V, S, &'a Arena>;

/// A hash set whose table lives in an [`Arena`], defaulting to fast [`FxBuildHasher`].
pub type ArenaHashSet<'a, T, S = FxBuildHasher> = hashbrown::HashSet<T, S, &'a Arena>;

/// Marker trait for `Copy` types for which an all-zero bit pattern is valid.
///
/// # Safety
/// Implementors must guarantee that `core::mem::zeroed::<Self>()` is a valid value.
pub unsafe trait Zeroable: Copy {}

macro_rules! impl_zeroable {
    ($($t:ty),* $(,)?) => {
        $(
            // SAFETY: zero is a value of every number type.
            unsafe impl Zeroable for $t {}
        )*
    };
}

impl_zeroable!(
    u8, i8, u16, i16, u32, i32, u64, i64, u128, i128, usize, isize, f32, f64
);
// SAFETY: an array of valid values is valid.
unsafe impl<T: Zeroable, const N: usize> Zeroable for [T; N] {}

/// Where an [`Arena`]'s chunks come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backing {
    /// Anonymous OS page mappings (`mmap` / `VirtualAlloc`). OS-zeroed and lazy-committed.
    Mmap,
    /// Global allocator aligned blocks. Avoids `mmap`/`munmap` syscalls for small chunks.
    Heap,
}

/// What [`Arena::reset`] does with chunks mapped beyond the first one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResetPolicy {
    /// Keep every chunk mapped and resident for maximum reuse speed.
    KeepAll,
    /// Unmap/free trailing chunks once total retained bytes exceed this cap (always keeps chunk 0).
    KeepUpTo(usize),
    /// Keep mappings up to `4 × cap` and drop those beyond. The memory of mapped chunks beyond
    /// `cap` goes back to the OS (`MADV_DONTNEED`, `DiscardVirtualMemory` on Windows).
    ReleasePagesAbove(usize),
}

/// How an [`Arena`] behaves, one for each kind of work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Profile {
    backing: Backing,
    /// Size of the first chunk. Each one after it is twice as big.
    first: usize,
    /// Chunks only get bigger than this for an allocation that needs it.
    largest: usize,
    reset: ResetPolicy,
}

impl Profile {
    /// Many short parses: no system calls for small chunks.
    const SMALL: Self = Self {
        backing: Backing::Heap,
        first: 64 << 10,
        largest: 1 << 20,
        reset: ResetPolicy::KeepUpTo(1 << 20),
    };
    /// Whole game files.
    const PARSER: Self = Self {
        backing: Backing::Mmap,
        first: 1 << 20,
        largest: 16 << 20,
        reset: ResetPolicy::KeepUpTo(16 << 20),
    };
    /// Archives: big buffers whose memory isn't held until the next one.
    const STREAMING: Self = Self {
        backing: Backing::Mmap,
        first: 4 << 20,
        largest: 64 << 20,
        reset: ResetPolicy::ReleasePagesAbove(16 << 20),
    };
    /// The same work every frame, on pages that stay warm.
    const FRAME: Self = Self {
        backing: Backing::Mmap,
        first: 1 << 20,
        largest: 8 << 20,
        reset: ResetPolicy::KeepAll,
    };
}

/// Backing storage for one chunk. Only raw pointers into it are ever formed while
/// allocations are live: no `&[u8]` / `&mut [u8]` over the whole chunk.
enum Storage {
    #[allow(dead_code)]
    Mmap(memmap2::MmapRaw),
    Heap {
        ptr: NonNull<u8>,
        layout: Layout,
    },
}

impl Drop for Storage {
    fn drop(&mut self) {
        if let Storage::Heap { ptr, layout } = *self {
            // SAFETY: allocated with `std::alloc::alloc(layout)` in `Chunk::new_heap`.
            unsafe { std::alloc::dealloc(ptr.as_ptr(), layout) };
        }
    }
}

struct Chunk {
    _storage: Storage,
    base: NonNull<u8>,
    len: usize,
    /// Memory from this address on hasn't been written since it came from the
    /// OS (so it is already zero). For heap chunks this starts at `base + len`,
    /// meaning every byte must be zeroed on `allocate_zeroed`. Up to date while
    /// the chunk isn't the active one.
    high_water: usize,
}

impl Chunk {
    fn new_mmap(size: usize) -> Result<Self, AllocError> {
        let map: memmap2::MmapRaw = memmap2::MmapOptions::new()
            .len(size)
            .map_anon()
            .map_err(|_| AllocError)?
            .into();
        let base = NonNull::new(map.as_mut_ptr()).ok_or(AllocError)?;
        let len = map.len();
        Ok(Self {
            _storage: Storage::Mmap(map),
            base,
            len,
            high_water: base.addr().get(),
        })
    }

    fn new_heap(size: usize, align: usize) -> Result<Self, AllocError> {
        let align = align.max(64);
        let layout = Layout::from_size_align(size, align).map_err(|_| AllocError)?;
        // SAFETY: `size > 0` and `align` is a power of two >= 64.
        let raw = unsafe { std::alloc::alloc(layout) };
        let ptr = NonNull::new(raw).ok_or(AllocError)?;
        Ok(Self {
            _storage: Storage::Heap { ptr, layout },
            base: ptr,
            len: size,
            high_water: ptr.addr().get() + size,
        })
    }

    fn end(&self) -> usize {
        self.base.addr().get() + self.len
    }

    /// Gives the memory that was written back to the OS.
    fn release_pages(&mut self) {
        const PAGES: usize = 64 << 10;
        let written = self.high_water - self.base.addr().get();
        let written = written.next_multiple_of(PAGES).min(self.len);
        if written == 0 {
            return;
        }
        if let Storage::Mmap(_) = &self._storage {
            #[cfg(unix)]
            {
                // SAFETY: `base..base+written` is in a live anonymous private mapping
                // and no references into it exist (called only from `&mut Arena`).
                let rc = unsafe {
                    libc::madvise(self.base.as_ptr().cast(), written, libc::MADV_DONTNEED)
                };
                if rc == 0 {
                    self.high_water = self.base.addr().get();
                }
            }
            // The pages may keep what they hold, so `high_water` stays.
            #[cfg(windows)]
            // SAFETY: `base..base+written` is in a live committed mapping of the
            // paging file and no references into it exist.
            unsafe {
                use windows_sys::Win32::System::Memory;
                Memory::DiscardVirtualMemory(self.base.as_ptr().cast(), written);
            }
        }
    }
}

/// A bump allocator.
///
/// Not `Sync`: use one per thread, or the [`scratch`] pools.
pub struct Arena {
    // Hot allocation fields packed first (one cache line):
    // `cursor` carries the active chunk's provenance (null when no chunk is
    // mapped, with `end == 0` so every non-empty allocation goes to `bump_slow`).
    cursor: Cell<*mut u8>,
    end: Cell<usize>,
    base: Cell<NonNull<u8>>,
    /// [`Chunk::high_water`] as of the last time the cursor moved back (or
    /// `end` for heap chunks). Memory at or above `max(high_water, cursor)` is
    /// untouched OS-zeroed memory.
    high_water: Cell<usize>,
    current: Cell<usize>,
    /// Bytes used in the chunks before the active one.
    earlier: Cell<usize>,
    profile: Profile,
    chunks: RefCell<Vec<Chunk>>,
}

// SAFETY: an arena owns its chunks, and nothing in it belongs to a thread. It
// can only move while nothing borrows from it.
unsafe impl Send for Arena {}

impl Default for Arena {
    fn default() -> Self {
        Self::new()
    }
}

impl Arena {
    /// An arena of its own, set up like those of [`scratch_parser`].
    pub fn new() -> Self {
        Self::with_profile(Profile::PARSER)
    }

    fn with_profile(profile: Profile) -> Self {
        Self {
            cursor: Cell::new(std::ptr::null_mut()),
            end: Cell::new(0),
            base: Cell::new(NonNull::dangling()),
            high_water: Cell::new(0),
            current: Cell::new(0),
            earlier: Cell::new(0),
            profile,
            chunks: RefCell::new(Vec::new()),
        }
    }

    /// Bytes mapped or heap-reserved across all chunks so far.
    #[cfg(test)]
    fn mapped(&self) -> usize {
        self.chunks.borrow().iter().map(|c| c.len).sum()
    }

    /// Bytes in use, including the gaps that alignment leaves.
    #[cfg(test)]
    fn used(&self) -> usize {
        self.earlier.get() + self.used_here()
    }

    /// Bytes in use in the active chunk.
    #[inline]
    fn used_here(&self) -> usize {
        // Without a chunk the cursor is null (0), below the dangling base.
        self.cursor
            .get()
            .addr()
            .saturating_sub(self.base.get().addr().get())
    }

    /// Rewinds the arena and keeps what its profile says.
    /// Taking `&mut self` proves no container still borrows it.
    #[inline(always)]
    pub fn reset(&mut self) {
        // Fast path: only the first chunk was used (almost every reset). Any
        // others have been trimmed and released since they last were. Avoids
        // the `RefCell` and the chunk metadata. `end` is 0 without a chunk.
        if self.current.get() == 0 && self.end.get() != 0 {
            let base = self.base.get();
            let cur_addr = self.cursor.get().addr();
            if cur_addr > self.high_water.get() {
                self.high_water.set(cur_addr);
            }
            self.cursor.set(base.as_ptr());
            return;
        }
        self.reset_slow();
    }

    #[cold]
    #[inline(never)]
    fn reset_slow(&mut self) {
        let current = self.current.get();
        let written = self.high_water.get().max(self.cursor.get().addr());
        self.earlier.set(0);

        let chunks = self.chunks.get_mut();
        if let Some(chunk) = chunks.get_mut(current) {
            chunk.high_water = written;
        }
        if chunks.is_empty() {
            return;
        }

        match self.profile.reset {
            ResetPolicy::KeepAll => {}
            ResetPolicy::KeepUpTo(cap) => {
                let mut kept = chunks[0].len;
                let mut keep_count = 1usize;
                for c in &chunks[1..] {
                    if kept.saturating_add(c.len) <= cap {
                        kept += c.len;
                        keep_count += 1;
                    } else {
                        break;
                    }
                }
                chunks.truncate(keep_count);
            }
            ResetPolicy::ReleasePagesAbove(cap) => {
                let hard_cap = cap.saturating_mul(4).max(cap);
                let mut total = chunks[0].len;
                let mut keep_count = 1usize;
                for (index, c) in chunks.iter_mut().enumerate().skip(1) {
                    if total.saturating_add(c.len) > hard_cap {
                        break;
                    }
                    total += c.len;
                    // Chunks after the active one weren't used since the last time.
                    if total > cap && index <= current {
                        c.release_pages();
                    }
                    keep_count += 1;
                }
                chunks.truncate(keep_count);
            }
        }

        let first = &chunks[0];
        self.current.set(0);
        self.base.set(first.base);
        self.cursor.set(first.base.as_ptr());
        self.end.set(first.end());
        self.high_water.set(first.high_water);
    }

    /// Stores how much of the active chunk was written.
    fn leave_chunk(&self) {
        if let Some(chunk) = self.chunks.borrow_mut().get_mut(self.current.get()) {
            chunk.high_water = self.high_water.get().max(self.cursor.get().addr());
        }
    }

    /// Makes the chunk at `index` the active one, from its start. `false` if
    /// there is none.
    fn enter_chunk(&self, index: usize) -> bool {
        let chunks = self.chunks.borrow();
        let Some(chunk) = chunks.get(index) else {
            return false;
        };
        self.current.set(index);
        self.base.set(chunk.base);
        self.cursor.set(chunk.base.as_ptr());
        self.end.set(chunk.end());
        self.high_water.set(chunk.high_water);
        true
    }

    /// Room for `layout` in the active chunk. Caller must ensure `layout.size() != 0`.
    #[inline(always)]
    fn bump_fast_ptr(&self, layout: Layout) -> Option<NonNull<u8>> {
        let cur = self.cursor.get();
        let addr = cur.addr();
        let mask = layout.align() - 1;
        #[cfg(target_pointer_width = "64")]
        let (start, next) = {
            // On 64-bit, user addresses are `< 2^57` and `Layout` enforces
            // `align <= 2^62` and `size + mask <= isize::MAX`, so neither
            // addition can wrap.
            let start = (addr + mask) & !mask;
            let next = start + layout.size();
            if next > self.end.get() {
                return None;
            }
            (start, next)
        };
        #[cfg(not(target_pointer_width = "64"))]
        let (start, next) = {
            let pad = addr.wrapping_neg() & mask;
            let total = layout.size() + pad;
            if total > self.end.get().wrapping_sub(addr) {
                return None;
            }
            (addr + pad, addr + total)
        };
        self.cursor.set(cur.with_addr(next));
        // SAFETY: `layout.size() > 0` and `next <= end`, so a chunk is active
        // (`end > addr >= base > 0`) and `[start, next)` lies inside it with
        // `cur`'s provenance.
        Some(unsafe { NonNull::new_unchecked(cur.with_addr(start)) })
    }

    /// Room for `layout` in the active chunk. Caller must ensure `layout.size() != 0`.
    #[inline(always)]
    fn bump_fast(&self, layout: Layout) -> Option<NonNull<[u8]>> {
        let ptr = self.bump_fast_ptr(layout)?;
        Some(NonNull::slice_from_raw_parts(ptr, layout.size()))
    }

    #[inline(always)]
    fn alloc_raw(&self, layout: Layout) -> NonNull<u8> {
        if layout.size() == 0 {
            return layout.dangling_ptr();
        }
        match self.bump_fast_ptr(layout) {
            Some(ptr) => ptr,
            None => self
                .bump_slow(layout)
                .expect("arena allocation failed")
                .cast(),
        }
    }

    #[cold]
    #[inline(never)]
    fn bump_slow(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        // A reset may have kept chunks after this one.
        loop {
            let used = self.used_here();
            self.leave_chunk();
            if !self.enter_chunk(self.current.get() + 1) {
                break;
            }
            self.earlier.set(self.earlier.get() + used);
            if let Some(block) = self.bump_fast(layout) {
                return Ok(block);
            }
        }
        self.add_chunk(layout)?;
        self.bump_fast(layout).ok_or(AllocError)
    }

    #[cold]
    #[inline(never)]
    fn add_chunk(&self, layout: Layout) -> Result<(), AllocError> {
        let Profile { first, largest, .. } = self.profile;
        if self.chunks.borrow().is_empty() && layout.size() > first {
            // A reset always keeps the first chunk, so that one isn't made for
            // an allocation that may be bigger than what is worth keeping.
            self.add_chunk(Layout::new::<u8>())?;
        }
        let last = self.chunks.borrow().last().map(|chunk| chunk.len);
        let target = last.map_or(first, |len| len.saturating_mul(2).min(largest));
        let needed = (layout.size().checked_add(layout.align())).ok_or(AllocError)?;
        // One big buffer gets a chunk that fits, with room for a few small ones.
        let size = if needed <= target {
            target
        } else {
            needed.checked_next_multiple_of(first).ok_or(AllocError)?
        };

        let chunk = match self.profile.backing {
            Backing::Mmap => Chunk::new_mmap(size)?,
            Backing::Heap => Chunk::new_heap(size, layout.align())?,
        };

        let used = self.used_here();
        self.leave_chunk();
        self.chunks.borrow_mut().push(chunk);
        let index = self.chunks.borrow().len() - 1;
        self.enter_chunk(index);
        self.earlier.set(self.earlier.get() + used);
        Ok(())
    }

    /// Gives back what's after `to` in the active chunk.
    #[inline(always)]
    fn move_back(&self, to: usize) {
        let cur = self.cursor.get();
        let cur_addr = cur.addr();
        if cur_addr > self.high_water.get() {
            self.high_water.set(cur_addr);
        }
        self.cursor.set(cur.with_addr(to));
    }

    /// Clears what may have been written before of `[start, end)`, the latest
    /// allocation or its new tail.
    #[inline(always)]
    fn zero(&self, start: NonNull<u8>, end: usize) {
        let from = start.addr().get();
        let dirty = self.high_water.get().min(end);
        if dirty > from {
            // SAFETY: the callers just allocated `[start, end)`.
            unsafe { start.write_bytes(0, dirty - from) };
        }
    }

    /// True if `[ptr, ptr + size)` is the latest allocation in the active chunk.
    #[inline(always)]
    fn is_last(&self, ptr: NonNull<u8>, size: usize) -> bool {
        let start = ptr.addr().get();
        // Check the cursor match first: it fails for every non-last block
        // without touching `self.base`.
        start.wrapping_add(size) == self.cursor.get().addr()
            && start >= self.base.get().addr().get()
    }

    #[inline(always)]
    fn grow_in_place(&self, ptr: NonNull<u8>, old: Layout, new: Layout) -> bool {
        let start = ptr.addr().get();
        let cur = self.cursor.get();
        let fits = old.size() != 0
            && new.align() <= old.align()
            && start.wrapping_add(old.size()) == cur.addr()
            && start >= self.base.get().addr().get()
            && new.size() <= self.end.get().wrapping_sub(start);
        if fits {
            self.cursor.set(cur.with_addr(start + new.size()));
        }
        fits
    }

    /// Allocates a slice of `len` copies of `value` in the arena.
    #[inline]
    #[allow(clippy::mut_from_ref)]
    pub fn alloc_slice_fill<T: Copy>(&self, value: T, len: usize) -> &mut [T] {
        if len == 0 {
            return &mut [];
        }
        let layout = Layout::array::<T>(len).expect("slice layout overflow");
        let dst = self.alloc_raw(layout).as_ptr().cast::<T>();
        // SAFETY: `dst` is valid and aligned for `len` elements of `T`, and all
        // of them are written before the slice over them exists.
        unsafe {
            for index in 0..len {
                dst.add(index).write(value);
            }
            std::slice::from_raw_parts_mut(dst, len)
        }
    }

    /// Allocates a zero-initialized slice of `len` elements in the arena.
    /// On untouched anonymous `mmap` pages this skips `memset` completely.
    #[inline]
    #[allow(clippy::mut_from_ref)]
    pub fn alloc_slice_zeroed<T: Zeroable>(&self, len: usize) -> &mut [T] {
        if len == 0 {
            return &mut [];
        }
        let layout = Layout::array::<T>(len).expect("slice layout overflow");
        let block = self
            .allocate_zeroed(layout)
            .expect("arena allocation failed");
        let dst = block.as_ptr() as *mut T;
        // SAFETY: `allocate_zeroed` guarantees all bytes are 0 and `T: Zeroable`
        // guarantees the all-zero bit pattern is a valid value of `T`.
        unsafe { std::slice::from_raw_parts_mut(dst, len) }
    }

    /// Allocates `len` uninitialized elements in the arena. Unlike
    /// [`alloc_slice_zeroed`](Self::alloc_slice_zeroed) this never touches the
    /// memory, so a buffer the caller fills itself costs only a cursor bump.
    #[inline]
    #[allow(clippy::mut_from_ref)]
    pub fn alloc_slice_uninit<T>(&self, len: usize) -> &mut [MaybeUninit<T>] {
        if len == 0 {
            return &mut [];
        }
        let layout = Layout::array::<T>(len).expect("slice layout overflow");
        let dst = self.alloc_raw(layout).as_ptr().cast::<MaybeUninit<T>>();
        // SAFETY: `dst` is aligned and valid for `len` elements; `MaybeUninit`
        // needs no initialization.
        unsafe { std::slice::from_raw_parts_mut(dst, len) }
    }

    /// Copies a string slice into the arena.
    #[inline]
    pub fn alloc_str(&self, s: &str) -> &str {
        if s.is_empty() {
            return "";
        }
        let dst = self.alloc_raw(Layout::for_value(s)).as_ptr();
        // SAFETY: `dst` is `s.len()` bytes of the arena, which `s` can't
        // overlap, and holds the UTF-8 of `s` once they are copied.
        unsafe {
            std::ptr::copy_nonoverlapping(s.as_ptr(), dst, s.len());
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(dst, s.len()))
        }
    }

    /// Creates an empty [`ArenaVec`] backed by this arena.
    #[inline]
    pub fn vec<T>(&self) -> ArenaVec<'_, T> {
        ArenaVec::new_in(self)
    }

    /// Creates an [`ArenaVec`] with pre-allocated capacity in this arena.
    #[inline]
    pub fn vec_with_capacity<T>(&self, capacity: usize) -> ArenaVec<'_, T> {
        ArenaVec::with_capacity_in(capacity, self)
    }

    /// Creates an [`ArenaString`] with pre-allocated byte capacity in this arena.
    #[inline]
    pub fn string_with_capacity(&self, capacity: usize) -> ArenaString<'_> {
        ArenaString::new(self.vec_with_capacity(capacity))
    }

    /// Creates an empty [`ArenaHashMap`] (with `FxBuildHasher`) backed by this arena.
    #[inline]
    pub fn map<K, V>(&self) -> ArenaHashMap<'_, K, V> {
        ArenaHashMap::with_hasher_in(FxBuildHasher, self)
    }

    /// Creates an [`ArenaHashMap`] with pre-allocated capacity in this arena.
    #[inline]
    pub fn map_with_capacity<K, V>(&self, capacity: usize) -> ArenaHashMap<'_, K, V> {
        ArenaHashMap::with_capacity_and_hasher_in(capacity, FxBuildHasher, self)
    }

    /// Creates an empty [`ArenaHashSet`] (with `FxBuildHasher`) backed by this arena.
    #[inline]
    pub fn set<T>(&self) -> ArenaHashSet<'_, T> {
        ArenaHashSet::with_hasher_in(FxBuildHasher, self)
    }
}

// SAFETY: memory returned by `allocate` lies inside one live mapping or heap block,
// is disjoint from every other live allocation (the cursor only moves past it,
// and only the most recent block is ever given back, shrunk, or grown in place), and
// stays valid until the arena is reset (which requires `&mut Arena`, proving no
// allocation is alive) or dropped. Chunk addresses never move when `chunks: Vec<Chunk>` grows.
unsafe impl Allocator for &Arena {
    #[inline(always)]
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        if layout.size() == 0 {
            return Ok(nothing(layout));
        }
        match self.bump_fast(layout) {
            Some(block) => Ok(block),
            None => self.bump_slow(layout),
        }
    }

    #[inline(always)]
    fn allocate_zeroed(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        let block = self.allocate(layout)?;
        if layout.size() != 0 {
            self.zero(block.cast(), self.cursor.get().addr());
        }
        Ok(block)
    }

    #[inline(always)]
    unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
        if layout.size() != 0 && self.is_last(ptr, layout.size()) {
            self.move_back(ptr.addr().get());
        }
    }

    #[inline]
    unsafe fn grow(
        &self,
        ptr: NonNull<u8>,
        old: Layout,
        new: Layout,
    ) -> Result<NonNull<[u8]>, AllocError> {
        if self.grow_in_place(ptr, old, new) {
            return Ok(NonNull::slice_from_raw_parts(ptr, new.size()));
        }
        let block = self.allocate(new)?;
        // SAFETY: the caller owns `ptr` with `old.size()` bytes, no more than
        // the new block has, and the new block overlaps no live one.
        unsafe { ptr.copy_to_nonoverlapping(block.cast(), old.size()) };
        Ok(block)
    }

    #[inline]
    unsafe fn grow_zeroed(
        &self,
        ptr: NonNull<u8>,
        old: Layout,
        new: Layout,
    ) -> Result<NonNull<[u8]>, AllocError> {
        if self.grow_in_place(ptr, old, new) {
            // SAFETY: the block now has `new.size()` bytes, at least `old.size()`.
            let tail = unsafe { ptr.add(old.size()) };
            self.zero(tail, self.cursor.get().addr());
            return Ok(NonNull::slice_from_raw_parts(ptr, new.size()));
        }
        let block = self.allocate_zeroed(new)?;
        // SAFETY: as in `grow`.
        unsafe { ptr.copy_to_nonoverlapping(block.cast(), old.size()) };
        Ok(block)
    }

    #[inline(always)]
    unsafe fn shrink(
        &self,
        ptr: NonNull<u8>,
        old: Layout,
        new: Layout,
    ) -> Result<NonNull<[u8]>, AllocError> {
        if new.align() > old.align() {
            let block = self.allocate(new)?;
            // SAFETY: as in `grow`, with `new.size()` the smaller size.
            unsafe { ptr.copy_to_nonoverlapping(block.cast(), new.size()) };
            return Ok(block);
        }
        if old.size() != 0 && self.is_last(ptr, old.size()) {
            self.move_back(ptr.addr().get() + new.size());
        }
        Ok(NonNull::slice_from_raw_parts(ptr, new.size()))
    }
}

/// An empty block.
#[inline(always)]
fn nothing(layout: Layout) -> NonNull<[u8]> {
    NonNull::slice_from_raw_parts(layout.dangling_ptr(), 0)
}

mod string;
pub use string::ArenaString;

mod scratch;
pub use scratch::{release_idle, scratch_frame, scratch_parser, scratch_small, scratch_streaming};

/// `iterator.collect_in(&arena)`: collect into an arena-backed vector.
pub trait CollectIn: Iterator + Sized {
    #[inline]
    fn collect_in(self, arena: &Arena) -> ArenaVec<'_, Self::Item> {
        let mut out = ArenaVec::with_capacity_in(self.size_hint().0, arena);
        out.extend(self);
        out
    }
}

impl<I: Iterator> CollectIn for I {}

/// `vec![value; n]` in an arena.
#[inline]
pub fn filled<T: Clone>(arena: &Arena, value: T, n: usize) -> ArenaVec<'_, T> {
    let mut out = ArenaVec::with_capacity_in(n, arena);
    out.resize(n, value);
    out
}

#[cfg(test)]
mod tests;
