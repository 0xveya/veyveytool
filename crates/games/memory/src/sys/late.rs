//! Remote calls that took longer than anyone waited for them. The game may
//! still run their code and read their arguments, so nothing may replace those.
use {
    super::{Pid, os, sys_error::SysError, sys_error::SysResult},
    std::sync::{Mutex, MutexGuard, PoisonError},
};

static CALLS: Mutex<Vec<(Pid, os::Running)>> = Mutex::new(Vec::new());

/// The calls that are still running.
fn calls() -> MutexGuard<'static, Vec<(Pid, os::Running)>> {
    let mut calls = CALLS.lock().unwrap_or_else(PoisonError::into_inner);
    calls.retain(|(_, call)| call.is_running());
    calls
}

pub(super) fn remember(pid: Pid, call: os::Running) {
    calls().push((pid, call));
}

fn ensure_none_in(pid: Pid) -> SysResult {
    if calls().iter().any(|(game, _)| *game == pid) {
        return Err(SysError::RemoteCallRunning);
    }
    Ok(())
}

/// Fails while the attached game runs a call nobody waits for any more.
pub fn ensure_no_late_call() -> SysResult {
    ensure_none_in(crate::attached::pid()?)
}

/// Whether the game got to run a call that failed like this.
pub fn may_have_run(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref(),
        Some(SysError::RemoteThreadReturn { .. })
    )
}

#[cfg(all(test, unix))]
mod tests {
    use {
        super::*,
        std::sync::atomic::{AtomicU8, Ordering},
    };

    #[test]
    fn a_late_call_is_in_the_way_until_it_is_over() {
        let flag = AtomicU8::new(1);
        let this = Pid::new(std::process::id());
        let call = os::Running::new(this, flag.as_ptr() as u64);
        remember(this, call);
        assert!(matches!(
            ensure_none_in(this),
            Err(SysError::RemoteCallRunning)
        ));
        assert!(ensure_none_in(Pid::new(0)).is_ok(), "another game");
        flag.store(0, Ordering::SeqCst);
        assert!(ensure_none_in(this).is_ok());
    }

    #[test]
    fn a_game_that_ended_runs_nothing() {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = Pid::new(child.id());
        child.wait().unwrap();
        assert!(!os::Running::new(pid, 0x1000).is_running());
    }
}
