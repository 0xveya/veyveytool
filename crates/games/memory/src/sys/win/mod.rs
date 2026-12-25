mod pause;
pub(super) use pause::Paused;

use {
    crate::{
        address::Address,
        attached,
        sys::{
            Access,
            sys_error::{AccessType, SysError, SysResult, WriteType},
            write_bytes,
        },
    },
    std::{
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        time::Duration,
    },
    windows::Win32::{
        Foundation::{HANDLE, WAIT_OBJECT_0},
        System::{
            Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory},
            Memory::{
                MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE, PAGE_EXECUTE_READ,
                PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_READWRITE, PAGE_WRITECOPY,
                VirtualQueryEx,
            },
            Threading::{CreateRemoteThread, LPTHREAD_START_ROUTINE, WaitForSingleObject},
        },
    },
};

/// One exact read of the attached process.
#[track_caller]
pub(super) fn read_remote(address: u64, buf: &mut [u8]) -> SysResult {
    // SAFETY: `buf` is valid for `buf.len()` bytes of writes.
    unsafe { read_raw(address, buf.as_mut_ptr(), buf.len()) }
}

/// # Safety
/// `buf` must be valid for `size` bytes of writes; it may be uninitialized.
unsafe fn read_raw(address: u64, buf: *mut u8, size: usize) -> SysResult {
    let mut nread = 0;
    let handle = attached::handle()?;
    // SAFETY: the caller guarantees `size` writable bytes at `buf`; `address` is
    // only read by the kernel in the other process.
    let result = unsafe {
        ReadProcessMemory(
            handle.raw(),
            address as *const _,
            buf.cast(),
            size,
            Some(&mut nread),
        )
    };

    if result.is_err() {
        return Err(SysError::io(
            AccessType::Read("bytes"),
            address,
            std::io::Error::last_os_error(),
        ));
    }

    if nread != size {
        return Err(SysError::partial_access(
            AccessType::Read("bytes"),
            nread,
            address,
        ));
    }

    Ok(())
}

/// Reads whole pages and returns how many leading pages arrived complete.
/// Windows has no vectored read, so this is one call per page.
///
/// # Safety
/// Every pointer in `bufs` must be valid for `PAGE` bytes of writes and the
/// buffers must not overlap.
pub(super) unsafe fn read_pages(addrs: &[u64], bufs: &[*mut u8]) -> usize {
    use crate::frame::PAGE;
    addrs
        .iter()
        .zip(bufs)
        .take_while(|&(&addr, &buf)| {
            super::count_read();
            // SAFETY: the caller guarantees `PAGE` writable bytes at `buf`.
            unsafe { read_raw(addr, buf, PAGE) }.is_ok()
        })
        .count()
}

#[track_caller]
pub(super) fn write_remote(
    process: &attached::GameProcess,
    address: u64,
    data: &[u8],
) -> SysResult {
    let size = data.len();
    let mut nwritten = 0;
    // SAFETY: `data` is readable for `size` bytes; `address` is only written by
    // the kernel in the other process.
    let result = unsafe {
        WriteProcessMemory(
            process.handle.raw(),
            address as *mut _,
            data.as_ptr().cast(),
            size,
            Some(&mut nwritten),
        )
    };

    if result.is_err() {
        return Err(SysError::io(
            AccessType::Write(WriteType::Bytes(size)),
            address,
            std::io::Error::last_os_error(),
        ));
    }
    if nwritten != size {
        return Err(SysError::partial_access(
            AccessType::Write(WriteType::Bytes(size)),
            nwritten,
            address,
        ));
    }
    Ok(())
}

/// Whether the game's code has `access` to all of `len` bytes at `address`.
pub(super) fn allows(address: u64, len: u64, access: Access) -> SysResult<bool> {
    let handle = attached::handle()?;
    let (mut at, end) = (address, address + len);
    while at < end {
        let mut info = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: `info` is a live local of the size passed.
        let written = unsafe {
            VirtualQueryEx(
                handle.raw(),
                Some(at as *const _),
                &mut info,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if written == 0 {
            return Err(SysError::io(
                AccessType::Read("memory map"),
                at,
                std::io::Error::last_os_error(),
            ));
        }
        let writable = [
            PAGE_READWRITE,
            PAGE_WRITECOPY,
            PAGE_EXECUTE_READWRITE,
            PAGE_EXECUTE_WRITECOPY,
        ];
        let executable = [
            PAGE_EXECUTE,
            PAGE_EXECUTE_READ,
            PAGE_EXECUTE_READWRITE,
            PAGE_EXECUTE_WRITECOPY,
        ];
        // `WriteProcessMemory` gets past read-only code by itself.
        let allowed = match access {
            Access::Write => writable.contains(&info.Protect),
            Access::Execute => executable.contains(&info.Protect),
        };
        if info.State != MEM_COMMIT || !allowed {
            return Ok(false);
        }
        at = info.BaseAddress as u64 + info.RegionSize as u64;
    }
    Ok(true)
}

/// The thread of a remote call.
pub(super) struct Running(OwnedHandle);

impl Running {
    /// Whether it still runs after this time.
    fn runs_for(&self, time: Duration) -> bool {
        // SAFETY: the handle is open as long as `self`.
        let waited =
            unsafe { WaitForSingleObject(HANDLE(self.0.as_raw_handle()), time.as_millis() as u32) };
        waited != WAIT_OBJECT_0
    }

    pub(super) fn is_running(&self) -> bool {
        self.runs_for(Duration::ZERO)
    }
}

pub fn spawn_thread_join(thread_start_address: impl Address, thread_code: Vec<u8>) -> SysResult {
    const TIMEOUT: Duration = Duration::from_secs(2);

    super::ensure_no_late_call()?;
    let game = attached::pid()?;
    write_bytes(thread_start_address, &thread_code)?;
    // SAFETY: `LPTHREAD_START_ROUTINE` is a nullable function pointer, the same
    // size as the address. This process never calls it.
    let start = unsafe {
        std::mem::transmute::<u64, LPTHREAD_START_ROUTINE>(thread_start_address.u64_address())
    };
    let process = attached::handle()?;
    // SAFETY: the thread runs in the other process, on the code written above.
    let thread = unsafe { CreateRemoteThread(process.raw(), None, 0, start, None, 0, None) }
        .map_err(|err| SysError::RemoteThreadCreate {
            os_error: err.code().0,
        })?;
    // SAFETY: `thread` was just opened by us and has no other owner.
    let thread = Running(unsafe { OwnedHandle::from_raw_handle(thread.0) });
    let finished = !thread.runs_for(TIMEOUT);
    // The remote thread changed memory behind our back.
    crate::frame::invalidate();

    if finished {
        Ok(())
    } else {
        super::late::remember(game, thread);
        Err(SysError::RemoteThreadReturn { timeout: TIMEOUT })
    }
}
