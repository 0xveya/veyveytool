mod pause;
pub(super) use pause::Paused;

use {
    crate::{
        address::{Address, POINTER},
        attached,
        slice_ops::{SliceError, write_to_slice},
        sys::{
            ASM32, ASM64, Access, Pid, read,
            sys_error::{AccessType, PtraceAction, SysError, SysResult, WriteType},
            write, write_bytes,
        },
    },
    libc::{NT_PRSTATUS, PTRACE_GETREGSET, PTRACE_SETREGSET},
    nix::sys::{
        ptrace::{
            self,
            regset::{NT_PRFPREG, NT_PRSTATUS},
        },
        uio::{RemoteIoVec, process_vm_readv, process_vm_writev},
        wait::waitpid,
    },
    std::{
        io::{IoSlice, IoSliceMut},
        mem::zeroed,
        ptr,
        sync::{LazyLock, Mutex},
        thread,
        time::{Duration, Instant},
    },
};

static PTRACE_MUTEX: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
const REMOTE_THREAD_TIMEOUT: Duration = Duration::from_secs(2);

/// One exact read of the attached process; counted for `agent bench`.
#[track_caller]
pub(super) fn read_remote(address: u64, buf: &mut [u8]) -> SysResult {
    read_process(pid()?, address, buf)
}

/// One exact read of any process.
#[track_caller]
fn read_process(pid: nix::unistd::Pid, address: u64, buf: &mut [u8]) -> SysResult {
    let size = buf.len();
    let remote_iov = RemoteIoVec {
        base: address as usize,
        len: size,
    };

    let nread =
        process_vm_readv(pid, &mut [IoSliceMut::new(buf)], &[remote_iov]).map_err(|err| {
            SysError::io(
                AccessType::Read("bytes"),
                address,
                std::io::Error::from(err),
            )
        })?;
    if nread != size {
        return Err(SysError::partial_access(
            AccessType::Read("bytes"),
            nread,
            address,
        ));
    }
    Ok(())
}

/// Reads whole pages in one `process_vm_readv` and returns how many leading
/// pages arrived complete; the kernel stops at the first unreadable one.
/// Uses raw iovecs: the buffers may be uninitialized until the kernel fills
/// them, so no `&mut [u8]` is formed over them here.
///
/// # Safety
/// Every pointer in `bufs` must be valid for `PAGE` bytes of writes and the
/// buffers must not overlap.
pub(super) unsafe fn read_pages(addrs: &[u64], bufs: &[*mut u8]) -> usize {
    use crate::frame::{PAGE, SLOTS};
    let len = addrs.len().min(bufs.len()).min(SLOTS);
    let Ok(pid) = pid() else { return 0 };
    super::count_read();
    let empty = libc::iovec {
        iov_base: ptr::null_mut(),
        iov_len: 0,
    };
    let mut local = [empty; SLOTS];
    let mut remote = [empty; SLOTS];
    for i in 0..len {
        local[i] = libc::iovec {
            iov_base: bufs[i].cast(),
            iov_len: PAGE,
        };
        remote[i] = libc::iovec {
            iov_base: addrs[i] as usize as *mut libc::c_void,
            iov_len: PAGE,
        };
    }
    // SAFETY: `local` describes caller-guaranteed writable, disjoint buffers;
    // `remote` is only read by the kernel in the other process.
    let read = unsafe {
        libc::process_vm_readv(
            pid.as_raw(),
            local.as_ptr(),
            len as libc::c_ulong,
            remote.as_ptr(),
            len as libc::c_ulong,
            0,
        )
    };
    if read < 0 { 0 } else { read as usize / PAGE }
}

#[track_caller]
pub(super) fn write_remote(
    process: &attached::GameProcess,
    address: u64,
    data: &[u8],
) -> SysResult {
    let pid = process.pid.as_nix();
    let size = data.len();
    let local_iov = IoSlice::new(data);
    let remote_iov = RemoteIoVec {
        base: address as usize,
        len: size,
    };

    let nwritten = match process_vm_writev(pid, &[local_iov], &[remote_iov]) {
        Ok(n) => n,
        Err(err) => {
            return Err(SysError::io(
                AccessType::Write(WriteType::Bytes(size)),
                address,
                std::io::Error::from(err),
            ));
        }
    };
    if nwritten != size {
        return Err(SysError::partial_access(
            AccessType::Write(WriteType::Bytes(size)),
            nwritten,
            address,
        ));
    }
    Ok(())
}

/// A remote call and the flag it clears when it is over.
pub(super) struct Running {
    pid: Pid,
    flag: u64,
}

impl Running {
    pub(super) fn new(pid: Pid, flag: u64) -> Self {
        Self { pid, flag }
    }

    /// Whether it still runs. A process that can't be read any more ended.
    pub(super) fn is_running(&self) -> bool {
        let mut flag = [0];
        read_process(self.pid.as_nix(), self.flag, &mut flag).is_ok() && flag != [0]
    }
}

pub fn spawn_thread_join(
    spawn_code_address: impl Address,
    thread_start_address: impl Address,
    mut thread_code: Vec<u8>,
    create_thread_ptr_loc: impl Address,
    close_handle_ptr_loc: impl Address,
) -> SysResult {
    super::ensure_no_late_call()?;
    let game = attached::pid()?;
    let running_flag = thread_start_address.u64_address().saturating_sub(1);
    write::<u8>(running_flag, 0x1)?;

    if attached::is_32() {
        append_32bit_flag_setter(thread_start_address.u64_address(), &mut thread_code)?;
        write_bytes(thread_start_address, &thread_code)?;
        run_win32_thread(
            spawn_code_address,
            thread_start_address,
            create_thread_ptr_loc,
            close_handle_ptr_loc,
        )?;
    } else {
        append_64bit_flag_setter(thread_start_address.u64_address(), &mut thread_code)?;
        write_bytes(thread_start_address, &thread_code)?;
        run_win64_thread(
            spawn_code_address,
            thread_start_address,
            create_thread_ptr_loc,
            close_handle_ptr_loc,
        )?;
    }

    let start = Instant::now();
    let timeout = REMOTE_THREAD_TIMEOUT;
    loop {
        // The remote thread changes memory behind our back.
        crate::frame::invalidate();
        if read::<u8>(running_flag)? == 0x0 {
            crate::frame::invalidate();
            return Ok(());
        }
        if start.elapsed() > timeout {
            super::late::remember(game, Running::new(game, running_flag));
            return Err(SysError::RemoteThreadReturn { timeout });
        }
        thread::sleep(Duration::from_micros(200))
    }
}

/// Whether the game's code has `access` to all of `len` bytes at `address`.
pub(super) fn allows(address: u64, len: u64, access: Access) -> SysResult<bool> {
    let path = format!("/proc/{}/maps", pid()?);
    let maps = std::fs::read_to_string(path)
        .map_err(|e| SysError::io(AccessType::Read("memory map"), address, e))?;
    Ok(covered(&maps, address, len, access))
}

/// Whether the lines of `/proc/PID/maps` cover the range with `access`. Only
/// writable pages can be written from outside either.
fn covered(maps: &str, address: u64, len: u64, access: Access) -> bool {
    let needed = match access {
        Access::Write => "rw",
        Access::Execute => "rwx",
    };
    let (mut at, end) = (address, address + len);
    for line in maps.lines() {
        let mut fields = line.split_whitespace();
        let (Some(range), Some(allowed)) = (fields.next(), fields.next()) else {
            continue;
        };
        let Some((from, to)) = range.split_once('-') else {
            continue;
        };
        let (Ok(from), Ok(to)) = (u64::from_str_radix(from, 16), u64::from_str_radix(to, 16))
        else {
            continue;
        };
        if (from..to).contains(&at) && needed.chars().all(|c| allowed.contains(c)) {
            at = to;
        }
    }
    at >= end
}

/// Register restore run before detaching. `Fn`, so a failed restore can be
/// retried by the drop fallback.
type Restore = Box<dyn Fn(nix::unistd::Pid) -> SysResult>;
type Completion = Box<dyn Fn(nix::unistd::Pid) -> SysResult<bool>>;

/// A short-lived attachment. Interrupt stops are distinct from the game's
/// signals and don't leave a queued SIGSTOP behind after a timeout.
struct Traced {
    pid: nix::unistd::Pid,
    deadline: Instant,
    restore: Option<Restore>,
    completion: Option<Completion>,
    pending: Option<nix::sys::signal::Signal>,
    stopped: bool,
    attached: bool,
}

impl Traced {
    fn attach(pid: nix::unistd::Pid, deadline: Instant) -> SysResult<Self> {
        let mut traced = Self {
            pid,
            deadline,
            restore: None,
            completion: None,
            pending: None,
            stopped: false,
            attached: false,
        };
        match ptrace::seize(pid, ptrace::Options::empty()) {
            Ok(()) => {}
            // An earlier call on this thread lost its attachment (the game
            // stopped only after cleanup gave up), leaving the game frozen.
            // Take it back so this call resumes it.
            Err(nix::errno::Errno::EPERM) if traced_by_this_thread(pid) => {
                traced.attached = true;
                if tracing_stopped(pid) {
                    traced.stopped = true;
                    return Ok(traced);
                }
            }
            Err(e) => return Err(SysError::ptrace(PtraceAction::Attach, e)),
        }
        traced.attached = true;
        traced.interrupt()?;
        Ok(traced)
    }

    fn interrupt(&mut self) -> SysResult {
        if let Err(e) = ptrace::interrupt(self.pid) {
            // Not ours any more: the game ended.
            self.attached &= e != nix::errno::Errno::ESRCH;
            return Err(SysError::ptrace(PtraceAction::Wait, e));
        }
        let signal = self.wait_stop()?;
        // Completion can win the race with a timeout interrupt. Only the
        // trampoline's own trap may be consumed during cleanup.
        self.pending = if self.completed(signal)? {
            None
        } else {
            signal
        };
        Ok(())
    }

    /// None denotes an interrupt stop. The same deadline applies across
    /// retries and signal delivery, even if the game never stops.
    fn wait_stop(&mut self) -> SysResult<Option<nix::sys::signal::Signal>> {
        use nix::{
            errno::Errno,
            sys::wait::{WaitPidFlag, WaitStatus},
        };
        loop {
            match waitpid(self.pid, Some(WaitPidFlag::WNOHANG)) {
                Err(Errno::EINTR) => {}
                Err(e) => {
                    // Without a child to wait for, the game ended.
                    self.attached &= e != Errno::ECHILD;
                    return Err(SysError::ptrace(PtraceAction::Wait, e));
                }
                Ok(WaitStatus::Stopped(_, signal)) => {
                    self.stopped = true;
                    return Ok(Some(signal));
                }
                Ok(WaitStatus::PtraceEvent(_, _, _)) => {
                    self.stopped = true;
                    return Ok(None);
                }
                Ok(WaitStatus::Exited(..) | WaitStatus::Signaled(..)) => {
                    self.attached = false;
                    return Err(SysError::ptrace(PtraceAction::Wait, Errno::ESRCH));
                }
                Ok(_) => thread::sleep(Duration::from_micros(100)),
            }
            self.check_deadline()?;
        }
    }

    fn check_deadline(&self) -> SysResult {
        if Instant::now() >= self.deadline {
            return Err(SysError::RemoteThreadStartTimeout {
                timeout: REMOTE_THREAD_TIMEOUT,
            });
        }
        Ok(())
    }

    fn completed(&self, signal: Option<nix::sys::signal::Signal>) -> SysResult<bool> {
        if signal == Some(nix::sys::signal::Signal::SIGTRAP)
            && let Some(done) = &self.completion
        {
            return done(self.pid);
        }
        Ok(false)
    }

    fn run(&mut self, done: impl Fn(nix::unistd::Pid) -> SysResult<bool> + 'static) -> SysResult {
        self.completion = Some(Box::new(done));
        struct Invalidate;
        impl Drop for Invalidate {
            fn drop(&mut self) {
                crate::frame::invalidate();
            }
        }
        let _invalidate = Invalidate;
        loop {
            self.check_deadline()?;
            ptrace::cont(self.pid, self.pending)
                .map_err(|e| SysError::ptrace(PtraceAction::Cont, e))?;
            self.pending = None;
            self.stopped = false;
            let signal = self.wait_stop()?;
            if self.completed(signal)? {
                return Ok(());
            }
            self.pending = signal;
        }
    }

    fn finish(mut self) -> SysResult {
        self.restore_and_detach()
    }

    fn restore_and_detach(&mut self) -> SysResult {
        if !self.stopped {
            self.interrupt()?;
        }
        if let Some(restore) = &self.restore {
            restore(self.pid)?;
            self.restore = None;
        }
        ptrace::detach(self.pid, self.pending)
            .map_err(|e| SysError::ptrace(PtraceAction::Detach, e))?;
        self.attached = false;
        Ok(())
    }
}

impl Drop for Traced {
    fn drop(&mut self) {
        if self.attached {
            // Reserve a separate, bounded opportunity to stop and restore
            // the thread even when the operation spent its entire budget.
            self.deadline = Instant::now() + REMOTE_THREAD_TIMEOUT;
            if self.restore_and_detach().is_err() && self.attached {
                self.detach_when_stopped();
            }
        }
    }
}

impl Traced {
    /// Detach only works on a stopped tracee. A slow game (unfocused, or on
    /// a hidden workspace) can take longer than the budget to reach the
    /// interrupt stop; detaching before that fails and the stop would then
    /// freeze the game for good. Keep waiting for it.
    fn detach_when_stopped(&mut self) {
        self.deadline = Instant::now() + STALE_STOP_WAIT;
        // Never detach before the registers are back: the game would run on
        // in the trampoline.
        while self.attached && self.restore_and_detach().is_err() && self.check_deadline().is_ok() {
            thread::sleep(Duration::from_millis(5));
            // What it was before may be wrong, when the game was killed.
            self.stopped = tracing_stopped(self.pid);
        }
    }
}

/// How long cleanup keeps waiting for a slow game to stop before giving up.
const STALE_STOP_WAIT: Duration = Duration::from_secs(15);

fn proc_status(pid: nix::unistd::Pid, key: &str) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix(key).map(|v| v.trim().to_owned()))
}

/// This thread is already the tracer, from an attachment it lost track of.
fn traced_by_this_thread(pid: nix::unistd::Pid) -> bool {
    proc_status(pid, "TracerPid:").is_some_and(|tracer| tracer == nix::unistd::gettid().to_string())
}

fn tracing_stopped(pid: nix::unistd::Pid) -> bool {
    proc_status(pid, "State:").is_some_and(|state| state.starts_with('t'))
}

/// True when `ip` is inside the game's own code. Hijacking Wine or a syscall
/// is unsafe; unfocused games may stay outside game code for a while.
fn in_game_code(ip: u64) -> bool {
    let start = attached::module_base();
    let size = match attached::image_size() {
        0 => 0x5e0_3000, // Unknown size: the largest supported image.
        size => size,
    };
    start != 0 && start < ip && ip < start.saturating_add(size)
}

/// Writes the trampoline that creates the remote thread. Returns its flag and
/// the instruction pointer after its final `int3`.
fn write_trampoline(
    asm: &veyveytool_memory::asm::AsmFolder,
    spawn_code_address: impl Address,
    thread_start_address: impl Address,
    create_thread_ptr_loc: impl Address,
    close_handle_ptr_loc: impl Address,
) -> SysResult<(u64, u64)> {
    let flag_loc = spawn_code_address.u64_address().saturating_sub(1);
    let mut fun = asm.get_function("run_thread");
    fun.patch::<POINTER>("code_address", thread_start_address.u64_address());
    fun.patch::<POINTER>("create_thread", create_thread_ptr_loc.u64_address());
    fun.patch::<POINTER>("close_handle", close_handle_ptr_loc.u64_address());
    fun.patch::<POINTER>("flag_loc", flag_loc);
    write::<u8>(flag_loc, 0x0)?;
    write_bytes(spawn_code_address, &fun.bytes)?;
    let trap_ip = spawn_code_address.u64_address() + fun.bytes.len() as u64;
    Ok((flag_loc, trap_ip))
}

fn run_win64_thread(
    spawn_code_address: impl Address,
    thread_start_address: impl Address,
    create_thread_ptr_loc: impl Address,
    close_handle_ptr_loc: impl Address,
) -> SysResult {
    let pid = pid()?;
    let start = Instant::now();

    loop {
        if start.elapsed() > REMOTE_THREAD_TIMEOUT {
            return Err(SysError::RemoteThreadStartTimeout {
                timeout: REMOTE_THREAD_TIMEOUT,
            });
        }

        let lock = PTRACE_MUTEX
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut traced = Traced::attach(pid, start + REMOTE_THREAD_TIMEOUT)?;
        let original_regs = ptrace::getregset::<NT_PRSTATUS>(pid)
            .map_err(|e| SysError::ptrace(PtraceAction::GetRegs, e))?;

        if traced.pending.is_some() || !in_game_code(original_regs.rip) {
            traced.finish()?;
            drop(lock);
            thread::sleep(Duration::from_millis(1));
            continue;
        }

        let original_fp_regs = ptrace::getregset::<NT_PRFPREG>(pid)
            .map_err(|e| SysError::ptrace(PtraceAction::GetRegs, e))?;
        traced.restore = Some(Box::new(move |pid| {
            ptrace::setregset::<NT_PRSTATUS>(pid, original_regs)
                .and_then(|()| ptrace::setregset::<NT_PRFPREG>(pid, original_fp_regs))
                .map_err(|e| SysError::ptrace(PtraceAction::SetRegs, e))
        }));

        let (flag_loc, trap_ip) = write_trampoline(
            &ASM64,
            spawn_code_address,
            thread_start_address,
            create_thread_ptr_loc,
            close_handle_ptr_loc,
        )?;

        let mut regs = original_regs;
        regs.rip = spawn_code_address.u64_address();
        regs.rsp = regs.rsp.checked_sub(0x100).ok_or(SysError::ptrace(
            PtraceAction::SetRegs,
            nix::errno::Errno::EFAULT,
        ))? & !0xfu64;
        ptrace::setregset::<NT_PRSTATUS>(pid, regs)
            .map_err(|e| SysError::ptrace(PtraceAction::SetRegs, e))?;
        traced.run(move |pid| {
            ptrace::getregset::<NT_PRSTATUS>(pid)
                .map(|regs| regs.rip == trap_ip)
                .map_err(|e| SysError::ptrace(PtraceAction::GetRegs, e))
        })?;
        traced.finish()?;

        return check_success_flag(flag_loc);
    }
}

#[repr(C)]
#[derive(Debug, Clone)]
struct i386Regs {
    ebx: u32,
    ecx: u32,
    edx: u32,
    esi: u32,
    edi: u32,
    ebp: u32,
    eax: u32,
    ds: u16,
    __ds: u16,
    es: u16,
    __es: u16,
    fs: u16,
    __fs: u16,
    gs: u16,
    __gs: u16,
    orig_eax: u32,
    eip: u32,
    cs: u16,
    __cs: u16,
    eflags: u32,
    esp: u32,
    ss: u16,
    __ss: u16,
}

/// `PTRACE_GETREGSET`/`PTRACE_SETREGSET` of the 32-bit `NT_PRSTATUS` block,
/// which nix only exposes for the native (64-bit) layout.
fn regset_i386(pid: nix::unistd::Pid, set: bool, regs: &mut i386Regs) -> SysResult {
    let mut iov = libc::iovec {
        iov_base: ptr::from_mut(regs).cast(),
        iov_len: size_of::<i386Regs>(),
    };
    let request = if set {
        PTRACE_SETREGSET
    } else {
        PTRACE_GETREGSET
    };
    // SAFETY: `iov` describes `regs`, which outlives the call.
    let result = unsafe {
        libc::ptrace(
            request,
            pid.as_raw(),
            NT_PRSTATUS as usize as *mut libc::c_void,
            ptr::from_mut(&mut iov).cast::<libc::c_void>(),
        )
    };
    if result == -1 {
        let action = if set {
            PtraceAction::SetRegs
        } else {
            PtraceAction::GetRegs
        };
        return Err(SysError::ptrace(action, nix::errno::Errno::last()));
    }
    Ok(())
}

fn run_win32_thread(
    spawn_code_address: impl Address,
    thread_start_address: impl Address,
    create_thread_ptr_loc: impl Address,
    close_handle_ptr_loc: impl Address,
) -> Result<(), SysError> {
    let pid = pid()?;
    let start = Instant::now();

    loop {
        if start.elapsed() > REMOTE_THREAD_TIMEOUT {
            return Err(SysError::RemoteThreadStartTimeout {
                timeout: REMOTE_THREAD_TIMEOUT,
            });
        }

        let lock = PTRACE_MUTEX
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut traced = Traced::attach(pid, start + REMOTE_THREAD_TIMEOUT)?;
        // SAFETY: `i386Regs` is plain integers; all-zero is a valid value.
        let mut original_regs: i386Regs = unsafe { zeroed() };
        regset_i386(pid, false, &mut original_regs)?;

        if traced.pending.is_some() || !in_game_code(original_regs.eip.into()) {
            traced.finish()?;
            drop(lock);
            thread::sleep(Duration::from_millis(1));
            continue;
        }

        let saved = original_regs.clone();
        traced.restore = Some(Box::new(move |pid| {
            let mut saved = saved.clone();
            regset_i386(pid, true, &mut saved)
        }));

        let (flag_loc, trap_ip) = write_trampoline(
            &ASM32,
            spawn_code_address,
            thread_start_address,
            create_thread_ptr_loc,
            close_handle_ptr_loc,
        )?;

        let mut regs = original_regs;
        regs.eip = spawn_code_address.u64_address() as u32;
        regset_i386(pid, true, &mut regs)?;
        traced.run(move |pid| {
            // SAFETY: `i386Regs` is plain integers; all-zero is a valid value.
            let mut regs: i386Regs = unsafe { zeroed() };
            regset_i386(pid, false, &mut regs)?;
            Ok(u64::from(regs.eip) == trap_ip)
        })?;
        traced.finish()?;

        return check_success_flag(flag_loc);
    }
}

fn check_success_flag(flag_loc: u64) -> SysResult {
    let flag = read::<u8>(flag_loc)?;
    if flag != 0x0 {
        Ok(())
    } else {
        // check CreateThread error code todo
        Err(SysError::RemoteThreadCreate { os_error: 0 })
    }
}

const FLAG_SETTER_64: [u8; 14] = [
    0x48, 0xb8, 0x00, 0x00, 0x00, 0x00, 0x00, // movabs rax, flag_loc
    0x00, 0x00, 0x00, 0xc6, 0x00, 0x00, // mov BYTE PTR [rax], 0x0
    0xc3, // ret
];

const FLAG_SETTER_32: [u8; 9] = [
    0xb8, 0x00, 0x00, 0x00, 0x00, // mov eax, flag_loc
    0xc6, 0x00, 0x00, // mov BYTE PTR [eax], 0x0
    0xc3, // ret
];

const _: () = assert!(
    FLAG_SETTER_64.len() as u64 - 1 <= super::REMOTE_CALL_TAIL
        && FLAG_SETTER_32.len() as u64 - 1 <= super::REMOTE_CALL_TAIL
);

fn append_64bit_flag_setter(location: u64, asm_head: &mut Vec<u8>) -> Result<(), SliceError> {
    let mut asm_tail = FLAG_SETTER_64;
    write_to_slice::<u64>(&mut asm_tail, 2, location.saturating_sub(1))?;
    asm_head.pop();
    asm_head.extend_from_slice(&asm_tail);
    Ok(())
}

fn append_32bit_flag_setter(location: u64, asm_head: &mut Vec<u8>) -> Result<(), SliceError> {
    let mut asm_tail = FLAG_SETTER_32;
    write_to_slice::<u32>(&mut asm_tail, 1, location.saturating_sub(1))?;
    asm_head.pop();
    asm_head.extend_from_slice(&asm_tail);
    Ok(())
}

fn pid() -> SysResult<nix::unistd::Pid> {
    Ok(attached::pid()?.as_nix())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timeout_restores_and_detaches_a_running_child() {
        use std::{
            process::Command,
            sync::{
                Arc,
                atomic::{AtomicBool, Ordering},
            },
        };
        let mut child = Command::new("sleep").arg("10").spawn().unwrap();
        let pid = nix::unistd::Pid::from_raw(child.id() as i32);
        let restored = Arc::new(AtomicBool::new(false));
        let result = (|| -> SysResult {
            let mut traced = Traced::attach(pid, Instant::now() + REMOTE_THREAD_TIMEOUT)?;
            let marker = restored.clone();
            traced.restore = Some(Box::new(move |_| {
                marker.store(true, Ordering::SeqCst);
                Ok(())
            }));
            traced.deadline = Instant::now() + Duration::from_millis(20);
            traced.run(|_| Ok(false))
        })();
        let status = std::fs::read_to_string(format!("/proc/{pid}/status"));
        let _ = child.kill();
        let _ = child.wait();
        assert!(
            matches!(result, Err(SysError::RemoteThreadStartTimeout { .. })),
            "{result:?}"
        );
        assert!(restored.load(Ordering::SeqCst));
        assert!(status.unwrap().lines().any(|line| line == "TracerPid:	0"));
    }

    #[test]
    fn a_game_that_is_gone_is_not_waited_for() {
        use std::process::Command;
        let started = Instant::now();
        let deadline = started + REMOTE_THREAD_TIMEOUT;
        let mut ended = Command::new("true").spawn().unwrap();
        ended.wait().unwrap();
        let ended = nix::unistd::Pid::from_raw(ended.id() as i32);
        assert!(Traced::attach(ended, deadline).is_err());
        // This one ends while it is attached.
        let mut child = Command::new("sleep").arg("10").spawn().unwrap();
        let pid = nix::unistd::Pid::from_raw(child.id() as i32);
        let traced = Traced::attach(pid, deadline).unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        drop(traced);
        assert!(started.elapsed() < STALE_STOP_WAIT / 2);
    }

    #[test]
    fn only_memory_with_the_access_all_through_is_allowed() {
        let maps = "\
140000000-140001000 r--p 00000000 00:00 0
140001000-140003000 rwxp 00000000 00:00 0    game with spaces.exe
140003000-140005000 rw-p 00000000 00:00 0
140006000-140007000 rw-p 00000000 00:00 0
";
        let allows = |from: u64, to: u64, access| covered(maps, from, to - from, access);
        assert!(allows(0x1_4000_1800, 0x1_4000_3000, Access::Execute));
        // It goes on in memory that can't be run.
        assert!(!allows(0x1_4000_1800, 0x1_4000_3001, Access::Execute));
        assert!(allows(0x1_4000_1800, 0x1_4000_5000, Access::Write));
        // It starts in memory that can't be written, or has a gap.
        assert!(!allows(0x1_4000_0fff, 0x1_4000_2000, Access::Write));
        assert!(!allows(0x1_4000_4000, 0x1_4000_6010, Access::Write));
    }

    #[test]
    fn a_late_stop_restores_before_the_game_goes_on() {
        use std::{
            process::Command,
            sync::{Arc, Mutex},
        };
        let mut child = Command::new("sleep").arg("10").spawn().unwrap();
        let pid = nix::unistd::Pid::from_raw(child.id() as i32);
        let mut traced = Traced::attach(pid, Instant::now() + REMOTE_THREAD_TIMEOUT).unwrap();
        ptrace::cont(pid, None).unwrap();
        traced.stopped = false;
        let stopped = Arc::new(Mutex::new(Vec::new()));
        let seen = stopped.clone();
        traced.restore = Some(Box::new(move |pid| {
            seen.lock().unwrap().push(tracing_stopped(pid));
            Ok(())
        }));
        // It stops when nobody waits for that any more.
        ptrace::interrupt(pid).unwrap();
        let until = Instant::now() + Duration::from_secs(2);
        while !tracing_stopped(pid) && Instant::now() < until {
            thread::sleep(Duration::from_millis(1));
        }
        traced.detach_when_stopped();
        let tracer = proc_status(pid, "TracerPid:");
        drop(traced);
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(*stopped.lock().unwrap(), [true]);
        assert_eq!(tracer.as_deref(), Some("0"));
    }

    #[test]
    fn a_lost_attachment_is_taken_back_and_released() {
        use std::process::Command;
        let mut child = Command::new("sleep").arg("10").spawn().unwrap();
        let pid = nix::unistd::Pid::from_raw(child.id() as i32);
        // What a failed cleanup leaves: seized and stopped, nobody waiting.
        ptrace::seize(pid, ptrace::Options::empty()).unwrap();
        ptrace::interrupt(pid).unwrap();
        let until = Instant::now() + Duration::from_secs(2);
        while !tracing_stopped(pid) && Instant::now() < until {
            thread::sleep(Duration::from_millis(1));
        }
        assert!(tracing_stopped(pid) && traced_by_this_thread(pid));
        let result =
            Traced::attach(pid, Instant::now() + REMOTE_THREAD_TIMEOUT).and_then(Traced::finish);
        let tracer = proc_status(pid, "TracerPid:");
        let running = !tracing_stopped(pid);
        let _ = child.kill();
        let _ = child.wait();
        result.unwrap();
        assert_eq!(tracer.as_deref(), Some("0"));
        assert!(running);
    }
}
