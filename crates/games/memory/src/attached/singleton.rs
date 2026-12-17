use {
    crate::{
        attached::{AddressSize, GameProcess},
        game_version::{Game, GameVersion, Version},
        sys::sys_error::{SysError, SysResult},
    },
    std::{
        cell::RefCell,
        path::PathBuf,
        sync::{
            Arc, Mutex, MutexGuard,
            atomic::{AtomicU64, Ordering},
        },
    },
};

/// The attached process. Writers take the lock; readers go through
/// [`with_process`], which serves a per-thread copy while the generation is
/// unchanged, so the hot read path never touches the mutex.
static PROCESS: Mutex<Option<Arc<GameProcess>>> = Mutex::new(None);

/// Bumped on every attach and detach. Caches that hold addresses or handles
/// from one attachment compare it to know when to drop them.
static GENERATION: AtomicU64 = AtomicU64::new(1);

// A thread that stops calling into `attached` keeps its last snapshot (and on
// Windows its process handle) until it calls again or exits. That delays
// closing a handle; it never uses a closed one.
thread_local! {
    static SNAPSHOT: RefCell<(u64, Option<Arc<GameProcess>>)> = const { RefCell::new((0, None)) };
}

fn lock() -> MutexGuard<'static, Option<Arc<GameProcess>>> {
    PROCESS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The current attachment generation; changes whenever the attached process does.
pub fn generation() -> u64 {
    #[cfg(any(test, feature = "testing"))]
    if let Some(fake) = crate::testing::generation() {
        return fake;
    }
    GENERATION.load(Ordering::Acquire)
}

#[inline]
fn with_process<R>(f: impl FnOnce(Option<&GameProcess>) -> R) -> R {
    #[cfg(any(test, feature = "testing"))]
    if let Some(fake) = crate::testing::process() {
        return f(Some(&fake));
    }
    SNAPSHOT.with(|cell| {
        let generation = generation();
        let snapshot = cell.borrow();
        if snapshot.0 == generation {
            return f(snapshot.1.as_deref());
        }
        drop(snapshot);
        match cell.try_borrow_mut() {
            Ok(mut snapshot) => {
                let process = lock();
                // Read the generation under the lock so it matches the process.
                *snapshot = (GENERATION.load(Ordering::Acquire), process.clone());
            }
            // Re-entered from inside `f` while the attachment changed:
            // answer from the lock without touching the snapshot.
            Err(_) => {
                let process = lock().clone();
                return f(process.as_deref());
            }
        }
        f(cell.borrow().1.as_deref())
    })
}

pub(crate) fn attached_process<R>(f: impl FnOnce(&GameProcess) -> R) -> SysResult<R> {
    with_process(|process| process.map(f).ok_or(SysError::NotAttached))
}

pub fn pid() -> SysResult<crate::sys::Pid> {
    attached_process(|process| process.pid)
}

pub fn game_version() -> SysResult<GameVersion> {
    attached_process(|process| process.game_version)
}

pub fn game() -> SysResult<Game> {
    attached_process(|process| process.game_version.game())
}

pub fn comm() -> SysResult<String> {
    attached_process(|process| process.comm.clone())
}

pub fn path() -> SysResult<PathBuf> {
    attached_process(|process| process.exe_path.clone())
}

pub fn module_base() -> u64 {
    attached_process(|process| process.module_base).unwrap_or(0x0)
}

/// Size of the main module in memory; 0 when unknown (Bloodborne).
pub fn image_size() -> u64 {
    attached_process(|process| process.image_size).unwrap_or(0)
}

pub fn address_size() -> SysResult<AddressSize> {
    attached_process(|process| process.address_size)
}

pub fn version<T: Version>() -> Option<T> {
    with_process(|process| process.and_then(|p| T::from_game_version(&p.game_version)))
}

pub fn is_32() -> bool {
    with_process(|process| process.is_some_and(|p| p.address_size == AddressSize::Bits32))
}

/// The attached process's handle. Hold the returned value while using its
/// raw handle: it keeps the handle open even if another thread detaches.
#[cfg(windows)]
pub(crate) fn handle() -> SysResult<crate::attached::ProcessHandle> {
    attached_process(|process| process.handle.clone())
}

pub fn uptime() -> f64 {
    attached_process(|process| process.uptime()).unwrap_or(0.0)
}

pub(crate) fn attach_to_process(process: GameProcess) {
    replace(Some(Arc::new(process)));
}

pub fn detach() {
    replace(None);
}

fn replace(process: Option<Arc<GameProcess>>) {
    let mut current = lock();
    *current = process;
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

/// Detaches if the attached process exited. Only detaches the process it
/// checked: an attach that happened meanwhile is left alone.
pub fn detach_if_invalid() {
    #[cfg(any(test, feature = "testing"))]
    if crate::testing::process().is_some() {
        return;
    }
    let Some(checked) = lock().clone() else {
        return;
    };
    if checked.exists() {
        return;
    }
    let mut current = lock();
    if current
        .as_ref()
        .is_some_and(|now| Arc::ptr_eq(now, &checked))
    {
        *current = None;
        GENERATION.fetch_add(1, Ordering::AcqRel);
    }
}
