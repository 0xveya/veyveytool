//! Fast, customizable bump arenas for short-lived containers and parsers on stable Rust.
//!
//! # Fast path
//! [`Arena`] caches the active chunk's `(cursor, base, end, high_water)` directly in
//! [`Cell`] fields, so bumping never touches a [`RefCell`] or chases chunk metadata.
//! Alignment uses bitmask arithmetic (no division), the latest allocation grows,
//! shrinks, and frees in place, and [`Allocator::allocate_zeroed`] skips `memset`
//! on untouched anonymous `mmap` pages.
//!
//! # Per-situation customization
//! Use [`ArenaConfig`] presets (or builder methods) to tune chunk sizing, backing
//! memory (`Mmap`, `Heap`, or `Auto`), geometric vs. fixed growth, and reset
//! retention (`KeepAll`, `KeepUpTo`, `ReleasePagesAbove` via `MADV_DONTNEED`):
//!
//! - [`ArenaConfig::small`] — 64 KiB heap-backed chunks, low overhead for small parsers
//! - [`ArenaConfig::parser`] — 1 MiB geometric mmap chunks, drops excess above 16 MiB
//! - [`ArenaConfig::streaming`] — 4 MiB geometric mmap chunks, advises OS to drop pages above 16 MiB
//! - [`ArenaConfig::frame`] — 1 MiB geometric mmap chunks, keeps pages warm for 60 FPS loops
//!
//! # Containers & ergonomics
//! - [`ArenaVec`], [`ArenaBox`], [`ArenaString`], [`ArenaHashMap`], [`ArenaHashSet`]
//! - Direct typed bump helpers: [`Arena::alloc_copy`], [`Arena::alloc_slice_copy`],
//!   [`Arena::alloc_slice_fill`], [`Arena::alloc_slice_zeroed`], [`Arena::alloc_str`]
//! - Panic-safe pooled scratch helpers: [`scratch`], [`scratch_small`], [`scratch_parser`],
//!   [`scratch_streaming`], [`scratch_frame`], [`scratch_with`]
//! - The [`#[scratch]`](macro@scratch) proc-macro attribute.

use allocator_api2::alloc::{AllocError, Allocator, Layout};
use std::cell::{Cell, RefCell};
use std::fmt;
use std::ops::Deref;
use std::ptr::NonNull;

// Lets the #[scratch] expansion name this crate from inside it too.
extern crate self as veyveytool_arena;

pub use allocator_api2::boxed::Box as ABox;
pub use allocator_api2::vec::Vec as AVec;
pub use hashbrown::HashMap as AHashMap;
pub use hashbrown::HashSet as AHashSet;
pub use rustc_hash::FxBuildHasher;
pub use veyveytool_arena_macros::scratch;

/// A vector whose buffer lives in an [`Arena`].
pub type ArenaVec<'a, T> = allocator_api2::vec::Vec<T, &'a Arena>;

/// A boxed value whose allocation lives in an [`Arena`] (runs `Drop` normally).
pub type ArenaBox<'a, T> = allocator_api2::boxed::Box<T, &'a Arena>;

/// A hash map whose table lives in an [`Arena`], defaulting to fast [`FxBuildHasher`].
pub type ArenaHashMap<'a, K, V, S = FxBuildHasher> = hashbrown::HashMap<K, V, S, &'a Arena>;

/// A hash set whose table lives in an [`Arena`], defaulting to fast [`FxBuildHasher`].
pub type ArenaHashSet<'a, T, S = FxBuildHasher> = hashbrown::HashSet<T, S, &'a Arena>;

/// Default minimum chunk size (1 MiB).
pub const CHUNK: usize = 1 << 20;

/// Marker trait for `Copy` types for which an all-zero bit pattern is valid.
///
/// # Safety
/// Implementors must guarantee that `core::mem::zeroed::<Self>()` is a valid value.
pub unsafe trait Zeroable: Copy {}

macro_rules! impl_zeroable {
    ($($t:ty),* $(,)?) => {
        $(unsafe impl Zeroable for $t {})*
    };
}

impl_zeroable!(
    u8, i8, u16, i16, u32, i32, u64, i64, u128, i128, usize, isize, f32, f64
);
unsafe impl<T: Zeroable, const N: usize> Zeroable for [T; N] {}

/// How an [`Arena`] obtains backing memory for chunks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backing {
    /// Anonymous OS page mappings (`mmap` / `VirtualAlloc`). OS-zeroed and lazy-committed.
    Mmap,
    /// Global allocator aligned blocks. Avoids `mmap`/`munmap` syscalls for small chunks.
    Heap,
    /// Uses `Heap` below `mmap_threshold` bytes and `Mmap` at or above it.
    Auto { mmap_threshold: usize },
}

/// How chunk sizes scale as an [`Arena`] needs additional chunks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Growth {
    /// Every new chunk is at least this many bytes (or larger if a single allocation needs more).
    Fixed(usize),
    /// Starts at `initial` and doubles on each added chunk up to `max`.
    Geometric { initial: usize, max: usize },
}

/// What [`Arena::reset`] does with chunks mapped beyond the first one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetPolicy {
    /// Keep every chunk mapped and resident for maximum reuse speed.
    KeepAll,
    /// Unmap/free trailing chunks once total retained bytes exceed this cap (always keeps chunk 0).
    KeepUpTo(usize),
    /// Keep mappings up to `4 × cap`, drop beyond that, and on Unix call `madvise(MADV_DONTNEED)`
    /// on mmap chunks beyond `cap` so physical RAM is returned to the OS without losing virtual reuse.
    ReleasePagesAbove(usize),
}

/// Per-situation configuration for an [`Arena`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArenaConfig {
    pub backing: Backing,
    pub growth: Growth,
    pub reset_policy: ResetPolicy,
}

impl Default for ArenaConfig {
    fn default() -> Self {
        Self::parser()
    }
}

impl ArenaConfig {
    /// Small, low-overhead arena (64 KiB geometric up to 1 MiB, heap-backed, keeps up to 1 MiB).
    /// Best for short-lived small parses (TAE, ESD, packfiles, small scratch tables).
    pub const fn small() -> Self {
        Self {
            backing: Backing::Heap,
            growth: Growth::Geometric {
                initial: 64 << 10,
                max: 1 << 20,
            },
            reset_policy: ResetPolicy::KeepUpTo(1 << 20),
        }
    }

    /// General-purpose format parser arena (1 MiB geometric up to 16 MiB, mmap-backed, keeps up to 16 MiB).
    /// Best for FLVER, Havok, Morpheme, PARAM, Lua, FXR parsing.
    pub const fn parser() -> Self {
        Self {
            backing: Backing::Mmap,
            growth: Growth::Geometric {
                initial: CHUNK,
                max: 16 << 20,
            },
            reset_policy: ResetPolicy::KeepUpTo(16 << 20),
        }
    }

    /// High-throughput streaming/decompression arena (4 MiB geometric up to 64 MiB, mmap-backed,
    /// releases physical pages above 16 MiB on reset). Best for BND/DCX/archive buffers.
    pub const fn streaming() -> Self {
        Self {
            backing: Backing::Mmap,
            growth: Growth::Geometric {
                initial: 4 << 20,
                max: 64 << 20,
            },
            reset_policy: ResetPolicy::ReleasePagesAbove(16 << 20),
        }
    }

    /// Per-frame real-time arena (1 MiB geometric up to 8 MiB, mmap-backed, keeps all pages warm).
    /// Best for 60 FPS skinning, projection, SFX particle playback.
    pub const fn frame() -> Self {
        Self {
            backing: Backing::Mmap,
            growth: Growth::Geometric {
                initial: CHUNK,
                max: 8 << 20,
            },
            reset_policy: ResetPolicy::KeepAll,
        }
    }

    pub const fn backing(mut self, backing: Backing) -> Self {
        self.backing = backing;
        self
    }

    pub const fn fixed_chunk(mut self, bytes: usize) -> Self {
        self.growth = Growth::Fixed(bytes);
        self
    }

    pub const fn geometric(mut self, initial: usize, max: usize) -> Self {
        self.growth = Growth::Geometric { initial, max };
        self
    }

    pub const fn reset_policy(mut self, reset_policy: ResetPolicy) -> Self {
        self.reset_policy = reset_policy;
        self
    }
}

/// Snapshot of an [`Arena`]'s memory usage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArenaStats {
    pub mapped_bytes: usize,
    pub used_bytes: usize,
    pub peak_bytes: usize,
    pub chunk_count: usize,
}

/// A saved position inside an [`Arena`], used with [`Arena::mark`] and [`Arena::rewind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    chunk: usize,
    cursor: usize,
    bytes_allocated: usize,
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
    base: usize,
    len: usize,
    /// True if freshly mapped (or `MADV_DONTNEED`-released) pages are guaranteed OS-zeroed.
    os_zeroed: bool,
    /// Highest offset ever written inside this chunk (`base..=base+len`).
    high_water: usize,
}

impl Chunk {
    fn new_mmap(size: usize) -> Result<Self, AllocError> {
        let map: memmap2::MmapRaw = memmap2::MmapOptions::new()
            .len(size)
            .map_anon()
            .map_err(|_| AllocError)?
            .into();
        let base = map.as_mut_ptr() as usize;
        let len = map.len();
        Ok(Self {
            _storage: Storage::Mmap(map),
            base,
            len,
            os_zeroed: true,
            high_water: base,
        })
    }

    fn new_heap(size: usize, align: usize) -> Result<Self, AllocError> {
        let align = align.max(64);
        let layout = Layout::from_size_align(size, align).map_err(|_| AllocError)?;
        // SAFETY: `size > 0` and `align` is a power of two >= 64.
        let raw = unsafe { std::alloc::alloc(layout) };
        let ptr = NonNull::new(raw).ok_or(AllocError)?;
        let base = ptr.as_ptr() as usize;
        Ok(Self {
            _storage: Storage::Heap { ptr, layout },
            base,
            len: size,
            os_zeroed: false,
            high_water: base + size,
        })
    }

    fn release_pages(&mut self) {
        if let Storage::Mmap(_) = &self._storage {
            #[cfg(unix)]
            {
                // SAFETY: `base..base+len` is a live anonymous private mapping and no
                // references into it exist (called only from `&mut Arena`).
                let rc = unsafe {
                    libc::madvise(
                        self.base as *mut libc::c_void,
                        self.len,
                        libc::MADV_DONTNEED,
                    )
                };
                if rc == 0 {
                    self.os_zeroed = true;
                    self.high_water = self.base;
                }
            }
        }
    }
}

/// A fast bump allocator with inline hot-path state and configurable backing/reset policies.
///
/// Not `Sync`: intended for single-thread or per-worker use (e.g. inside `rayon` workers or
/// thread-local [`scratch`] pools).
pub struct Arena {
    // Hot path: touched on every bump without borrowing `chunks`.
    cursor: Cell<usize>,
    base: Cell<usize>,
    end: Cell<usize>,
    high_water: Cell<usize>,
    os_zeroed: Cell<bool>,
    current: Cell<usize>,
    bytes_allocated: Cell<usize>,
    peak_bytes: Cell<usize>,
    config: ArenaConfig,
    // Cold path: touched only when switching/adding chunks or resetting.
    chunks: RefCell<Vec<Chunk>>,
}

impl Default for Arena {
    fn default() -> Self {
        Self::new()
    }
}

impl Arena {
    /// Creates an arena with [`ArenaConfig::default`] (`parser` profile).
    pub fn new() -> Self {
        Self::with_config(ArenaConfig::default())
    }

    /// Creates an arena with the given [`ArenaConfig`].
    pub fn with_config(config: ArenaConfig) -> Self {
        Self {
            cursor: Cell::new(0),
            base: Cell::new(0),
            end: Cell::new(0),
            high_water: Cell::new(0),
            os_zeroed: Cell::new(false),
            current: Cell::new(0),
            bytes_allocated: Cell::new(0),
            peak_bytes: Cell::new(0),
            config,
            chunks: RefCell::new(Vec::new()),
        }
    }

    /// Creates an arena pre-configured for at least `bytes` in its first chunk.
    pub fn with_capacity(bytes: usize) -> Self {
        let size = bytes.max(4096).next_power_of_two();
        let config = ArenaConfig::parser().geometric(size, size.max(16 << 20));
        let arena = Self::with_config(config);
        let _ = arena
            .add_chunk(Layout::from_size_align(bytes.max(1), 64).unwrap_or(Layout::new::<u8>()));
        arena
    }

    #[inline]
    pub fn config(&self) -> ArenaConfig {
        self.config
    }

    /// Bytes mapped or heap-reserved across all chunks so far.
    pub fn mapped(&self) -> usize {
        self.chunks.borrow().iter().map(|c| c.len).sum()
    }

    /// Bytes bumped since creation or last [`Arena::reset`].
    #[inline]
    pub fn used(&self) -> usize {
        self.bytes_allocated.get()
    }

    /// Detailed memory statistics for profiling and diagnostics.
    pub fn stats(&self) -> ArenaStats {
        let chunks = self.chunks.borrow();
        let used = self.bytes_allocated.get();
        ArenaStats {
            mapped_bytes: chunks.iter().map(|c| c.len).sum(),
            used_bytes: used,
            peak_bytes: self.peak_bytes.get().max(used),
            chunk_count: chunks.len(),
        }
    }

    /// Records the current position so it can be restored later with [`Arena::rewind`].
    /// Taking `&mut self` guarantees no live container borrows this arena.
    #[inline]
    pub fn mark(&mut self) -> Mark {
        Mark {
            chunk: self.current.get(),
            cursor: self.cursor.get(),
            bytes_allocated: self.bytes_allocated.get(),
        }
    }

    /// Rewinds the arena to a previous [`Mark`] without unmapping chunks.
    /// Taking `&mut self` proves no container still borrows allocations past `mark`.
    #[inline]
    pub fn rewind(&mut self, mark: Mark) {
        self.sync_current_high_water();
        let chunks = self.chunks.get_mut();
        if let Some(c) = chunks.get(mark.chunk) {
            self.current.set(mark.chunk);
            self.base.set(c.base);
            self.end.set(c.base + c.len);
            self.cursor.set(mark.cursor.clamp(c.base, c.base + c.len));
            self.high_water.set(c.high_water);
            self.os_zeroed.set(c.os_zeroed);
        } else {
            self.current.set(0);
            self.base.set(0);
            self.end.set(0);
            self.cursor.set(0);
            self.high_water.set(0);
            self.os_zeroed.set(false);
        }
        self.bytes_allocated.set(mark.bytes_allocated);
    }

    /// Rewinds the arena and applies its configured [`ResetPolicy`].
    /// Taking `&mut self` proves no container still borrows it.
    pub fn reset(&mut self) {
        self.sync_current_high_water();
        let used = self.bytes_allocated.get();
        if used > self.peak_bytes.get() {
            self.peak_bytes.set(used);
        }
        self.bytes_allocated.set(0);

        let chunks = self.chunks.get_mut();
        if chunks.is_empty() {
            self.current.set(0);
            self.base.set(0);
            self.end.set(0);
            self.cursor.set(0);
            self.high_water.set(0);
            self.os_zeroed.set(false);
            return;
        }

        match self.config.reset_policy {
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
                for c in &mut chunks[1..] {
                    if total.saturating_add(c.len) > hard_cap {
                        break;
                    }
                    total += c.len;
                    if total > cap {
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
        self.end.set(first.base + first.len);
        self.cursor.set(first.base);
        self.high_water.set(first.high_water);
        self.os_zeroed.set(first.os_zeroed);
    }

    #[inline(always)]
    fn sync_current_high_water(&self) {
        if let Ok(mut chunks) = self.chunks.try_borrow_mut()
            && let Some(c) = chunks.get_mut(self.current.get())
        {
            c.high_water = c.high_water.max(self.high_water.get());
        }
    }

    /// Ultra-fast inline bump inside the active chunk. Returns `(ptr, needs_zero_end)`
    /// where `[ptr, needs_zero_end)` may contain dirty bytes from before a reset.
    #[inline(always)]
    fn bump_fast(&self, layout: Layout) -> Option<(NonNull<[u8]>, usize)> {
        let align_mask = layout.align() - 1;
        let cur = self.cursor.get();
        let aligned = cur.checked_add(align_mask)? & !align_mask;
        let end = aligned.checked_add(layout.size())?;
        if end <= self.end.get() {
            let prev_hw = self.high_water.get();
            self.cursor.set(end);
            if end > prev_hw {
                self.high_water.set(end);
            }
            self.bytes_allocated
                .set(self.bytes_allocated.get().saturating_add(end - cur));
            // SAFETY: `self.end.get() > 0` implies `self.base.get() > 0`, so `aligned >= base > 0`.
            let ptr = unsafe { NonNull::new_unchecked(aligned as *mut u8) };
            let dirty_end = if self.os_zeroed.get() {
                prev_hw.min(end)
            } else {
                end
            };
            Some((NonNull::slice_from_raw_parts(ptr, layout.size()), dirty_end))
        } else {
            None
        }
    }

    #[cold]
    #[inline(never)]
    fn bump_slow(&self, layout: Layout) -> Result<(NonNull<[u8]>, usize), AllocError> {
        // First try advancing into already-mapped chunks kept from before a reset.
        {
            let mut chunks = self.chunks.try_borrow_mut().map_err(|_| AllocError)?;
            if !chunks.is_empty() {
                let idx = self.current.get();
                if let Some(c) = chunks.get_mut(idx) {
                    c.high_water = c.high_water.max(self.high_water.get());
                }
                let mut next = idx + 1;
                while next < chunks.len() {
                    let c = &chunks[next];
                    self.current.set(next);
                    self.base.set(c.base);
                    self.end.set(c.base + c.len);
                    self.cursor.set(c.base);
                    self.high_water.set(c.high_water);
                    self.os_zeroed.set(c.os_zeroed);
                    if let Some(hit) = self.bump_fast(layout) {
                        return Ok(hit);
                    }
                    next += 1;
                }
            }
        }
        // None of the retained chunks fit: allocate a fresh chunk.
        self.add_chunk(layout)?;
        self.bump_fast(layout).ok_or(AllocError)
    }

    #[cold]
    #[inline(never)]
    fn add_chunk(&self, layout: Layout) -> Result<(), AllocError> {
        let mut chunks = self.chunks.try_borrow_mut().map_err(|_| AllocError)?;
        if let Some(c) = chunks.get_mut(self.current.get()) {
            c.high_water = c.high_water.max(self.high_water.get());
        }

        let target = match self.config.growth {
            Growth::Fixed(bytes) => bytes.max(4096),
            Growth::Geometric { initial, max } => {
                let init = initial.max(4096);
                let cap = max.max(init);
                match chunks.last() {
                    None => init,
                    Some(prev) => prev.len.saturating_mul(2).clamp(init, cap),
                }
            }
        };

        let needed = layout
            .size()
            .checked_add(layout.align())
            .ok_or(AllocError)?;
        let size = needed
            .max(target)
            .checked_next_power_of_two()
            .ok_or(AllocError)?;

        let use_mmap = match self.config.backing {
            Backing::Mmap => true,
            Backing::Heap => false,
            Backing::Auto { mmap_threshold } => size >= mmap_threshold,
        };

        let chunk = if use_mmap {
            Chunk::new_mmap(size)?
        } else {
            Chunk::new_heap(size, layout.align())?
        };

        let base = chunk.base;
        let len = chunk.len;
        let hw = chunk.high_water;
        let os_zeroed = chunk.os_zeroed;
        chunks.push(chunk);
        self.current.set(chunks.len() - 1);
        self.base.set(base);
        self.end.set(base + len);
        self.cursor.set(base);
        self.high_water.set(hw);
        self.os_zeroed.set(os_zeroed);
        Ok(())
    }

    /// True if `[ptr, ptr + size)` is the latest allocation in the active chunk.
    #[inline(always)]
    fn is_last(&self, ptr: NonNull<u8>, size: usize) -> bool {
        let start = ptr.as_ptr() as usize;
        start >= self.base.get() && start.checked_add(size) == Some(self.cursor.get())
    }

    // ---- Typed & container allocation helpers ----

    /// Allocates a `Copy` value in the arena.
    #[inline]
    #[allow(clippy::mut_from_ref)]
    pub fn alloc_copy<T: Copy>(&self, value: T) -> &mut T {
        let layout = Layout::new::<T>();
        let block = self.allocate(layout).expect("arena allocation failed");
        let ptr = block.as_ptr() as *mut T;
        // SAFETY: `block` is properly aligned and valid for `size_of::<T>()` bytes.
        unsafe {
            ptr.write(value);
            &mut *ptr
        }
    }

    /// Allocates a boxed value in the arena (runs `Drop` when the box is dropped).
    #[inline]
    pub fn alloc_box<T>(&self, value: T) -> ArenaBox<'_, T> {
        ArenaBox::new_in(value, self)
    }

    /// Copies a slice into the arena and returns a mutable slice borrowing the arena.
    #[inline]
    #[allow(clippy::mut_from_ref)]
    pub fn alloc_slice_copy<T: Copy>(&self, src: &[T]) -> &mut [T] {
        if src.is_empty() {
            return &mut [];
        }
        let layout = Layout::for_value(src);
        let block = self.allocate(layout).expect("arena allocation failed");
        let dst = block.as_ptr() as *mut T;
        // SAFETY: disjoint valid memory of `src.len()` elements of `T`.
        unsafe {
            std::ptr::copy_nonoverlapping(src.as_ptr(), dst, src.len());
            std::slice::from_raw_parts_mut(dst, src.len())
        }
    }

    /// Allocates a slice of `len` copies of `value` in the arena.
    #[inline]
    #[allow(clippy::mut_from_ref)]
    pub fn alloc_slice_fill<T: Copy>(&self, value: T, len: usize) -> &mut [T] {
        if len == 0 {
            return &mut [];
        }
        let layout = Layout::array::<T>(len).expect("slice layout overflow");
        let block = self.allocate(layout).expect("arena allocation failed");
        let dst = block.as_ptr() as *mut T;
        // SAFETY: `dst` is valid and aligned for `len` elements of `T`.
        unsafe {
            let slice = std::slice::from_raw_parts_mut(dst, len);
            slice.fill(value);
            slice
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

    /// Copies a string slice into the arena.
    #[inline]
    pub fn alloc_str(&self, s: &str) -> &str {
        if s.is_empty() {
            return "";
        }
        let bytes = self.alloc_slice_copy(s.as_bytes());
        // SAFETY: copied verbatim from valid UTF-8 `s`.
        unsafe { std::str::from_utf8_unchecked(bytes) }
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

    /// Creates an empty [`ArenaString`] backed by this arena.
    #[inline]
    pub fn string(&self) -> ArenaString<'_> {
        ArenaString::new_in(self)
    }

    /// Creates an [`ArenaString`] with pre-allocated byte capacity in this arena.
    #[inline]
    pub fn string_with_capacity(&self, capacity: usize) -> ArenaString<'_> {
        ArenaString::with_capacity_in(capacity, self)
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

    /// Creates an [`ArenaHashSet`] with pre-allocated capacity in this arena.
    #[inline]
    pub fn set_with_capacity<T>(&self, capacity: usize) -> ArenaHashSet<'_, T> {
        ArenaHashSet::with_capacity_and_hasher_in(capacity, FxBuildHasher, self)
    }
}

// SAFETY: memory returned by `allocate` lies inside one live mapping or heap block,
// is disjoint from every other live allocation (the cursor only moves past it,
// and only the most recent block is ever given back, shrunk, or grown in place), and
// stays valid until the arena is reset/rewound (which requires `&mut Arena`, proving no
// allocation is alive) or dropped. Chunk addresses never move when `chunks: Vec<Chunk>` grows.
unsafe impl Allocator for &Arena {
    #[inline(always)]
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        if layout.size() == 0 {
            let dangling = NonNull::new(layout.align() as *mut u8).ok_or(AllocError)?;
            return Ok(NonNull::slice_from_raw_parts(dangling, 0));
        }
        match self.bump_fast(layout) {
            Some((block, _)) => Ok(block),
            None => self.bump_slow(layout).map(|(b, _)| b),
        }
    }

    #[inline(always)]
    fn allocate_zeroed(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        if layout.size() == 0 {
            let dangling = NonNull::new(layout.align() as *mut u8).ok_or(AllocError)?;
            return Ok(NonNull::slice_from_raw_parts(dangling, 0));
        }
        let (block, dirty_end) = match self.bump_fast(layout) {
            Some(hit) => hit,
            None => self.bump_slow(layout)?,
        };
        let start = block.as_ptr() as *mut u8 as usize;
        if dirty_end > start {
            // SAFETY: `[start, dirty_end)` is inside the newly allocated disjoint block.
            unsafe {
                std::ptr::write_bytes(block.as_ptr() as *mut u8, 0, dirty_end - start);
            }
        }
        Ok(block)
    }

    #[inline(always)]
    unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
        if layout.size() != 0 && self.is_last(ptr, layout.size()) {
            self.cursor.set(ptr.as_ptr() as usize);
        }
    }

    #[inline]
    unsafe fn grow(
        &self,
        ptr: NonNull<u8>,
        old: Layout,
        new: Layout,
    ) -> Result<NonNull<[u8]>, AllocError> {
        debug_assert!(new.size() >= old.size());
        if old.size() > 0 && new.align() <= old.align() && self.is_last(ptr, old.size()) {
            let start = ptr.as_ptr() as usize;
            if let Some(end) = start.checked_add(new.size())
                && end <= self.end.get()
            {
                let delta = new.size() - old.size();
                self.cursor.set(end);
                if end > self.high_water.get() {
                    self.high_water.set(end);
                }
                self.bytes_allocated
                    .set(self.bytes_allocated.get().saturating_add(delta));
                return Ok(NonNull::slice_from_raw_parts(ptr, new.size()));
            }
        }
        let block = self.allocate(new)?;
        // SAFETY: both blocks are valid for `old.size()` bytes and disjoint.
        unsafe {
            std::ptr::copy_nonoverlapping(ptr.as_ptr(), block.as_ptr() as *mut u8, old.size());
            self.deallocate(ptr, old);
        }
        Ok(block)
    }

    #[inline]
    unsafe fn grow_zeroed(
        &self,
        ptr: NonNull<u8>,
        old: Layout,
        new: Layout,
    ) -> Result<NonNull<[u8]>, AllocError> {
        debug_assert!(new.size() >= old.size());
        if old.size() > 0 && new.align() <= old.align() && self.is_last(ptr, old.size()) {
            let start = ptr.as_ptr() as usize;
            if let Some(end) = start.checked_add(new.size())
                && end <= self.end.get()
            {
                let prev_hw = self.high_water.get();
                let old_end = start + old.size();
                self.cursor.set(end);
                if end > prev_hw {
                    self.high_water.set(end);
                }
                self.bytes_allocated.set(
                    self.bytes_allocated
                        .get()
                        .saturating_add(new.size() - old.size()),
                );
                let dirty_end = if self.os_zeroed.get() {
                    prev_hw.min(end)
                } else {
                    end
                };
                if dirty_end > old_end {
                    // SAFETY: `[old_end, dirty_end)` is inside the newly grown tail.
                    unsafe {
                        std::ptr::write_bytes(ptr.as_ptr().add(old.size()), 0, dirty_end - old_end);
                    }
                }
                return Ok(NonNull::slice_from_raw_parts(ptr, new.size()));
            }
        }
        let block = self.allocate_zeroed(new)?;
        // SAFETY: both blocks are valid for `old.size()` bytes and disjoint.
        unsafe {
            std::ptr::copy_nonoverlapping(ptr.as_ptr(), block.as_ptr() as *mut u8, old.size());
            self.deallocate(ptr, old);
        }
        Ok(block)
    }

    #[inline(always)]
    unsafe fn shrink(
        &self,
        ptr: NonNull<u8>,
        old: Layout,
        new: Layout,
    ) -> Result<NonNull<[u8]>, AllocError> {
        debug_assert!(new.size() <= old.size());
        if new.size() == 0 {
            unsafe { self.deallocate(ptr, old) };
            let dangling = NonNull::new(new.align() as *mut u8).ok_or(AllocError)?;
            return Ok(NonNull::slice_from_raw_parts(dangling, 0));
        }
        if new.align() <= old.align() {
            if self.is_last(ptr, old.size()) {
                self.cursor.set(ptr.as_ptr() as usize + new.size());
            }
            return Ok(NonNull::slice_from_raw_parts(ptr, new.size()));
        }
        let block = self.allocate(new)?;
        // SAFETY: `new.size() <= old.size()` and blocks are disjoint.
        unsafe {
            std::ptr::copy_nonoverlapping(ptr.as_ptr(), block.as_ptr() as *mut u8, new.size());
            self.deallocate(ptr, old);
        }
        Ok(block)
    }
}

/// A growable UTF-8 string whose bytes live in an [`Arena`].
pub struct ArenaString<'a> {
    bytes: ArenaVec<'a, u8>,
}

impl<'a> ArenaString<'a> {
    #[inline]
    pub fn new_in(arena: &'a Arena) -> Self {
        Self {
            bytes: ArenaVec::new_in(arena),
        }
    }

    #[inline]
    pub fn with_capacity_in(capacity: usize, arena: &'a Arena) -> Self {
        Self {
            bytes: ArenaVec::with_capacity_in(capacity, arena),
        }
    }

    #[inline]
    pub fn from_str_in(s: &str, arena: &'a Arena) -> Self {
        let mut out = Self::with_capacity_in(s.len(), arena);
        out.push_str(s);
        out
    }

    #[inline]
    pub fn push_str(&mut self, s: &str) {
        self.bytes.extend_from_slice(s.as_bytes());
    }

    #[inline]
    pub fn push(&mut self, ch: char) {
        let mut buf = [0u8; 4];
        self.push_str(ch.encode_utf8(&mut buf));
    }

    #[inline]
    pub fn clear(&mut self) {
        self.bytes.clear();
    }

    #[inline]
    pub fn reserve(&mut self, additional: usize) {
        self.bytes.reserve(additional);
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        // SAFETY: all mutations preserve valid UTF-8.
        unsafe { std::str::from_utf8_unchecked(&self.bytes) }
    }

    #[inline]
    pub fn into_str(self) -> &'a str {
        let slice = self.bytes.leak();
        // SAFETY: all bytes were written as valid UTF-8, and the allocation lives in `'a`.
        unsafe { std::str::from_utf8_unchecked(slice) }
    }
}

impl Deref for ArenaString<'_> {
    type Target = str;
    #[inline]
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for ArenaString<'_> {
    #[inline]
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Write for ArenaString<'_> {
    #[inline]
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_str(s);
        Ok(())
    }

    #[inline]
    fn write_char(&mut self, c: char) -> fmt::Result {
        self.push(c);
        Ok(())
    }
}

impl fmt::Display for ArenaString<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for ArenaString<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl PartialEq<str> for ArenaString<'_> {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for ArenaString<'_> {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

// ---- Panic-safe thread-local scratch pools ----

struct Pools {
    small: Vec<Arena>,
    parser: Vec<Arena>,
    streaming: Vec<Arena>,
    frame: Vec<Arena>,
}

impl Pools {
    const fn new() -> Self {
        Self {
            small: Vec::new(),
            parser: Vec::new(),
            streaming: Vec::new(),
            frame: Vec::new(),
        }
    }
}

#[derive(Clone, Copy)]
enum PoolKind {
    Small,
    Parser,
    Streaming,
    Frame,
}

thread_local! {
    static POOLS: RefCell<Pools> = const { RefCell::new(Pools::new()) };
}

struct PoolGuard {
    kind: PoolKind,
    arena: Option<Arena>,
}

impl Drop for PoolGuard {
    fn drop(&mut self) {
        if let Some(mut arena) = self.arena.take() {
            arena.reset();
            let _ = POOLS.try_with(|pools| {
                let mut pools = pools.borrow_mut();
                let list = match self.kind {
                    PoolKind::Small => &mut pools.small,
                    PoolKind::Parser => &mut pools.parser,
                    PoolKind::Streaming => &mut pools.streaming,
                    PoolKind::Frame => &mut pools.frame,
                };
                list.push(arena);
            });
        }
    }
}

#[inline]
fn run_pooled<R>(kind: PoolKind, default_config: ArenaConfig, f: impl FnOnce(&Arena) -> R) -> R {
    let arena = POOLS
        .with(|pools| {
            let mut pools = pools.borrow_mut();
            match kind {
                PoolKind::Small => pools.small.pop(),
                PoolKind::Parser => pools.parser.pop(),
                PoolKind::Streaming => pools.streaming.pop(),
                PoolKind::Frame => pools.frame.pop(),
            }
        })
        .unwrap_or_else(|| Arena::with_config(default_config));
    let guard = PoolGuard {
        kind,
        arena: Some(arena),
    };
    f(guard.arena.as_ref().expect("guard holds arena"))
}

/// Runs `f` with a pooled default (`parser`) arena for this thread and resets it
/// afterwards (including on unwind). Nested calls get their own arena.
#[inline]
pub fn scratch<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(PoolKind::Parser, ArenaConfig::parser(), f)
}

/// Runs `f` with a pooled small (64 KiB heap-backed) arena.
#[inline]
pub fn scratch_small<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(PoolKind::Small, ArenaConfig::small(), f)
}

/// Runs `f` with a pooled parser (1 MiB geometric mmap) arena.
#[inline]
pub fn scratch_parser<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(PoolKind::Parser, ArenaConfig::parser(), f)
}

/// Runs `f` with a pooled streaming (4 MiB geometric mmap, releases pages > 16 MiB) arena.
#[inline]
pub fn scratch_streaming<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(PoolKind::Streaming, ArenaConfig::streaming(), f)
}

/// Runs `f` with a pooled frame (1 MiB geometric mmap, keeps pages warm) arena.
#[inline]
pub fn scratch_frame<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(PoolKind::Frame, ArenaConfig::frame(), f)
}

/// Runs `f` with a fresh arena configured by `config`.
#[inline]
pub fn scratch_with<R>(config: ArenaConfig, f: impl FnOnce(&Arena) -> R) -> R {
    let arena = Arena::with_config(config);
    f(&arena)
}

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
mod tests {
    use super::*;
    use std::fmt::Write as _;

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
        let mut arena = Arena::with_config(ArenaConfig::frame());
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
        squares.iter().sum::<u64>()
            + extra[0]
            + zeros.iter().sum::<u64>()
            + list.iter().sum::<u64>()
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
}
