//! Per-tick page cache.
//!
//! A poll tick reads dozens of small fields that sit on a handful of pages:
//! flag blocks, a character's modules, the static manager pointers. Inside
//! [`scope`], [`read_bytes`](crate::sys::read_bytes) serves those reads from
//! whole 4 KiB pages fetched once per tick, and the pages the previous tick used
//! are fetched together up front in one vectored read. A steady poll then costs
//! one or two syscalls instead of one per field.
//!
//! This is a bounded cache, not an atomic snapshot: the game keeps running
//! while pages are fetched, and pages fetched later in a tick (or refetched
//! after an invalidation) are newer than the prefetched ones. Every page is at
//! most [`MAX_AGE`] old, measured from before its fetch started.
//!
//! The page buffers come from the thread's [`veyveytool_arena::scratch_frame`]
//! pool, so a tick allocates nothing. Tags live in one 64-byte-aligned block and
//! are matched with a branchless compare the compiler turns into SIMD.
//!
//! Coherence: any write through [`crate::sys`] (from any thread) and any remote
//! call bump [`invalidate`]'s counter, and the next read drops every page. An
//! attach or detach does the same through [`attached::generation`]. Pages are
//! only ever fetched inside a scope, so nothing outlives the tick it was read in.

use {
    crate::{attached, sys},
    std::{
        cell::{Cell, RefCell},
        mem::MaybeUninit,
        ptr,
        sync::{
            Mutex, MutexGuard,
            atomic::{AtomicU64, Ordering},
        },
        time::{Duration, Instant},
    },
};

/// Page size of every supported game process (x86 and x64, Windows and Proton).
pub const PAGE: usize = 4096;
/// Pages one tick can hold. A DS3 poll touches about a dozen; ER about two dozen.
pub const SLOTS: usize = 64;

/// Pages older than this are dropped even inside a scope, so code that waits
/// on game memory in a loop always sees it change.
const MAX_AGE: Duration = Duration::from_millis(2);

const VALID: u64 = 1;

#[repr(C, align(64))]
struct Page([u8; PAGE]);

/// Page keys (`address | VALID`, 0 = empty) in fill order. The first 32
/// slots cover typical polls. Effect lists can spill into the second half.
#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct Tags([u64; SLOTS]);

impl Tags {
    const EMPTY: Self = Self([0; SLOTS]);

    /// Bit `i` is set when slot `i` holds `key`. Branchless so it vectorizes.
    #[inline]
    fn matches(&self, key: u64, len: usize) -> u64 {
        #[inline]
        fn mask(tags: &[u64], key: u64) -> u32 {
            tags.iter()
                .enumerate()
                .fold(0, |mask, (i, &tag)| mask | (u32::from(tag == key) << i))
        }
        let low = mask(&self.0[..32], key);
        if low != 0 || len <= 32 {
            return low.into();
        }
        u64::from(mask(&self.0[32..], key)) << 32
    }
}

/// The pages the last tick used, to fetch up front next tick. Process-wide
/// because the service's poll task may run on any runtime thread.
#[derive(Clone, Copy)]
pub(crate) struct Recent {
    generation: u64,
    tags: Tags,
    len: usize,
}

static WRITES: AtomicU64 = AtomicU64::new(0);
static RECENT: Mutex<Recent> = Mutex::new(Recent::EMPTY);

impl Recent {
    const EMPTY: Self = Self {
        generation: 0,
        tags: Tags::EMPTY,
        len: 0,
    };
}

impl Default for Recent {
    fn default() -> Self {
        Self::EMPTY
    }
}

thread_local! {
    static CURRENT: Cell<*const RefCell<Frame<'static>>> = const { Cell::new(ptr::null()) };
}

fn recent() -> MutexGuard<'static, Recent> {
    RECENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn load_recent() -> (u64, Tags, usize) {
    #[cfg(any(test, feature = "testing"))]
    if let Some(r) = crate::testing::with_recent(|r| (r.generation, r.tags, r.len)) {
        return r;
    }
    let recent = recent();
    (recent.generation, recent.tags, recent.len)
}

fn store_recent(next: Recent) {
    #[cfg(any(test, feature = "testing"))]
    if crate::testing::with_recent(|r| *r = next).is_some() {
        return;
    }
    *recent() = next;
}

/// Drops every cached page in every open scope. Called on each remote write
/// and remote call; cheap enough to call on any doubt.
#[inline]
pub fn invalidate() {
    #[cfg(any(test, feature = "testing"))]
    if crate::testing::bump_writes().is_some() {
        return;
    }
    WRITES.fetch_add(1, Ordering::Release);
}

/// The time pages age by: a fake game's own clock in tests.
#[inline]
fn now() -> Instant {
    #[cfg(any(test, feature = "testing"))]
    if let Some(now) = crate::testing::now() {
        return now;
    }
    Instant::now()
}

/// The current write epoch.
#[inline]
fn writes() -> u64 {
    #[cfg(any(test, feature = "testing"))]
    if let Some(writes) = crate::testing::writes() {
        return writes;
    }
    WRITES.load(Ordering::Acquire)
}

struct Frame<'a> {
    tags: Tags,
    pages: &'a mut [MaybeUninit<Page>],
    len: usize,
    used: u64,
    generation: u64,
    writes: u64,
    filled_at: Instant,
}

impl<'a> Frame<'a> {
    fn new(pages: &'a mut [MaybeUninit<Page>]) -> Self {
        Self {
            tags: Tags::EMPTY,
            pages,
            len: 0,
            used: 0,
            generation: attached::generation(),
            writes: writes(),
            filled_at: now(),
        }
    }

    /// Drops everything if a write, an attach or [`MAX_AGE`] passed since the
    /// pages were fetched.
    #[inline]
    fn revalidate(&mut self) {
        let writes = writes();
        let generation = attached::generation();
        if writes != self.writes || generation != self.generation || self.expired() {
            self.tags = Tags::EMPTY;
            self.len = 0;
            self.used = 0;
            self.writes = writes;
            self.generation = generation;
        }
    }

    /// Whether a write or a re-attach happened since the last revalidation.
    /// Both counters only grow, so an unchanged pair after a fetch means the
    /// fetched bytes belong to this frame's process and epoch.
    #[inline]
    fn moved(&self) -> bool {
        writes() != self.writes || attached::generation() != self.generation
    }

    /// Whether the oldest page is past [`MAX_AGE`].
    #[inline]
    fn expired(&self) -> bool {
        self.len != 0 && now().saturating_duration_since(self.filled_at) > MAX_AGE
    }

    /// Fetches last tick's pages in one vectored read.
    fn prefetch(&mut self) {
        let (generation, tags, len) = load_recent();
        if generation != self.generation || len == 0 {
            return;
        }
        let mut addrs = [0u64; SLOTS];
        for (addr, tag) in addrs.iter_mut().zip(&tags.0[..len]) {
            *addr = tag & !VALID;
        }
        let mut ptrs = [ptr::null_mut(); SLOTS];
        for (buf, page) in ptrs.iter_mut().zip(self.pages.iter_mut()) {
            *buf = page.as_mut_ptr().cast::<u8>();
        }
        // SAFETY: each pointer is a distinct, live `PAGE`-byte arena buffer.
        let started = now();
        let filled = unsafe { sys::read_pages(&addrs[..len], &ptrs[..len]) };
        self.tags.0[..filled].copy_from_slice(&tags.0[..filled]);
        self.len = filled;
        // A disappearing target can leave a hole before the hot pages.
        // Retry the suffix once, packing it into the remaining slots.
        if filled + 1 < len {
            let rest = &addrs[filled + 1..len];
            // SAFETY: the unfilled slots still own distinct PAGE-byte buffers.
            let more = unsafe { sys::read_pages(rest, &ptrs[filled..filled + rest.len()]) };
            self.tags.0[filled..filled + more]
                .copy_from_slice(&tags.0[filled + 1..filled + 1 + more]);
            self.len += more;
        }
        if self.moved() {
            self.tags = Tags::EMPTY;
            self.len = 0;
            return;
        }
        self.filled_at = started;
    }

    /// Remembers the pages this tick actually used for the next one.
    fn retire(&self) {
        let mut tags = Tags::EMPTY;
        let mut len = 0;
        for slot in (0..self.len).filter(|slot| self.used & (1 << slot) != 0) {
            tags.0[len] = self.tags.0[slot];
            len += 1;
        }
        if len == 0 {
            return;
        }
        store_recent(Recent {
            generation: self.generation,
            tags,
            len,
        });
    }

    /// The cached page at `page`, fetching it if there is room.
    fn page(&mut self, page: u64) -> Option<&[u8; PAGE]> {
        let key = page | VALID;
        let hits = self.tags.matches(key, self.len);
        let slot = if hits != 0 {
            hits.trailing_zeros() as usize
        } else {
            if self.len == SLOTS {
                return None;
            }
            let slot = self.len;
            let buf = self.pages[slot].as_mut_ptr().cast::<u8>();
            let started = now();
            // SAFETY: `buf` is a live `PAGE`-byte arena buffer owned by this frame.
            let filled = unsafe { sys::read_pages(&[page], &[buf]) };
            // A write or re-attach that overlapped the fetch may or may not be
            // in the page: don't keep it; the caller reads directly.
            if filled == 0 || self.moved() {
                return None;
            }
            if slot == 0 {
                self.filled_at = started;
            }
            self.tags.0[slot] = key;
            self.len += 1;
            slot
        };
        self.used |= 1 << slot;
        // SAFETY: a tagged slot was fully written by `read_pages`.
        Some(unsafe { &self.pages[slot].assume_init_ref().0 })
    }

    /// Copies `buf.len()` bytes at `address` out of cached pages. `None` means
    /// the caller should read the process directly.
    fn read(&mut self, address: u64, buf: &mut [u8]) -> Option<()> {
        if address < PAGE as u64 || buf.len() > PAGE {
            return None;
        }
        self.revalidate();
        let mut done = 0;
        while done < buf.len() {
            let at = address.checked_add(done as u64)?;
            let offset = (at % PAGE as u64) as usize;
            let take = (PAGE - offset).min(buf.len() - done);
            let page = self.page(at - offset as u64)?;
            buf[done..done + take].copy_from_slice(&page[offset..offset + take]);
            done += take;
        }
        (!self.moved()).then_some(())
    }
}

/// Runs `f` with reads served from a per-tick page snapshot. Nested scopes
/// share the outer one.
pub fn scope<R>(f: impl FnOnce() -> R) -> R {
    if !CURRENT.get().is_null() {
        return f();
    }
    veyveytool_arena::scratch_frame(|arena| {
        let frame = RefCell::new(Frame::new(arena.alloc_slice_uninit::<Page>(SLOTS)));
        // Windows has no vectored process reads. Fetch pages only on demand.
        if cfg!(unix) {
            frame.borrow_mut().prefetch();
        }

        struct Installed;
        impl Drop for Installed {
            fn drop(&mut self) {
                CURRENT.set(ptr::null());
            }
        }
        // SAFETY: the pointer is cleared by `Installed` before `frame` drops,
        // and only `read` dereferences it, on this thread.
        CURRENT.set(ptr::from_ref(&frame).cast());
        let installed = Installed;
        let out = f();
        drop(installed);
        if cfg!(unix) {
            frame.borrow().retire();
        }
        out
    })
}

/// Serves a read from the open scope, if any. `None` means read directly.
#[inline]
pub(crate) fn read_frame(address: u64, buf: &mut [u8]) -> Option<()> {
    let current = CURRENT.get();
    if current.is_null() {
        return None;
    }
    // SAFETY: see `scope`; the frame outlives the installed pointer.
    let frame = unsafe { &*current };
    frame.try_borrow_mut().ok()?.read(address, buf)
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        crate::{
            game_version::{DarkSouls3Version, GameVersion},
            sys::{read, write},
            testing::{FakeGame, reads as remote_reads},
        },
    };

    fn game() -> FakeGame {
        let mut game = FakeGame::new(GameVersion::DarkSouls3(DarkSouls3Version::Version1_15_2));
        game.put(0x10_0000u64, 1u32)
            .put(0x10_0004u64, 2u32)
            .put(0x10_0ffeu64, 0xbbaa_u16)
            .put(0x10_1000u64, 0xddcc_u16)
            .put(0x20_0000u64, 3u64);
        game
    }

    #[test]
    #[cfg(unix)]
    fn missing_prefetch_page_keeps_the_rest_warm() {
        game().run(|| {
            let mut tags = Tags::EMPTY;
            tags.0[..3].copy_from_slice(&[0x10_0001, 0x15_0001, 0x20_0001]);
            store_recent(Recent {
                generation: attached::generation(),
                tags,
                len: 3,
            });
            scope(|| {
                assert_eq!(read::<u32>(0x10_0000u64).unwrap(), 1);
                assert_eq!(read::<u64>(0x20_0000u64).unwrap(), 3);
            });
            assert_eq!(remote_reads(), 2);
            assert_eq!(load_recent().2, 2);
        });
    }

    #[test]
    fn tags_match_one_slot() {
        let mut tags = Tags::EMPTY;
        tags.0[5] = 0x7000 | VALID;
        tags.0[63] = 0x9000 | VALID;
        assert_eq!(tags.matches(0x7000 | VALID, 32), 1 << 5);
        assert_eq!(tags.matches(0x9000 | VALID, 64), 1 << 63);
        assert_eq!(tags.matches(0x8000 | VALID, 64), 0);
        assert_eq!(std::mem::align_of::<Tags>(), 64);
        assert_eq!(std::mem::size_of::<Tags>(), 8 * 64);
    }

    #[test]
    fn no_scope_reads_directly() {
        let mut buf = [0u8; 4];
        assert!(read_frame(0x1000, &mut buf).is_none());
        assert_eq!(scope(|| 7), 7);
    }

    /// Reads in a frame cost one fetch per page; a read across a page
    /// boundary is stitched from both.
    #[test]
    fn one_fetch_per_page() {
        game().run(|| {
            scope(|| {
                let before = remote_reads();
                assert_eq!(read::<u32>(0x10_0000u64).unwrap(), 1);
                assert_eq!(read::<u32>(0x10_0004u64).unwrap(), 2);
                assert_eq!(remote_reads() - before, 1);
                assert_eq!(read::<u32>(0x10_0ffeu64).unwrap(), 0xddcc_bbaa);
                assert_eq!(remote_reads() - before, 2);
            })
        });
    }

    /// A write anywhere drops cached pages, so the next read sees it.
    #[test]
    fn writes_invalidate() {
        let ((), game) = game().run(|| {
            scope(|| {
                assert_eq!(read::<u64>(0x20_0000u64).unwrap(), 3);
                write::<u64>(0x20_0000u64, 9).unwrap();
                assert_eq!(read::<u64>(0x20_0000u64).unwrap(), 9);
            })
        });
        assert_eq!(game.bytes(0x20_0000, 1), Some(vec![9]));
    }

    /// The next frame fetches the pages the last one used in a single call.
    #[test]
    #[cfg(unix)]
    fn prefetches_last_ticks_pages() {
        game().run(|| {
            let tick = || {
                read::<u32>(0x10_0000u64).unwrap();
                read::<u64>(0x20_0000u64).unwrap();
            };
            scope(tick);
            let before = remote_reads();
            scope(tick);
            assert_eq!(remote_reads() - before, 1);
        });
    }

    /// Pages older than `MAX_AGE` are fetched again, so polling loops see
    /// the game change.
    #[test]
    fn pages_expire_after_max_age() {
        game().run(|| {
            scope(|| {
                let before = remote_reads();
                read::<u32>(0x10_0000u64).unwrap();
                crate::testing::advance(MAX_AGE / 2);
                read::<u32>(0x10_0000u64).unwrap();
                assert_eq!(remote_reads() - before, 1);
                crate::testing::advance(MAX_AGE);
                read::<u32>(0x10_0000u64).unwrap();
                assert_eq!(remote_reads() - before, 2);
            })
        });
    }

    /// A re-attach drops pages from the old process.
    #[test]
    fn reattach_drops_pages() {
        game().run(|| {
            scope(|| {
                let before = remote_reads();
                read::<u32>(0x10_0000u64).unwrap();
                crate::testing::reattach();
                read::<u32>(0x10_0000u64).unwrap();
                assert_eq!(remote_reads() - before, 2);
            })
        });
    }

    /// The real (process-wide) epoch: a write on another thread drops this
    /// thread's pages.
    #[test]
    fn writes_on_other_threads_drop_pages() {
        veyveytool_arena::scratch_frame(|arena| {
            let mut frame = Frame::new(arena.alloc_slice_uninit::<Page>(SLOTS));
            frame.tags.0[0] = 0x1000 | VALID;
            frame.len = 1;
            frame.filled_at = Instant::now() + Duration::from_secs(60);
            frame.revalidate();
            assert_eq!(frame.len, 1);
            std::thread::spawn(invalidate).join().unwrap();
            frame.revalidate();
            assert_eq!(frame.len, 0);
        });
    }

    #[test]
    fn unmapped_pages_fall_back_and_fail() {
        game().run(|| scope(|| assert!(read::<u32>(0x99_0000u64).is_err())));
    }
}
