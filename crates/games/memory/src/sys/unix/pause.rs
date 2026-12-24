//! Holding the game still.
use {
    crate::{
        attached::GameProcess,
        sys::sys_error::{PtraceAction, SysError, SysResult},
    },
    nix::{
        sys::signal::{Signal, kill},
        unistd::Pid,
    },
    std::{
        fs,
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
        let was_stopped = threads(pid)?.iter().all(|thread| is_still(thread));
        let paused = Self { pid, was_stopped };
        if !was_stopped {
            kill(pid, Signal::SIGSTOP).map_err(failed)?;
        }
        let start = Instant::now();
        while !threads(pid)?.iter().all(|thread| is_still(thread)) {
            if start.elapsed() > WAIT {
                return Err(SysError::CodeRunning);
            }
            std::thread::sleep(Duration::from_micros(100));
        }
        Ok(paused)
    }

    /// Where each thread goes on.
    pub(crate) fn places(&self) -> SysResult<Vec<u64>> {
        Ok((threads(self.pid)?.iter())
            .filter_map(|thread| {
                let line = fs::read_to_string(thread.join("syscall")).ok()?;
                let ip = line.trim().rsplit_once(" 0x")?.1;
                u64::from_str_radix(ip, 16).ok()
            })
            .collect())
    }
}

impl Drop for Paused {
    fn drop(&mut self) {
        if !self.was_stopped {
            let _ = kill(self.pid, Signal::SIGCONT);
        }
    }
}

fn failed(error: nix::errno::Errno) -> SysError {
    SysError::ptrace(PtraceAction::Wait, error)
}

fn threads(pid: Pid) -> SysResult<Vec<PathBuf>> {
    let threads = fs::read_dir(format!("/proc/{pid}/task")).map_err(|_| SysError::NotAttached)?;
    Ok(threads.flatten().map(|thread| thread.path()).collect())
}

/// Stopped, or gone since it was listed.
fn is_still(thread: &Path) -> bool {
    fs::read_to_string(thread.join("stat")).map_or(true, |stat| {
        // The name before the state may hold anything, also brackets.
        (stat.rsplit_once(") ")).is_some_and(|(_, rest)| rest.starts_with(['T', 't', 'Z', 'X']))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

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
