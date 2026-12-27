//! Holding the game still.
use {
    crate::{
        attached::{self, GameProcess},
        sys::sys_error::{SysError, SysResult},
    },
    std::{
        collections::HashSet,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    windows::Win32::{
        Foundation::{ERROR_NO_MORE_FILES, HANDLE},
        System::{
            Diagnostics::{
                Debug::{
                    CONTEXT, CONTEXT_CONTROL_AMD64, FlushInstructionCache, GetThreadContext,
                    WOW64_CONTEXT, WOW64_CONTEXT_CONTROL, Wow64GetThreadContext,
                },
                ToolHelp::{
                    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First,
                    Thread32Next,
                },
            },
            Threading::{
                OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT,
                THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
            },
        },
    },
};

/// How often to look for threads that still run.
const ROUNDS: u32 = 50;

/// No thread of the game runs as long as this exists.
pub(crate) struct Paused<'a> {
    process: &'a GameProcess,
    threads: Vec<OwnedHandle>,
}

impl<'a> Paused<'a> {
    pub(crate) fn new(process: &'a GameProcess) -> SysResult<Self> {
        let mut paused = Self {
            process,
            threads: Vec::new(),
        };
        let mut stopped = HashSet::new();
        // A thread that wasn't stopped yet may have started another. One that
        // can't be stopped is about to end, or else nothing may be changed.
        for _ in 0..ROUNDS {
            let ids = thread_ids(process.pid.as_u32())?;
            let new: Vec<_> = ids.into_iter().filter(|id| !stopped.contains(id)).collect();
            if new.is_empty() {
                return Ok(paused);
            }
            for id in new {
                let access = THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION;
                // SAFETY: no pointers are passed; a thread that has ended
                // only makes the call fail.
                let Ok(thread) = (unsafe { OpenThread(access, false, id) }) else {
                    continue;
                };
                // SAFETY: `thread` was just opened by us and has no other owner.
                let owned = unsafe { OwnedHandle::from_raw_handle(thread.0) };
                // SAFETY: the handle is open.
                if unsafe { SuspendThread(thread) } != u32::MAX {
                    paused.threads.push(owned);
                    stopped.insert(id);
                }
            }
        }
        Err(SysError::CodeRunning)
    }

    /// Where each thread goes on.
    pub(crate) fn places(&self) -> SysResult<Vec<u64>> {
        // Also waits until the thread has really stopped.
        (self.threads.iter())
            .map(|thread| {
                let thread = HANDLE(thread.as_raw_handle());
                if attached::is_32() {
                    let mut context = WOW64_CONTEXT {
                        ContextFlags: WOW64_CONTEXT_CONTROL,
                        ..Default::default()
                    };
                    // SAFETY: the handle is open and `context` is ours.
                    unsafe { Wow64GetThreadContext(thread, &mut context) }
                        .map(|()| u64::from(context.Eip))
                } else {
                    /// Windows wants it aligned.
                    #[repr(align(16))]
                    struct Aligned(CONTEXT);
                    let mut context = Aligned(CONTEXT {
                        ContextFlags: CONTEXT_CONTROL_AMD64,
                        ..Default::default()
                    });
                    // SAFETY: the handle is open and `context` is ours.
                    unsafe { GetThreadContext(thread, &mut context.0) }.map(|()| context.0.Rip)
                }
                .map_err(|_| SysError::CodeRunning)
            })
            .collect()
    }
}

impl Drop for Paused<'_> {
    fn drop(&mut self) {
        // SAFETY: the handles are open; each thread was stopped once by us.
        unsafe {
            let _ = FlushInstructionCache(self.process.handle.raw(), None, 0);
            for thread in &self.threads {
                ResumeThread(HANDLE(thread.as_raw_handle()));
            }
        }
    }
}

fn thread_ids(pid: u32) -> SysResult<Vec<u32>> {
    // SAFETY: no pointers are passed.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }
        .map_err(|_| SysError::CodeRunning)?;
    // SAFETY: `snapshot` was just opened by us and has no other owner.
    let _owned = unsafe { OwnedHandle::from_raw_handle(snapshot.0) };
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut ids = Vec::new();
    // SAFETY: the snapshot is open and `entry` says how long it is.
    let mut more = unsafe { Thread32First(snapshot, &mut entry) };
    while more.is_ok() {
        if entry.th32OwnerProcessID == pid {
            ids.push(entry.th32ThreadID);
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot, &mut entry) };
    }
    // The list has to be whole, and a game that runs has threads.
    let is_whole = more.is_err_and(|error| error.code() == ERROR_NO_MORE_FILES.to_hresult());
    if is_whole && !ids.is_empty() {
        Ok(ids)
    } else {
        Err(SysError::CodeRunning)
    }
}
