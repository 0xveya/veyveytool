//! Holding the game still.
use {
    crate::{
        attached::GameProcess,
        sys::sys_error::{PtraceAction, SysError, SysResult},
    },
    nix::{
        errno::Errno,
        sys::signal::{Signal, kill},
        unistd::Pid,
    },
    std::{
        fs,
        io::ErrorKind,
        path::{Path, PathBuf},
        time::{Duration, Instant},
    },
};

/// Threads in the middle of a disk access take a moment to stop.
const WAIT: Duration = Duration::from_millis(200);

/// No thread of the game runs as long as this exists.
pub(crate) struct Paused {
    pid: Pid,
    /// It stood still before, for instance in a debugger, and stays so.
    was_stopped: bool,
}

impl Paused {
    pub(crate) fn new(process: &GameProcess) -> SysResult<Self> {
        Self::pause(process.pid.as_nix())
    }

    fn pause(pid: Pid) -> SysResult<Self> {
        let was_stopped = are_still(pid)?;
        let paused = Self { pid, was_stopped };
        if !was_stopped {
            kill(pid, Signal::SIGSTOP).map_err(failed)?;
        }
        let start = Instant::now();
        while !are_still(pid)? {
            if start.elapsed() > WAIT {
                return Err(SysError::CodeRunning);
            }
            std::thread::sleep(Duration::from_micros(100));
        }
        Ok(paused)
    }

    /// Where each thread goes on.
    pub(crate) fn places(&self) -> SysResult<Vec<u64>> {
        let mut places = Vec::new();
        for thread in threads(self.pid)? {
            if let Some(line) = read(&thread.join("syscall"))? {
                places.push(place(&line).ok_or(SysError::CodeRunning)?);
            }
        }
        Ok(places)
    }
}

impl Drop for Paused {
    fn drop(&mut self) {
        if !self.was_stopped {
            let _ = kill(self.pid, Signal::SIGCONT);
        }
    }
}

fn failed(error: Errno) -> SysError {
    SysError::ptrace(PtraceAction::Wait, error)
}

fn threads(pid: Pid) -> SysResult<Vec<PathBuf>> {
    let threads = fs::read_dir(format!("/proc/{pid}/task")).map_err(|_| SysError::NotAttached)?;
    (threads.map(|thread| thread.map(|thread| thread.path())))
        .collect::<Result<_, _>>()
        .map_err(|_| SysError::CodeRunning)
}

/// What a file of a thread says, `None` if the thread is gone. Anything else
/// that goes wrong is an error, as the thread may be running.
fn read(file: &Path) -> SysResult<Option<String>> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(error)
            if error.kind() == ErrorKind::NotFound
                || error.raw_os_error() == Some(Errno::ESRCH as i32) =>
        {
            Ok(None)
        }
        Err(_) => Err(SysError::CodeRunning),
    }
}

fn are_still(pid: Pid) -> SysResult<bool> {
    for thread in threads(pid)? {
        if read(&thread.join("stat"))?.is_some_and(|stat| !is_still(&stat)) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_still(stat: &str) -> bool {
    // The name before the state may hold anything, also brackets.
    (stat.rsplit_once(") ")).is_some_and(|(_, rest)| rest.starts_with(['T', 't', 'Z', 'X']))
}

/// The last number in `/proc/…/syscall`. A thread that runs has none.
fn place(line: &str) -> Option<u64> {
    u64::from_str_radix(line.trim().rsplit_once(" 0x")?.1, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn a_thread_that_cant_be_told_to_stand_still_runs() {
        assert!(is_still("12 (a) R (b) T 1 2"));
        for running in ["12 (a) T) R 1 2", "12 (game) D 1", "12", ""] {
            assert!(!is_still(running), "{running}");
        }
        assert_eq!(place("0 0x1 0x2 0x7ffd10 0x7f8a1c\n"), Some(0x7f_8a1c));
        assert_eq!(place("-1 0x7ffd10 0x1400\n"), Some(0x1400));
        for unknown in ["running\n", ""] {
            assert_eq!(place(unknown), None);
        }
        let folder = std::env::temp_dir();
        assert!(matches!(
            read(&folder.join("veyveytool-no-such-thread")),
            Ok(None)
        ));
        assert!(matches!(read(&folder), Err(SysError::CodeRunning)));
    }

    #[test]
    fn a_paused_game_stands_still_and_goes_on_afterwards() {
        let mut child = Command::new("sh")
            .args(["-c", "while :; do :; done"])
            .spawn()
            .unwrap();
        let pid = Pid::from_raw(child.id() as i32);
        let state = || {
            let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
            stat.rsplit_once(") ").unwrap().1.chars().next().unwrap()
        };
        let paused = Paused::pause(pid).unwrap();
        let still = state();
        let places = paused.places().unwrap();
        drop(Paused::pause(pid).unwrap());
        let kept = state();
        drop(paused);
        let runs = (0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(5));
            state() == 'R'
        });
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!((still, kept, runs), ('T', 'T', true));
        assert_eq!(places.len(), 1);
        assert_ne!(places[0], 0);
    }
}
