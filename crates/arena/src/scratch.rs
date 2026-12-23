use super::*;
use std::ptr;
use std::thread::LocalKey;

#[derive(Clone, Copy)]
enum Profile {
    Small,
    Parser,
    Streaming,
    Frame,
}

impl Profile {
    const fn config(self) -> ArenaConfig {
        match self {
            Self::Small => ArenaConfig::small(),
            Self::Parser => ArenaConfig::parser(),
            Self::Streaming => ArenaConfig::streaming(),
            Self::Frame => ArenaConfig::frame(),
        }
    }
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
        Box::into_raw(Box::new(Arena::with_config(profile.config())))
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
    static PARSER_POOL: Pool = const { Pool::new() };
    static STREAMING_POOL: Pool = const { Pool::new() };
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
            let arena = Arena::with_config(profile.config());
            f.take().expect("try_with did not run closure")(&arena)
        }
    }
}

/// Runs `f` with a pooled default (`parser`) arena for this thread and resets it
/// afterwards (including on unwind). Nested calls get their own arena.
#[inline]
pub fn scratch<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(&PARSER_POOL, Profile::Parser, f)
}

/// Runs `f` with a pooled small (64 KiB heap-backed) arena.
#[inline]
pub fn scratch_small<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(&SMALL_POOL, Profile::Small, f)
}

/// Runs `f` with a pooled parser (1 MiB geometric mmap) arena.
#[inline]
pub fn scratch_parser<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(&PARSER_POOL, Profile::Parser, f)
}

/// Runs `f` with a pooled streaming (4 MiB geometric mmap, releases pages > 16 MiB) arena.
#[inline]
pub fn scratch_streaming<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(&STREAMING_POOL, Profile::Streaming, f)
}

/// Runs `f` with a pooled frame (1 MiB geometric mmap, keeps pages warm) arena.
#[inline]
pub fn scratch_frame<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(&FRAME_POOL, Profile::Frame, f)
}

/// Runs `f` with a fresh arena configured by `config`.
#[inline]
pub fn scratch_with<R>(config: ArenaConfig, f: impl FnOnce(&Arena) -> R) -> R {
    let arena = Arena::with_config(config);
    f(&arena)
}
