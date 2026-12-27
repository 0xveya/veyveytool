//! A fake game process for deterministic tests (feature `testing`).
//!
//! [`FakeGame::run`] attaches a made-up process on the current thread only
//! and serves every [`crate::sys`] read and write from an in-memory map of
//! pages. Pointer chains, flag blocks, effect lists and frames then run
//! offline exactly as they do against a live game:
//!
//! ```
//! use veyveytool_memory::{game_version::*, sys::read, testing::FakeGame};
//!
//! let mut game = FakeGame::new(GameVersion::DarkSouls3(DarkSouls3Version::Version1_15_2));
//! game.put(0x14000_0000_u64, 42u32);
//! game.run(|| assert_eq!(read::<u32>(0x14000_0000_u64).unwrap(), 42));
//! ```

use {
    crate::{
        attached::{AddressSize, GameProcess, ParseState},
        frame::{PAGE, Recent},
        game_version::GameVersion,
        sys::{
            NoUninit, Pid,
            sys_error::{AccessType, SysError, SysResult},
        },
    },
    std::{
        cell::RefCell,
        collections::BTreeMap,
        path::PathBuf,
        sync::Arc,
        time::{Duration, Instant},
    },
};

/// The code a hook jumps to, from the site its jump was written to.
pub fn hook_code(site: impl crate::address::Address) -> SysResult<[u8; 0x100]> {
    let site = site.u64_address();
    let [jump, rel @ ..] = crate::sys::read::<[u8; 5]>(site)?;
    assert_eq!(jump, 0xe9, "no hook at {site:#x}");
    let code = (site + 5).wrapping_add_signed(i32::from_le_bytes(rel).into());
    crate::sys::read(code)
}

/// Sparse game memory, mapped a page at a time. Reads of unmapped pages fail
/// like reads of unmapped memory in a real process.
pub struct FakeGame {
    process: Arc<GameProcess>,
    pages: BTreeMap<u64, Box<[u8; PAGE]>>,
}

struct Installed {
    process: Arc<GameProcess>,
    pages: BTreeMap<u64, Box<[u8; PAGE]>>,
    generation: u64,
    reads: u64,
    /// The page cache's write epoch and last-tick record, kept per fake so
    /// parallel tests can't disturb each other's pages.
    writes: u64,
    recent: Recent,
    /// A clock that only moves through [`advance`].
    clock: Instant,
    /// See [`fail_writes`].
    failing: std::ops::Range<u64>,
}

thread_local! {
    static FAKE: RefCell<Option<Installed>> = const { RefCell::new(None) };
}

impl FakeGame {
    /// A process of `version` with its module at `0x1_4000_0000` (`0x40_0000`
    /// for 32-bit vanilla Dark Souls II).
    pub fn new(version: GameVersion) -> Self {
        use crate::game_version::DarkSouls2Version;
        let bits32 = matches!(
            version,
            GameVersion::DarkSouls2(v) if !matches!(
                v,
                DarkSouls2Version::Scholar1_0_1
                    | DarkSouls2Version::Scholar1_0_2
                    | DarkSouls2Version::Scholar1_0_3
            )
        );
        Self {
            process: Arc::new(GameProcess {
                pid: Pid::new(0),
                game_version: version,
                comm: "fake".into(),
                exe_path: PathBuf::new(),
                module_base: if bits32 { 0x40_0000 } else { 0x1_4000_0000 },
                address_size: if bits32 {
                    AddressSize::Bits32
                } else {
                    AddressSize::Bits64
                },
                image_size: 0x100_0000,
                parse_state: ParseState::Valid,
                #[cfg(windows)]
                handle: Default::default(),
            }),
            pages: BTreeMap::new(),
        }
    }

    /// Writes `bytes` at `address`, mapping zeroed pages as needed.
    pub fn write(&mut self, address: u64, bytes: &[u8]) -> &mut Self {
        for (i, &byte) in bytes.iter().enumerate() {
            let at = address + i as u64;
            let page = self
                .pages
                .entry(at - at % PAGE as u64)
                .or_insert_with(|| Box::new([0; PAGE]));
            page[(at % PAGE as u64) as usize] = byte;
        }
        self
    }

    /// Writes a plain value at `address`.
    pub fn put<T: NoUninit>(&mut self, address: u64, value: T) -> &mut Self {
        self.write(address, bytemuck::bytes_of(&value))
    }

    /// Runs `f` attached to this game on the current thread, then returns
    /// the memory as `f` left it.
    ///
    /// # Panics
    /// If a fake game is already running on this thread; nesting would let
    /// reads fall through to the real process.
    pub fn run<R>(self, f: impl FnOnce() -> R) -> (R, Self) {
        assert!(process().is_none(), "FakeGame::run does not nest");
        FAKE.with(|fake| {
            *fake.borrow_mut() = Some(Installed {
                process: self.process.clone(),
                pages: self.pages,
                generation: next_generation(),
                reads: 0,
                writes: 0,
                recent: Recent::default(),
                clock: Instant::now(),
                failing: 0..0,
            })
        });
        struct Uninstall;
        impl Drop for Uninstall {
            fn drop(&mut self) {
                FAKE.with(|fake| fake.borrow_mut().take());
            }
        }
        let guard = Uninstall;
        let out = f();
        let installed = FAKE
            .with(|fake| fake.borrow_mut().take())
            .expect("fake game installed");
        drop(guard);
        (
            out,
            Self {
                process: installed.process,
                pages: installed.pages,
            },
        )
    }

    /// Reads back `len` bytes; unmapped bytes read as `None`.
    pub fn bytes(&self, address: u64, len: usize) -> Option<Vec<u8>> {
        (0..len as u64)
            .map(|i| {
                let at = address + i;
                let page = self.pages.get(&(at - at % PAGE as u64))?;
                Some(page[(at % PAGE as u64) as usize])
            })
            .collect()
    }
}

/// Remote reads the fake on this thread has served (each vectored page read
/// counts once). Unlike [`crate::sys::remote_reads`] it ignores other tests.
pub fn reads() -> u64 {
    FAKE.with(|fake| fake.borrow().as_ref().map_or(0, |f| f.reads))
}

/// Every fake run gets its own attachment generation, far from the real
/// counter, so no cache (or another test) mistakes one fake for another.
fn next_generation() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1 << 63);
    NEXT.fetch_add(1 << 20, std::sync::atomic::Ordering::Relaxed)
}

/// Simulates detaching and attaching again: caches tied to the attachment
/// drop their values. Only affects this thread's fake.
pub fn reattach() {
    FAKE.with(|fake| {
        if let Some(fake) = fake.borrow_mut().as_mut() {
            fake.generation += 1;
        }
    });
}

/// Runs `f` while the page of `address` can't be read or written.
pub fn without_page<R>(address: u64, f: impl FnOnce() -> R) -> R {
    let at = address - address % PAGE as u64;
    let change = |page: Option<Box<[u8; PAGE]>>| {
        with_installed(|fake| {
            // As after a write, so nothing reads the page from a cache.
            fake.writes += 1;
            match page {
                Some(page) => fake.pages.insert(at, page),
                None => fake.pages.remove(&at),
            }
        })
        .flatten()
    };
    let page = change(None);
    let out = f();
    change(page);
    out
}

/// Lets `count` writes fail, after `skip` more that work.
pub fn fail_writes(skip: u64, count: u64) {
    with_installed(|fake| fake.failing = skip..skip + count);
}

/// Whether this write has to fail.
fn fails() -> bool {
    with_installed(|fake| {
        let std::ops::Range { start, end } = fake.failing;
        let fails = start == 0 && end > 0;
        fake.failing = start.saturating_sub(1)..end.saturating_sub(1);
        fails
    })
    .unwrap_or_default()
}

/// Moves this thread's fake clock forward; page-cache ages follow it.
pub fn advance(by: Duration) {
    with_installed(|fake| fake.clock += by);
}

pub(crate) fn now() -> Option<Instant> {
    with_installed(|fake| fake.clock)
}

pub(crate) fn writes() -> Option<u64> {
    with_installed(|fake| fake.writes)
}

pub(crate) fn bump_writes() -> Option<()> {
    with_installed(|fake| fake.writes += 1)
}

pub(crate) fn with_recent<R>(f: impl FnOnce(&mut Recent) -> R) -> Option<R> {
    with_installed(|fake| f(&mut fake.recent))
}

fn with_installed<R>(f: impl FnOnce(&mut Installed) -> R) -> Option<R> {
    FAKE.with(|fake| fake.borrow_mut().as_mut().map(f))
}

pub(crate) fn generation() -> Option<u64> {
    FAKE.with(|fake| fake.borrow().as_ref().map(|f| f.generation))
}

/// The fake attachment on this thread, if a test installed one.
pub(crate) fn process() -> Option<Arc<GameProcess>> {
    FAKE.with(|fake| fake.borrow().as_ref().map(|f| f.process.clone()))
}

fn with_pages<R>(f: impl FnOnce(&mut BTreeMap<u64, Box<[u8; PAGE]>>) -> R) -> Option<R> {
    FAKE.with(|fake| {
        fake.borrow_mut()
            .as_mut()
            .map(|installed| f(&mut installed.pages))
    })
}

fn count() {
    FAKE.with(|fake| {
        if let Some(fake) = fake.borrow_mut().as_mut() {
            fake.reads += 1;
        }
    });
}

pub(crate) fn read(address: u64, buf: &mut [u8]) -> Option<SysResult> {
    count();
    with_pages(|pages| {
        for (i, out) in buf.iter_mut().enumerate() {
            let at = address + i as u64;
            let Some(page) = pages.get(&(at - at % PAGE as u64)) else {
                return Err(SysError::partial_access(
                    AccessType::Read("bytes"),
                    i,
                    address,
                ));
            };
            *out = page[(at % PAGE as u64) as usize];
        }
        Ok(())
    })
}

/// # Safety
/// As [`crate::sys::read_pages`].
pub(crate) unsafe fn read_pages(addrs: &[u64], bufs: &[*mut u8]) -> Option<usize> {
    count();
    with_pages(|pages| {
        addrs
            .iter()
            .zip(bufs)
            .take_while(|&(addr, &buf)| {
                let Some(page) = pages.get(addr) else {
                    return false;
                };
                // SAFETY: the caller guarantees `PAGE` writable bytes at `buf`.
                unsafe { std::ptr::copy_nonoverlapping(page.as_ptr(), buf, PAGE) };
                true
            })
            .count()
    })
}

/// Whether all of `len` bytes at `address` are mapped.
pub(crate) fn mapped(address: u64, len: usize) -> Option<bool> {
    with_pages(|pages| {
        (address - address % PAGE as u64..address + len as u64)
            .step_by(PAGE)
            .all(|at| pages.contains_key(&at))
    })
}

pub(crate) fn write(address: u64, data: &[u8]) -> Option<SysResult> {
    let fails = fails();
    with_pages(|pages| {
        if fails {
            return Err(SysError::partial_access(
                AccessType::Write(crate::sys::sys_error::WriteType::Bytes(data.len())),
                0,
                address,
            ));
        }
        for (i, &byte) in data.iter().enumerate() {
            let at = address + i as u64;
            let Some(page) = pages.get_mut(&(at - at % PAGE as u64)) else {
                return Err(SysError::partial_access(
                    AccessType::Write(crate::sys::sys_error::WriteType::Bytes(data.len())),
                    i,
                    address,
                ));
            };
            page[(at % PAGE as u64) as usize] = byte;
        }
        Ok(())
    })
}
