pub mod error;
pub use error::ParseError;
use {
    crate::{
        attached::{
            AddressSize, GameProcess, ParseState, ProcessHandle,
            parse::{EBOOT_SIGNATURE, parse_pe_for_version_and_address_size},
        },
        game_version::{BloodborneVersion, Game, GameVersion},
        sys::Pid,
    },
    std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf},
    windows::{
        Win32::{
            Foundation::{HANDLE, HMODULE},
            System::{
                Diagnostics::Debug::ReadProcessMemory,
                Memory::{
                    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE,
                    PAGE_EXECUTE_WRITECOPY, VirtualQueryEx,
                },
                ProcessStatus::{K32EnumProcessModulesEx, LIST_MODULES_ALL},
                Threading::{
                    OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_INFORMATION, PROCESS_TERMINATE,
                    PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
                    QueryFullProcessImageNameW,
                },
            },
        },
        core::PWSTR,
    },
};

pub(crate) fn parse_process(game: Game, pid: Pid, comm: String) -> GameProcess {
    let mut parse_errors: Vec<ParseError> = Vec::new();

    if game == Game::Bloodborne {
        return parse_bloodborne(pid, comm);
    }

    let handle = get_handle(pid).unwrap_or_else(|err| {
        parse_errors.push(err);
        Default::default()
    });

    let module_base = get_module_base(handle.raw()).unwrap_or_else(|err| {
        parse_errors.push(err);
        Default::default()
    });

    let exe_path = get_exe_path(handle.raw()).unwrap_or_else(|err| {
        parse_errors.push(err);
        Default::default()
    });

    let (address_size, game_version, parse_state, image_size) =
        parse_pe_for_version_and_address_size(game, &exe_path, parse_errors);

    GameProcess {
        pid,
        game_version,
        comm,
        exe_path,
        module_base,
        address_size,
        image_size,
        parse_state,
        handle,
    }
}

fn parse_bloodborne(pid: Pid, comm: String) -> GameProcess {
    let mut parse_errors: Vec<ParseError> = Vec::new();

    let handle = get_handle(pid).unwrap_or_else(|err| {
        parse_errors.push(err);
        Default::default()
    });

    if comm == "shadps4" || comm == "shadPS4.exe" || comm == "shadPS4:Main" {}

    let mut module_base = 0;

    // while module_base == 0 && start.elapsed() < timeout {
    //     std::thread::sleep(Duration::from_millis(10));
    // }

    if let Some(base) = scan_eboot_base(handle.raw()) {
        module_base = base
    } else {
    }

    let parse_state = if parse_errors.is_empty() {
        ParseState::Valid
    } else {
        ParseState::Invalid(parse_errors)
    };

    GameProcess {
        pid,
        game_version: GameVersion::Bloodborne(BloodborneVersion::Version1_09),
        comm,
        exe_path: PathBuf::new(),
        module_base,
        address_size: AddressSize::Bits64,
        image_size: 0,
        parse_state,
        handle,
    }
}

fn get_handle(pid: Pid) -> Result<ProcessHandle, ParseError> {
    let flags = PROCESS_VM_READ
        | PROCESS_VM_WRITE
        | PROCESS_VM_OPERATION
        | PROCESS_QUERY_INFORMATION
        | PROCESS_TERMINATE;

    unsafe {
        OpenProcess(flags, false, pid.as_u32())
            .map(ProcessHandle::new)
            .map_err(|err| ParseError::OpenProcess { err })
    }
}

fn get_module_base(handle: HANDLE) -> Result<u64, ParseError> {
    let mut module_base = HMODULE::default();
    let mut needed = 0u32;

    unsafe {
        K32EnumProcessModulesEx(
            handle,
            &mut module_base,
            std::mem::size_of::<HMODULE>() as u32,
            &mut needed,
            LIST_MODULES_ALL.0,
        )
        .ok()
        .map_err(|err| ParseError::ModuleBase { err })?;
    }

    Ok(module_base.0 as u64)
}

fn get_exe_path(handle: HANDLE) -> Result<PathBuf, ParseError> {
    let mut path_buf = [0u16; 260];
    let mut size = path_buf.len() as u32;

    unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(path_buf.as_mut_ptr()),
            &mut size,
        )
        .map_err(|err| ParseError::PathNotFound { err })?;
    }

    Ok(PathBuf::from(OsString::from_wide(
        &path_buf[..size as usize],
    )))
}

// fn get_window_title(handle: HANDLE) -> Result<String, ParseError> {
// }

fn scan_eboot_base(handle: HANDLE) -> Option<u64> {
    let mut address = 0usize;

    loop {
        let mut info = MEMORY_BASIC_INFORMATION::default();

        let result = unsafe {
            VirtualQueryEx(
                handle,
                Some(address as *const _),
                &mut info,
                std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };

        if result == 0 {
            break;
        }

        let base = info.BaseAddress as usize;
        let size = info.RegionSize;

        let writable_executable =
            info.Protect == PAGE_EXECUTE_READWRITE || info.Protect == PAGE_EXECUTE_WRITECOPY;

        if info.State == MEM_COMMIT && writable_executable {
            if match_eboot_signature(handle, base as u64) {
                return Some(base as u64);
            }
        }

        let Some(next) = base.checked_add(size) else {
            break;
        };

        if next <= address {
            break;
        }

        address = next;
    }
    None
}

fn match_eboot_signature(handle: HANDLE, base: u64) -> bool {
    const LEN: usize = EBOOT_SIGNATURE.len();
    let mut buffer = [0x0; LEN];

    let _ = unsafe {
        ReadProcessMemory(
            handle,
            base as *const _,
            buffer.as_mut_ptr() as *mut _,
            LEN,
            None,
        )
    };

    buffer == EBOOT_SIGNATURE
}
