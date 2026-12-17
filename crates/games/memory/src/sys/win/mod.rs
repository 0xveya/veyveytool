use {
    crate::{
        address::Address,
        attached,
        sys::{
            sys_error::{AccessType, SysError, SysResult, WriteType},
            write_bytes,
        },
    },
    std::time::Duration,
    windows::Win32::{
        Foundation::{CloseHandle, WAIT_OBJECT_0},
        System::{
            Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory},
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
    let handle = &process.handle;
    unsafe {
        let size = data.len();
        let mut nwritten = 0;

        let result = WriteProcessMemory(
            handle.raw(),
            address as *mut _,
            data.as_ptr() as *const _,
            size,
            Some(&mut nwritten),
        );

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
    }
    Ok(())
}

pub fn spawn_thread_join(thread_start_address: impl Address, thread_code: Vec<u8>) -> SysResult {
    unsafe {
        write_bytes(thread_start_address, &thread_code)?;
        let start: LPTHREAD_START_ROUTINE =
            Some(std::mem::transmute(thread_start_address.u64_address()));
        let process = attached::handle()?;
        let thread_handle = CreateRemoteThread(process.raw(), None, 0, start, None, 0, None)
            .map_err(|err| SysError::RemoteThreadCreate {
                os_error: err.code().0,
            })?;

        let timeout = 2000;
        let wait_result = WaitForSingleObject(thread_handle, timeout);

        let _ = CloseHandle(thread_handle);
        // The remote thread changed memory behind our back.
        crate::frame::invalidate();

        match wait_result {
            WAIT_OBJECT_0 => Ok(()),
            _ => Err(SysError::RemoteThreadReturn {
                timeout: Duration::from_millis(timeout as u64),
            }),
        }
    }
}
