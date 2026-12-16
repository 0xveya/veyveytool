use {
    crate::{
        attached::{AddressSize, GameProcess},
        game_version::{Game, GameVersion, Version},
        sys::sys_error::{SysError, SysResult},
    },
    std::path::PathBuf,
};

use std::sync::{Mutex, MutexGuard};

static PROCESS: Mutex<Option<GameProcess>> = Mutex::new(None);

fn attached_process() -> MutexGuard<'static, Option<GameProcess>> {
    PROCESS.lock().unwrap()
}

pub fn pid() -> SysResult<crate::sys::Pid> {
    attached_process()
        .as_ref()
        .map(|process| process.pid)
        .ok_or(SysError::NotAttached)
}

pub fn game_version() -> SysResult<GameVersion> {
    attached_process()
        .as_ref()
        .map(|process| process.game_version)
        .ok_or(SysError::NotAttached)
}

pub fn game() -> SysResult<Game> {
    attached_process()
        .as_ref()
        .map(|process| process.game_version.game())
        .ok_or(SysError::NotAttached)
}

pub fn comm() -> SysResult<String> {
    attached_process()
        .as_ref()
        .map(|process| process.comm.clone())
        .ok_or(SysError::NotAttached)
}

pub fn path() -> SysResult<PathBuf> {
    attached_process()
        .as_ref()
        .map(|process| process.exe_path.clone())
        .ok_or(SysError::NotAttached)
}

pub fn module_base() -> u64 {
    attached_process()
        .as_ref()
        .map(|process| process.module_base)
        .unwrap_or(0x0)
}

pub fn address_size() -> SysResult<AddressSize> {
    attached_process()
        .as_ref()
        .map(|process| process.address_size)
        .ok_or(SysError::NotAttached)
}

pub fn version<T: Version>() -> Option<T> {
    attached_process()
        .as_ref()
        .and_then(|process| T::from_game_version(&process.game_version))
}

pub fn is_32() -> bool {
    attached_process()
        .as_ref()
        .map(|process| process.address_size == AddressSize::Bits32)
        .unwrap_or(false)
}

#[cfg(windows)]
pub(crate) fn handle() -> SysResult<windows::Win32::Foundation::HANDLE> {
    attached_process()
        .as_ref()
        .map(|process| process.handle)
        .ok_or(SysError::NotAttached)
}

pub fn uptime() -> f64 {
    attached_process()
        .as_ref()
        .map(|process| process.uptime())
        .unwrap_or(0.0)
}

pub(crate) fn attach_to_process(process: GameProcess) {
    *attached_process() = Some(process);
}

pub fn detach() {
    *attached_process() = None;
}

pub fn is_attached() -> bool {
    attached_process().as_ref().is_some()
}

fn process_exists() -> SysResult<bool> {
    attached_process()
        .as_ref()
        .map(|process| process.exists())
        .ok_or(SysError::NotAttached)
}

pub fn detach_if_invalid() {
    if let Ok(exists) = process_exists()
        && !exists
    {
        detach();
    }
}
