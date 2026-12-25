use super::*;
use std::ptr;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::LocalKey;

/// Arenas for whole files, for all threads together. A thread that waits for
/// work holds none, so there are only as many as are in use at the same time.
struct SharedPool {
    profile: Profile,
    idle: Mutex<Idle>,
}

struct Idle {
    /// The one used last is on top: its memory is the warmest.
    arenas: Vec<Arena>,
    /// Whether one was lent since the last [`release_idle`].
    used: bool,
}

static PARSER_POOL: SharedPool = SharedPool::new(Profile::PARSER);
static STREAMING_POOL: SharedPool = SharedPool::new(Profile::STREAMING);

impl SharedPool {
    const fn new(profile: Profile) -> Self {
        Self {
            profile,
            idle: Mutex::new(Idle {
                arenas: Vec::new(),
                used: false,
            }),
        }
    }

    fn idle(&self) -> MutexGuard<'_, Idle> {
        self.idle.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn run<R>(&'static self, f: impl FnOnce(&Arena) -> R) -> R {
        let idle = {
            let mut idle = self.idle();
            idle.used = true;
            idle.arenas.pop()
        };
        let lent = Lent {
            pool: self,
            arena: Some(idle.unwrap_or_else(|| Arena::with_profile(self.profile))),
        };
        f(lent.arena.as_ref().expect("lent until it is dropped"))
    }

    fn release_idle(&self) -> bool {
        let arenas = {
            let mut idle = self.idle();
            if std::mem::take(&mut idle.used) {
                return false;
            }
            std::mem::take(&mut idle.arenas)
        };
        !arenas.is_empty()
    }
}

/// Resets its arena and puts it back in the pool, also when the borrower panics.
struct Lent {
    pool: &'static SharedPool,
    arena: Option<Arena>,
}

impl Drop for Lent {
    fn drop(&mut self) {
        if let Some(mut arena) = self.arena.take() {
            arena.reset();
            self.pool.idle().arenas.push(arena);
        }
    }
}

/// Gives the memory back that reading files left behind: the arenas of
/// [`scratch_parser`] and [`scratch_streaming`] and what is free in the heap.
/// Does nothing if they were used since the last call, so call it now and then.
/// Whether there was something to free.
pub fn release_idle() -> bool {
    let parser = PARSER_POOL.release_idle();
    let streaming = STREAMING_POOL.release_idle();
    let released = parser || streaming;
    // glibc keeps freed memory in a heap for each thread. Others return it.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if released {
        // SAFETY: has no requirements.
        unsafe { libc::malloc_trim(0) };
    }
    released
}

/// Per-profile thread-local pool.
///
/// The common non-nested call swaps a single `Cell<*mut Arena>` pointer with no
/// `RefCell` borrow and no `Vec` pop/push. Nested calls of the same profile
/// spill into `overflow`.
struct Pool {
    primary: Cell<*mut Arena>,
    #[expect(
        clippy::vec_box,
        reason = "shares the heap-allocated Arena pointer with Pool::primary"
    )]
    overflow: RefCell<Vec<Box<Arena>>>,
}

impl Pool {
    const fn new() -> Self {
        Self {
            primary: Cell::new(ptr::null_mut()),
            overflow: RefCell::new(Vec::new()),
        }
    }

    #[cold]
    #[inline(never)]
    fn acquire_slow(&self, profile: Profile) -> *mut Arena {
        if let Some(arena) = self.overflow.borrow_mut().pop() {
            return Box::into_raw(arena);
        }
        Box::into_raw(Box::new(Arena::with_profile(profile)))
    }

    #[cold]
    #[inline(never)]
    fn release_slow(&self, ptr: *mut Arena) {
        // SAFETY: `ptr` came from `Box::into_raw` in `acquire_slow` and is
        // uniquely owned by the dropping `Guard`.
        let arena = unsafe { Box::from_raw(ptr) };
        self.overflow.borrow_mut().push(arena);
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        let ptr = self.primary.replace(ptr::null_mut());
        if !ptr.is_null() {
            // SAFETY: `ptr` came from `Box::into_raw` and no `Guard` can
            // outlive the `LocalKey::try_with` scope that borrowed `Pool`.
            unsafe { drop(Box::from_raw(ptr)) };
        }
    }
}

thread_local! {
    static SMALL_POOL: Pool = const { Pool::new() };
    static FRAME_POOL: Pool = const { Pool::new() };
}

/// Resets its arena and puts it back in the pool, also when the borrower panics.
struct Guard<'a> {
    pool: &'a Pool,
    ptr: *mut Arena,
}

impl Drop for Guard<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        // SAFETY: `self.ptr` was uniquely leased to this guard, and the `&Arena`
        // passed to the user closure has ended before `Guard::drop` runs.
        unsafe { (&mut *self.ptr).reset() };
        if self.pool.primary.get().is_null() {
            self.pool.primary.set(self.ptr);
        } else {
            self.pool.release_slow(self.ptr);
        }
    }
}

#[inline(always)]
fn run_pooled<R>(
    slot: &'static LocalKey<Pool>,
    profile: Profile,
    f: impl FnOnce(&Arena) -> R,
) -> R {
    let mut f = Some(f);
    match slot.try_with(|pool| {
        let ptr = pool.primary.replace(ptr::null_mut());
        let ptr = if !ptr.is_null() {
            ptr
        } else {
            pool.acquire_slow(profile)
        };
        let guard = Guard { pool, ptr };
        let f = f.take().expect("run_pooled closure runs once");
        // SAFETY: `guard.ptr` points to a valid heap `Arena` uniquely leased
        // for this call until `guard` drops after `f` returns or unwinds.
        f(unsafe { &*guard.ptr })
    }) {
        Ok(result) => result,
        Err(_) => {
            let arena = Arena::with_profile(profile);
            f.take().expect("try_with did not run closure")(&arena)
        }
    }
}

/// Runs `f` with an empty arena for small tables and files, reset afterwards
/// (also on unwind). Nested calls get their own arena.
#[inline]
pub fn scratch_small<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(&SMALL_POOL, Profile::SMALL, f)
}

/// Like [`scratch_small`], for parsing whole game files.
#[inline]
pub fn scratch_parser<R>(f: impl FnOnce(&Arena) -> R) -> R {
    PARSER_POOL.run(f)
}

/// Like [`scratch_small`], for archives and decompression. Gives the memory of
/// big buffers back when it's done.
#[inline]
pub fn scratch_streaming<R>(f: impl FnOnce(&Arena) -> R) -> R {
    STREAMING_POOL.run(f)
}

/// Like [`scratch_small`], for what's done every frame. Keeps all its memory.
#[inline]
pub fn scratch_frame<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(&FRAME_POOL, Profile::FRAME, f)
}
