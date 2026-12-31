//! Background native DLL mod loader supporting load delays, optional me3
//! initializer symbols, and a ModEngine 2 `modengine_ext_init` compatibility shim.

use crate::config::DllSpec;
use crate::state;
use std::ffi::{CString, c_void};
use std::ptr;
use std::time::Duration;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
};

#[repr(C)]
struct ModEngineConnectorShim {
    _unused: usize,
}

type ModEngineInit = unsafe extern "C" fn(*const ModEngineConnectorShim, *mut *mut c_void) -> bool;
type Me3InitFn = unsafe extern "C" fn() -> bool;

static SHIM: ModEngineConnectorShim = ModEngineConnectorShim { _unused: 0 };

pub fn spawn(dlls: Vec<DllSpec>) {
    let _ = std::thread::Builder::new()
        .name("vt-mod-dll-loader".into())
        .spawn(move || load_all(dlls));
}

fn load_all(dlls: Vec<DllSpec>) {
    // Wait briefly so the game's primary thread has been resumed and basic CRT
    // initialization has settled before external DLLs run DllMain.
    std::thread::sleep(Duration::from_millis(250));

    let mut elapsed_ms: u64 = 250;
    for dll in dlls {
        if dll.load_delay_ms > elapsed_ms {
            let wait = dll.load_delay_ms - elapsed_ms;
            std::thread::sleep(Duration::from_millis(wait));
            elapsed_ms = dll.load_delay_ms;
        }
        load_one(&dll);
    }
    state::log_line("[dll] done");
}

fn load_one(dll: &DllSpec) {
    let wide: Vec<u16> = dll.path.encode_utf16().chain([0]).collect();
    // SAFETY: NUL-terminated absolute UTF-16 path. The flag lets the DLL find the
    // libraries lying next to it.
    let module = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_WITH_ALTERED_SEARCH_PATH,
        )
    };
    if module.is_null() {
        // SAFETY: Reads thread-local Win32 error code.
        let err = unsafe { GetLastError() };
        state::log_line(&format!(
            "[dll] failed to load {} (err {err}, optional={})",
            dll.path, dll.optional
        ));
        return;
    }
    state::log_line(&format!("[dll] loaded {}", dll.path));

    if let Some(sym) = dll.init_symbol.as_deref()
        && let Ok(c_sym) = CString::new(sym)
        // SAFETY: `module` is a loaded HMODULE and `c_sym` is NUL-terminated.
        && let Some(proc) = unsafe { GetProcAddress(module, c_sym.as_ptr().cast()) }
    {
        // SAFETY: Profile explicitly named this `extern "C" fn() -> bool` initializer.
        let init_fn: Me3InitFn = unsafe { std::mem::transmute(proc) };
        // SAFETY: Invoke initializer per profile specification.
        let ok = unsafe { init_fn() };
        state::log_line(&format!("[dll] {sym}() -> {ok}"));
        return;
    }

    // Compatibility shim for ModEngine 2 extension DLLs.
    // SAFETY: `module` is a loaded HMODULE and symbol name is NUL-terminated.
    if let Some(proc) = unsafe { GetProcAddress(module, c"modengine_ext_init".as_ptr().cast()) } {
        // SAFETY: Matches ModEngine 2 extension init signature.
        let init_fn: ModEngineInit = unsafe { std::mem::transmute(proc) };
        let mut ext: *mut c_void = ptr::null_mut();
        // SAFETY: ModEngine 2 extension ABI expects `(connector, &mut ext_out)`.
        let ok = unsafe { init_fn(&SHIM, &mut ext) };
        state::log_line(&format!("[dll] modengine_ext_init() -> {ok}"));
    }
}
