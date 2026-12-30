use {
    crate::{
        attached::{
            GameProcess,
            parse::{VALID_COMMS, parse_process},
        },
        sys::Pid,
    },
    std::sync::{Mutex, MutexGuard},
};

static GAME_PROCESSES: Mutex<Vec<GameProcess>> = Mutex::new(Vec::new());

pub fn refresh_processes() {
    // Wine may name the process before the executable is mapped. Retry
    // incomplete parses on the next scan instead of caching them forever.
    game_processes().retain(|p| p.module_base != 0);
    let known: Vec<u32> = game_processes().iter().map(|p| p.pid.as_u32()).collect();
    // Parse outside the lock: reading a PE or an emulator's memory is slow.
    let found: Vec<GameProcess> = system_processes()
        .filter(|(pid, _)| !known.contains(pid))
        .filter_map(|(pid, name)| {
            let (_, game) = VALID_COMMS.iter().find(|(comm, _)| name == *comm)?;
            parse_process(*game, Pid::new(pid), name)
        })
        .collect();

    let mut processes = game_processes();
    for process in found {
        if processes.iter().all(|p| p.pid != process.pid) {
            processes.push(process);
        }
    }
    // Windows handles close when the last clone of a process drops.
    processes.retain(|p| p.exists());
}

pub fn game_processes() -> MutexGuard<'static, Vec<GameProcess>> {
    GAME_PROCESSES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(unix)]
fn system_processes() -> impl Iterator<Item = (u32, String)> {
    use std::fs;

    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let file_name = entry.file_name();
            let pid_str = file_name.to_string_lossy();

            let pid: u32 = pid_str.parse().ok()?;

            let cmdline_path = format!("/proc/{}/comm", pid);
            let name = fs::read_to_string(cmdline_path).ok()?;

            Some((pid, name.trim().to_string()))
        })
}

#[cfg(windows)]
fn system_processes() -> impl Iterator<Item = (u32, String)> {
    use windows::Win32::{
        Foundation::CloseHandle,
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
    };

    let mut out = Vec::new();
    // SAFETY: no pointers are passed.
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return out.into_iter();
    };

    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `snapshot` is open and `entry` is a live struct with its size set.
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok();
    while more {
        let name = &entry.szExeFile;
        let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        out.push((entry.th32ProcessID, String::from_utf16_lossy(&name[..len])));
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot, &mut entry) }.is_ok();
    }

    // SAFETY: we opened the snapshot and this is its only close.
    let _ = unsafe { CloseHandle(snapshot) };
    out.into_iter()
}
