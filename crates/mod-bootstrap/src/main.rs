//! Tiny Windows x64 bootstrapper for modded FromSoftware launches.
//!
//! Starts the target game executable suspended, loads `veyveytool-mod-host.dll`
//! via `LoadLibraryW`, invokes its exported `vt_mod_host_init` outside
//! `DllMain`, resumes the game's main thread, and waits for the game to exit so
//! Steam/Proton/veyveytool lifecycle tracking keeps working identically.

// No console window next to the game.
#![windows_subsystem = "windows"]

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    std::process::exit(win::run());
}

#[cfg(windows)]
mod win {
    use std::ffi::{OsStr, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::Path;
    use std::ptr;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
        TH32CS_SNAPMODULE32,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_SUSPENDED, CreateProcessW, CreateRemoteThread, GetExitCodeProcess,
        GetExitCodeThread, INFINITE, PROCESS_INFORMATION, ResumeThread, STARTUPINFOW,
        TerminateProcess, WaitForSingleObject,
    };

    const INIT_EXPORT: &str = "vt_mod_host_init";

    pub fn run() -> i32 {
        match run_inner() {
            Ok(code) => code,
            Err(msg) => {
                eprintln!("veyveytool-mod-bootstrap: {msg}");
                1
            }
        }
    }

    fn run_inner() -> Result<i32, String> {
        let target = std::env::var_os("VEYVEYTOOL_MOD_TARGET")
            .filter(|v| !v.is_empty())
            .ok_or_else(|| "VEYVEYTOOL_MOD_TARGET is not set".to_string())?;
        let dll = std::env::var_os("VEYVEYTOOL_MOD_HOST_DLL")
            .filter(|v| !v.is_empty())
            .ok_or_else(|| "VEYVEYTOOL_MOD_HOST_DLL is not set".to_string())?;

        let dll_bytes =
            std::fs::read(&dll).map_err(|e| format!("read {}: {e}", Path::new(&dll).display()))?;
        let init_rva = export_rva(&dll_bytes, INIT_EXPORT)?;

        let mut cmdline = quote_arg(&target);
        for arg in std::env::args_os().skip(1) {
            cmdline.push(' ');
            cmdline.push_str(&quote_arg(&arg));
        }

        let target_w = to_wide(&target);
        let mut cmdline_w = to_wide(OsStr::new(&cmdline));
        // SAFETY: Zero-initialized Win32 POD structs (`si.cb` set right below).
        let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        // SAFETY: Zero-initialized Win32 output POD struct.
        let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };

        // SAFETY: `target_w` and `cmdline_w` are NUL-terminated UTF-16 buffers,
        // `si` has `cb` set, and `pi` is valid out-memory.
        let created = unsafe {
            CreateProcessW(
                target_w.as_ptr(),
                cmdline_w.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                1,
                CREATE_SUSPENDED,
                ptr::null(),
                ptr::null(),
                &si,
                &mut pi,
            )
        };
        if created == 0 {
            // SAFETY: Reads thread-local Win32 error code.
            let err = unsafe { GetLastError() };
            return Err(format!(
                "CreateProcessW({}) failed (err {err})",
                Path::new(&target).display()
            ));
        }

        let inject_res = inject_and_init(pi.hProcess, pi.dwProcessId, &dll, init_rva);
        if let Err(err) = inject_res {
            // SAFETY: Terminate the suspended child cleanly on injection failure.
            unsafe {
                TerminateProcess(pi.hProcess, 1);
                CloseHandle(pi.hThread);
                CloseHandle(pi.hProcess);
            }
            return Err(err);
        }

        // SAFETY: `pi.hThread` is the suspended primary thread of the child.
        if unsafe { ResumeThread(pi.hThread) } == u32::MAX {
            // SAFETY: Reads thread-local Win32 error code.
            let err = unsafe { GetLastError() };
            // SAFETY: Terminate child and close handles on resume failure.
            unsafe {
                TerminateProcess(pi.hProcess, 1);
                CloseHandle(pi.hThread);
                CloseHandle(pi.hProcess);
            }
            return Err(format!("ResumeThread failed (err {err})"));
        }

        // SAFETY: Wait for the game process to finish and mirror its exit code.
        unsafe {
            CloseHandle(pi.hThread);
            WaitForSingleObject(pi.hProcess, INFINITE);
        }
        let mut exit_code: u32 = 0;
        // SAFETY: `pi.hProcess` is still open.
        unsafe {
            GetExitCodeProcess(pi.hProcess, &mut exit_code);
            CloseHandle(pi.hProcess);
        }
        Ok(exit_code as i32)
    }

    fn inject_and_init(
        process: HANDLE,
        pid: u32,
        dll_path: &OsStr,
        init_rva: u32,
    ) -> Result<(), String> {
        let dll_w = to_wide(dll_path);
        let byte_len = dll_w.len() * std::mem::size_of::<u16>();

        // SAFETY: Allocate UTF-16 DLL path buffer in the suspended child process.
        let remote_buf = unsafe {
            VirtualAllocEx(
                process,
                ptr::null(),
                byte_len,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        if remote_buf.is_null() {
            // SAFETY: Reads thread-local Win32 error code.
            let err = unsafe { GetLastError() };
            return Err(format!("VirtualAllocEx failed (err {err})"));
        }

        let mut written = 0usize;
        // SAFETY: `remote_buf` has `byte_len` bytes allocated in `process`.
        let wrote = unsafe {
            WriteProcessMemory(
                process,
                remote_buf,
                dll_w.as_ptr().cast(),
                byte_len,
                &mut written,
            )
        };
        if wrote == 0 || written != byte_len {
            // SAFETY: Reads error code and releases the remote allocation.
            let err = unsafe { GetLastError() };
            // SAFETY: `remote_buf` was allocated by `VirtualAllocEx` above.
            unsafe { VirtualFreeEx(process, remote_buf, 0, MEM_RELEASE) };
            return Err(format!("WriteProcessMemory failed (err {err})"));
        }

        let kernel32_w = to_wide(OsStr::new("kernel32.dll"));
        // SAFETY: `kernel32.dll` is always loaded at the same address in sibling x64 processes.
        let k32 = unsafe { GetModuleHandleW(kernel32_w.as_ptr()) };
        if k32.is_null() {
            // SAFETY: `remote_buf` was allocated by `VirtualAllocEx` above.
            unsafe { VirtualFreeEx(process, remote_buf, 0, MEM_RELEASE) };
            return Err("GetModuleHandleW(kernel32.dll) returned null".into());
        }
        // SAFETY: NUL-terminated ASCII export name.
        let load_library = unsafe { GetProcAddress(k32, c"LoadLibraryW".as_ptr().cast()) };
        let Some(load_library_fn) = load_library else {
            // SAFETY: `remote_buf` was allocated by `VirtualAllocEx` above.
            unsafe { VirtualFreeEx(process, remote_buf, 0, MEM_RELEASE) };
            return Err("GetProcAddress(LoadLibraryW) returned null".into());
        };

        // SAFETY: `LoadLibraryW` has signature `extern "system" fn(*mut c_void) -> HMODULE`.
        let start_routine: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32 =
            unsafe { std::mem::transmute(load_library_fn) };
        let load_exit = run_remote_thread(process, start_routine, remote_buf, "LoadLibraryW")?;
        // SAFETY: Free the remote path buffer now that LoadLibraryW has returned.
        unsafe { VirtualFreeEx(process, remote_buf, 0, MEM_RELEASE) };
        if load_exit == 0 {
            return Err(format!(
                "LoadLibraryW returned NULL for {}",
                Path::new(dll_path).display()
            ));
        }

        let dll_name = Path::new(dll_path)
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| "invalid mod host DLL filename".to_string())?;
        let base = find_remote_module_base(pid, dll_name)?;
        let init_addr = base
            .checked_add(u64::from(init_rva))
            .ok_or_else(|| "init RVA overflow".to_string())?;

        // SAFETY: `init_addr` is the remote address of exported `vt_mod_host_init`.
        let init_fn: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32 =
            unsafe { std::mem::transmute(init_addr as usize) };
        let init_exit = run_remote_thread(process, init_fn, ptr::null_mut(), INIT_EXPORT)?;
        if init_exit == 0 {
            return Err(format!("{INIT_EXPORT} reported initialization failure"));
        }
        Ok(())
    }

    fn run_remote_thread(
        process: HANDLE,
        entry: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
        param: *mut std::ffi::c_void,
        label: &str,
    ) -> Result<u32, String> {
        // SAFETY: Caller supplies a valid remote thread entry point and argument.
        let thread = unsafe {
            CreateRemoteThread(
                process,
                ptr::null(),
                0,
                Some(entry),
                param,
                0,
                ptr::null_mut(),
            )
        };
        if thread.is_null() {
            // SAFETY: Reads thread-local Win32 error code.
            let err = unsafe { GetLastError() };
            return Err(format!("CreateRemoteThread({label}) failed (err {err})"));
        }
        // SAFETY: Wait up to 30 seconds for the remote thread to finish.
        let wait = unsafe { WaitForSingleObject(thread, 30_000) };
        if wait != 0 {
            // SAFETY: Close handle on wait failure/timeout.
            unsafe { CloseHandle(thread) };
            return Err(format!(
                "remote thread {label} did not finish (wait {wait:#x})"
            ));
        }
        let mut exit_code: u32 = 0;
        // SAFETY: Thread handle is valid and signaled.
        unsafe {
            GetExitCodeThread(thread, &mut exit_code);
            CloseHandle(thread);
        }
        Ok(exit_code)
    }

    fn find_remote_module_base(pid: u32, dll_name: &str) -> Result<u64, String> {
        // SAFETY: Snapshot loaded modules in the suspended child process.
        let snap =
            unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) };
        if snap == INVALID_HANDLE_VALUE {
            // SAFETY: Reads thread-local Win32 error code.
            let err = unsafe { GetLastError() };
            return Err(format!("CreateToolhelp32Snapshot failed (err {err})"));
        }
        // SAFETY: Zero-initialized Win32 POD struct (`dwSize` set right below).
        let mut entry: MODULEENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
        let mut found = None;
        // SAFETY: `entry.dwSize` is initialized.
        if unsafe { Module32FirstW(snap, &mut entry) } != 0 {
            loop {
                let len = entry
                    .szModule
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szModule.len());
                let name = OsString::from_wide(&entry.szModule[..len]);
                if name.to_string_lossy().eq_ignore_ascii_case(dll_name) {
                    found = Some(entry.modBaseAddr as usize as u64);
                    break;
                }
                // SAFETY: `snap` and `entry` are valid for iteration.
                if unsafe { Module32NextW(snap, &mut entry) } == 0 {
                    break;
                }
            }
        }
        // SAFETY: Close snapshot handle.
        unsafe { CloseHandle(snap) };
        found.ok_or_else(|| format!("loaded module {dll_name} not found in target process"))
    }

    fn to_wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain([0]).collect()
    }

    fn quote_arg(arg: &OsStr) -> String {
        let s = arg.to_string_lossy();
        if !s.is_empty() && !s.contains([' ', '\t', '"']) {
            return s.into_owned();
        }
        let mut out = String::from("\"");
        let mut backslashes = 0usize;
        for ch in s.chars() {
            match ch {
                '\\' => backslashes += 1,
                '"' => {
                    for _ in 0..backslashes * 2 + 1 {
                        out.push('\\');
                    }
                    out.push('"');
                    backslashes = 0;
                }
                _ => {
                    for _ in 0..backslashes {
                        out.push('\\');
                    }
                    backslashes = 0;
                    out.push(ch);
                }
            }
        }
        for _ in 0..backslashes * 2 {
            out.push('\\');
        }
        out.push('"');
        out
    }

    fn u16_at(b: &[u8], at: usize) -> Result<u16, String> {
        Ok(u16::from_le_bytes(
            b.get(at..at + 2)
                .ok_or_else(|| "PE truncated".to_string())?
                .try_into()
                .map_err(|_| "PE slice error".to_string())?,
        ))
    }

    fn u32_at(b: &[u8], at: usize) -> Result<u32, String> {
        Ok(u32::from_le_bytes(
            b.get(at..at + 4)
                .ok_or_else(|| "PE truncated".to_string())?
                .try_into()
                .map_err(|_| "PE slice error".to_string())?,
        ))
    }

    fn export_rva(pe: &[u8], name: &str) -> Result<u32, String> {
        if pe.get(..2) != Some(b"MZ") {
            return Err("mod host DLL is not a PE file".into());
        }
        let nt = u32_at(pe, 0x3c)? as usize;
        if pe.get(nt..nt + 4) != Some(b"PE\0\0") {
            return Err("mod host DLL has invalid PE header".into());
        }
        let count = u16_at(pe, nt + 6)? as usize;
        let opt_size = u16_at(pe, nt + 20)? as usize;
        let optional = nt + 24;
        if u16_at(pe, optional)? != 0x20b {
            return Err("mod host DLL is not 64-bit PE32+".into());
        }
        let first = optional + opt_size;
        let mut sections = Vec::with_capacity(count);
        for i in 0..count {
            let at = first + i * 40;
            sections.push((
                u32_at(pe, at + 12)?,
                u32_at(pe, at + 16)?,
                u32_at(pe, at + 20)?,
            ));
        }
        let rva_to_off = |rva: u32| -> Result<usize, String> {
            sections
                .iter()
                .find_map(|&(va, raw_size, raw_off)| {
                    let inside = rva.checked_sub(va)?;
                    (inside < raw_size).then(|| raw_off as usize + inside as usize)
                })
                .ok_or_else(|| format!("RVA {rva:#x} outside sections"))
        };

        let exp_rva = u32_at(pe, optional + 112)?;
        if exp_rva == 0 {
            return Err("mod host DLL has no exports".into());
        }
        let dir = rva_to_off(exp_rva)?;
        let num_names = u32_at(pe, dir + 24)? as usize;
        let functions = rva_to_off(u32_at(pe, dir + 28)?)?;
        let names = rva_to_off(u32_at(pe, dir + 32)?)?;
        let ordinals = rva_to_off(u32_at(pe, dir + 36)?)?;
        for i in 0..num_names {
            let at = rva_to_off(u32_at(pe, names + i * 4)?)?;
            let slice = pe.get(at..).ok_or_else(|| "PE truncated".to_string())?;
            let end = slice
                .iter()
                .position(|&b| b == 0)
                .ok_or_else(|| "unterminated export name".to_string())?;
            if &slice[..end] == name.as_bytes() {
                let ord = u16_at(pe, ordinals + i * 2)? as usize;
                return u32_at(pe, functions + ord * 4);
            }
        }
        Err(format!("mod host DLL does not export {name}"))
    }
}
