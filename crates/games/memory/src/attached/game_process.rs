#[cfg(windows)]
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE, STILL_ACTIVE},
    System::Threading::GetExitCodeProcess,
};
use {
    crate::{
        attached::{self, parse::ParseError},
        game_version::GameVersion,
    },
    std::path::PathBuf,
    thiserror::Error,
};

#[derive(Debug, Error)]
#[error("{error_count} error(s) occurred during parsing. Check the log for details.")]
pub struct AttachError {
    pub error_count: usize,
}

#[derive(Debug, Clone)]
pub struct GameProcess {
    pub pid: crate::sys::Pid,
    pub game_version: GameVersion,
    pub comm: String,
    pub exe_path: PathBuf,
    pub module_base: u64,
    pub address_size: AddressSize,
    /// `SizeOfImage` of the main module, from its PE header; 0 when unknown.
    pub image_size: u64,
    pub parse_state: ParseState,
    #[cfg(windows)]
    pub handle: ProcessHandle,
}

/// An owned process handle shared by every clone of a [`GameProcess`]. It is
/// closed when the last clone goes away, so the attached process and the
/// process list can never use a handle the other already closed.
#[cfg(windows)]
#[derive(Debug, Clone, Default)]
pub struct ProcessHandle(Option<std::sync::Arc<OwnedHandle>>);

#[cfg(windows)]
#[derive(Debug)]
struct OwnedHandle(HANDLE);

#[cfg(windows)]
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: we own the handle and this is its only close.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

// SAFETY: a process handle is a kernel object id, usable from any thread.
#[cfg(windows)]
unsafe impl Send for OwnedHandle {}
#[cfg(windows)]
unsafe impl Sync for OwnedHandle {}

#[cfg(windows)]
impl ProcessHandle {
    pub(crate) fn new(handle: HANDLE) -> Self {
        Self(Some(std::sync::Arc::new(OwnedHandle(handle))))
    }

    pub fn raw(&self) -> HANDLE {
        self.0.as_ref().map(|h| h.0).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AddressSize {
    Bits32,
    Bits64,
}

#[derive(Debug, Clone)]
pub enum ParseState {
    Valid,
    Invalid(Vec<ParseError>),
}

impl GameProcess {
    pub fn attach(&self) -> Result<(), AttachError> {
        match &self.parse_state {
            ParseState::Valid => {
                attached::attach_to_process(self.clone());
                Ok(())
            }
            ParseState::Invalid(errors) => {
                let len = errors.len();
                for err in errors {
                    let _ = crate::appdata::log_error(&err);
                }
                Err(AttachError { error_count: len })
            }
        }
    }

    #[cfg(unix)]
    pub fn kill(&self) {
        use nix::sys::signal::{Signal, kill};
        let _ = kill(self.pid.as_nix(), Signal::SIGKILL);
    }

    #[cfg(windows)]
    pub fn kill(&self) {
        unsafe {
            let _ = windows::Win32::System::Threading::TerminateProcess(self.handle.raw(), 1);
        }
    }

    #[cfg(unix)]
    pub fn exists(&self) -> bool {
        use {
            crate::attached::parse::VALID_COMMS,
            std::{fs, path::Path},
        };

        let pid_path = Path::new("/proc").join(format!("{}", self.pid));
        let comm_path = Path::new(&pid_path).join("comm");
        if Path::exists(&pid_path)
            && let Ok(comm) = fs::read_to_string(comm_path)
            && VALID_COMMS.iter().any(|(name, _)| &comm.trim() == name)
        {
            return true;
        }
        false
    }

    #[cfg(windows)]
    pub fn exists(&self) -> bool {
        let handle = self.handle.raw();
        if handle.is_invalid() || handle.0.is_null() {
            return false;
        }

        unsafe {
            let mut exit_code: u32 = 0;
            let _ = GetExitCodeProcess(handle, &mut exit_code);
            exit_code == STILL_ACTIVE.0 as u32
        }
    }

    #[cfg(unix)]
    pub fn uptime(&self) -> f64 {
        (|| -> Option<f64> {
            use std::fs;

            let stat = fs::read_to_string(format!("/proc/{}/stat", self.pid)).ok()?;
            let start_ticks: f64 = stat.split_whitespace().nth(21)?.parse().ok()?;

            let system_uptime_str = fs::read_to_string("/proc/uptime").ok()?;
            let system_uptime: f64 = system_uptime_str.split_whitespace().next()?.parse().ok()?;

            let system_tick_rate = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as f64;

            Some(system_uptime - start_ticks / system_tick_rate)
        })()
        .unwrap_or(0.0)
    }

    #[cfg(windows)]
    pub fn uptime(&self) -> f64 {
        unsafe {
            use windows::Win32::{
                Foundation::FILETIME,
                System::{SystemInformation::GetSystemTimeAsFileTime, Threading::GetProcessTimes},
            };

            let mut creation = FILETIME::default();
            let mut exit = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();

            let _ = GetProcessTimes(
                self.handle.raw(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            );
            let now = GetSystemTimeAsFileTime();

            let creation = ((creation.dwHighDateTime as u64) << 32) | creation.dwLowDateTime as u64;
            let now = ((now.dwHighDateTime as u64) << 32) | now.dwLowDateTime as u64;

            (now - creation) as f64 / 10_000_000.0
        }
    }
}
