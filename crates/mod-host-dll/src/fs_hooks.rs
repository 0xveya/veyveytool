//! `kernelbase.dll` filesystem hooks: translates compact SSO UIDs (`\\vXXXX`),
//! redirects direct loose files (`regulation.bin`), isolates save files
//! (`vt-*.sl2`), and triggers FromSoftware VFS installation once archives open.

use crate::hook::win::install_trampoline;
use crate::{dl_vfs, state};
use std::cell::Cell;
use std::ffi::{CStr, OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::{GENERIC_ALL, GENERIC_WRITE, HANDLE};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    CREATEFILE2_EXTENDED_PARAMETERS, DELETE, FILE_APPEND_DATA, FILE_FLAG_DELETE_ON_CLOSE,
    FILE_WRITE_DATA, FINDEX_INFO_LEVELS, FINDEX_SEARCH_OPS, GET_FILEEX_INFO_LEVELS, OPEN_ALWAYS,
    OPEN_EXISTING, WIN32_FIND_DATAW,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

thread_local! {
    static IN_HOOK: Cell<bool> = const { Cell::new(false) };
}

struct ReentryGuard;

impl ReentryGuard {
    fn enter() -> Option<Self> {
        IN_HOOK.with(|flag| {
            if flag.get() {
                None
            } else {
                flag.set(true);
                Some(Self)
            }
        })
    }
}

impl Drop for ReentryGuard {
    fn drop(&mut self) {
        IN_HOOK.with(|flag| flag.set(false));
    }
}

type CreateFileWF = unsafe extern "system" fn(
    *const u16,
    u32,
    u32,
    *const SECURITY_ATTRIBUTES,
    u32,
    u32,
    HANDLE,
) -> HANDLE;

type CreateFileAF = unsafe extern "system" fn(
    *const u8,
    u32,
    u32,
    *const SECURITY_ATTRIBUTES,
    u32,
    u32,
    HANDLE,
) -> HANDLE;

type CreateFile2F = unsafe extern "system" fn(
    *const u16,
    u32,
    u32,
    u32,
    *const CREATEFILE2_EXTENDED_PARAMETERS,
) -> HANDLE;

type GetFileAttributesWF = unsafe extern "system" fn(*const u16) -> u32;
type GetFileAttributesExWF =
    unsafe extern "system" fn(*const u16, GET_FILEEX_INFO_LEVELS, *mut c_void) -> i32;
type FindFirstFileWF = unsafe extern "system" fn(*const u16, *mut WIN32_FIND_DATAW) -> HANDLE;
type FindFirstFileExWF = unsafe extern "system" fn(
    *const u16,
    FINDEX_INFO_LEVELS,
    *mut c_void,
    FINDEX_SEARCH_OPS,
    *const c_void,
    u32,
) -> HANDLE;
type CreateDirectoryWF = unsafe extern "system" fn(*const u16, *const SECURITY_ATTRIBUTES) -> i32;
type DeleteFileWF = unsafe extern "system" fn(*const u16) -> i32;
type MoveFileExWF = unsafe extern "system" fn(*const u16, *const u16, u32) -> i32;
type MoveFileWithProgressWF =
    unsafe extern "system" fn(*const u16, *const u16, *const c_void, *const c_void, u32) -> i32;
type CopyFileWF = unsafe extern "system" fn(*const u16, *const u16, i32) -> i32;
type CopyFileExWF = unsafe extern "system" fn(
    *const u16,
    *const u16,
    *const c_void,
    *const c_void,
    *mut i32,
    u32,
) -> i32;
type CopyFile2F = unsafe extern "system" fn(*const u16, *const u16, *const c_void) -> i32;
type ReplaceFileWF = unsafe extern "system" fn(
    *const u16,
    *const u16,
    *const u16,
    u32,
    *const c_void,
    *const c_void,
) -> i32;

static ORIG_CREATE_FILE_W: AtomicUsize = AtomicUsize::new(0);
static ORIG_CREATE_FILE_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_CREATE_FILE_2: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_FILE_ATTR_W: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_FILE_ATTR_EX_W: AtomicUsize = AtomicUsize::new(0);
static ORIG_FIND_FIRST_W: AtomicUsize = AtomicUsize::new(0);
static ORIG_FIND_FIRST_EX_W: AtomicUsize = AtomicUsize::new(0);
static ORIG_CREATE_DIR_W: AtomicUsize = AtomicUsize::new(0);
static ORIG_DELETE_FILE_W: AtomicUsize = AtomicUsize::new(0);
static ORIG_MOVE_FILE_EX_W: AtomicUsize = AtomicUsize::new(0);
static ORIG_MOVE_FILE_WITH_PROGRESS_W: AtomicUsize = AtomicUsize::new(0);
static ORIG_COPY_FILE_W: AtomicUsize = AtomicUsize::new(0);
static ORIG_COPY_FILE_EX_W: AtomicUsize = AtomicUsize::new(0);
static ORIG_COPY_FILE_2: AtomicUsize = AtomicUsize::new(0);
static ORIG_REPLACE_FILE_W: AtomicUsize = AtomicUsize::new(0);

pub fn install() -> Result<(), String> {
    let kb_name: Vec<u16> = "kernelbase.dll".encode_utf16().chain([0]).collect();
    // SAFETY: `kernelbase.dll` is loaded in every modern Windows / Wine process.
    let kb = unsafe { GetModuleHandleW(kb_name.as_ptr()) };
    if kb.is_null() {
        return Err("GetModuleHandleW(kernelbase.dll) returned null".into());
    }

    // Windows copies and replaces files without opening them by `CreateFileW`, which
    // Wine does, so those have hooks of their own.
    let hooks: [(&CStr, *const (), &AtomicUsize, bool); 15] = [
        (
            c"CreateFileW",
            hook_create_file_w as *const (),
            &ORIG_CREATE_FILE_W,
            true,
        ),
        (
            c"CreateFileA",
            hook_create_file_a as *const (),
            &ORIG_CREATE_FILE_A,
            false,
        ),
        (
            c"CreateFile2",
            hook_create_file_2 as *const (),
            &ORIG_CREATE_FILE_2,
            false,
        ),
        (
            c"GetFileAttributesW",
            hook_get_file_attr_w as *const (),
            &ORIG_GET_FILE_ATTR_W,
            false,
        ),
        (
            c"GetFileAttributesExW",
            hook_get_file_attr_ex_w as *const (),
            &ORIG_GET_FILE_ATTR_EX_W,
            false,
        ),
        (
            c"FindFirstFileW",
            hook_find_first_w as *const (),
            &ORIG_FIND_FIRST_W,
            false,
        ),
        (
            c"FindFirstFileExW",
            hook_find_first_ex_w as *const (),
            &ORIG_FIND_FIRST_EX_W,
            false,
        ),
        (
            c"CreateDirectoryW",
            hook_create_dir_w as *const (),
            &ORIG_CREATE_DIR_W,
            false,
        ),
        (
            c"DeleteFileW",
            hook_delete_file_w as *const (),
            &ORIG_DELETE_FILE_W,
            false,
        ),
        (
            c"MoveFileExW",
            hook_move_file_ex_w as *const (),
            &ORIG_MOVE_FILE_EX_W,
            false,
        ),
        (
            c"MoveFileWithProgressW",
            hook_move_file_with_progress_w as *const (),
            &ORIG_MOVE_FILE_WITH_PROGRESS_W,
            false,
        ),
        (
            c"CopyFileW",
            hook_copy_file_w as *const (),
            &ORIG_COPY_FILE_W,
            false,
        ),
        (
            c"CopyFileExW",
            hook_copy_file_ex_w as *const (),
            &ORIG_COPY_FILE_EX_W,
            false,
        ),
        (
            c"CopyFile2",
            hook_copy_file_2 as *const (),
            &ORIG_COPY_FILE_2,
            false,
        ),
        (
            c"ReplaceFileW",
            hook_replace_file_w as *const (),
            &ORIG_REPLACE_FILE_W,
            false,
        ),
    ];
    for (name, detour, slot, required) in hooks {
        install_one(kb, name, detour as usize, slot, required)?;
    }
    Ok(())
}

fn install_one(
    module: *mut c_void,
    name: &CStr,
    detour: usize,
    slot: &AtomicUsize,
    required: bool,
) -> Result<(), String> {
    // SAFETY: `module` is `kernelbase.dll` and `name` is NUL-terminated ASCII.
    let Some(proc) = (unsafe { GetProcAddress(module, name.as_ptr().cast()) }) else {
        if required {
            return Err(format!("GetProcAddress({name:?}) returned null"));
        }
        return Ok(());
    };
    // SAFETY: Installing inline trampoline on exported `kernelbase.dll` function.
    match unsafe { install_trampoline(proc as *mut u8, detour, slot) } {
        Ok(()) => {
            state::log_line(&format!("[fs] hooked {}", name.to_string_lossy()));
            Ok(())
        }
        Err(err) => {
            state::log_line(&format!("[fs] skip {}: {err}", name.to_string_lossy()));
            if required { Err(err) } else { Ok(()) }
        }
    }
}

unsafe fn wide_to_string(ptr: *const u16) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    // SAFETY: Caller provides a NUL-terminated UTF-16 string.
    while len < 32_768 && unsafe { *ptr.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: Bounded slice up to NUL terminator.
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    Some(OsString::from_wide(slice).to_string_lossy().into_owned())
}

enum RewrittenPath {
    BorrowedWide(*const u16),
    OwnedWide(Vec<u16>),
}

impl RewrittenPath {
    fn as_ptr(&self) -> *const u16 {
        match self {
            Self::BorrowedWide(p) => *p,
            Self::OwnedWide(v) => v.as_ptr(),
        }
    }
}

/// What the game is about to do with a path.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    /// Only look at the file: mods and the own save file apply.
    Read,
    /// Write or replace it: only the own save file applies, so that nothing the
    /// game does can change a file of a mod.
    Write,
    /// Delete, move or create a folder: like `Write`, without copying the save.
    Remove,
}

impl Purpose {
    fn of_open(access: u32, disposition: u32, flags: u32) -> Self {
        let writes = access
            & (GENERIC_WRITE | GENERIC_ALL | DELETE | FILE_WRITE_DATA | FILE_APPEND_DATA)
            != 0
            || disposition != OPEN_EXISTING && disposition != OPEN_ALWAYS
            || flags & FILE_FLAG_DELETE_ON_CLOSE != 0;
        if writes { Self::Write } else { Self::Read }
    }
}

fn rewrite_wide(orig_ptr: *const u16, purpose: Purpose) -> Option<RewrittenPath> {
    let host = state::get()?;
    // SAFETY: Win32 path parameter.
    let path = unsafe { wide_to_string(orig_ptr) }?;

    if host.config.vfs_enabled {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".bhd") || lower.ends_with("regulation.bin") {
            dl_vfs::try_install();
        }
    }

    if let Some((redirected, seed)) = host.vfs.resolve_save_override(&path) {
        if purpose != Purpose::Remove && seed {
            seed_isolated_save(&path, &redirected);
        }
        state::log_line(&format!("[save] {path} -> {redirected}"));
        let wide: Vec<u16> = redirected.encode_utf16().chain([0]).collect();
        return Some(RewrittenPath::OwnedWide(wide));
    }

    if purpose == Purpose::Read
        && let Some(entry) = host.vfs.resolve_disk(&path)
    {
        state::log_line(&format!("[fs] {path} -> {}", entry.display));
        return Some(RewrittenPath::BorrowedWide(entry.wide_z.as_ptr()));
    }

    None
}

/// Copy the normal save once, so that the modded game starts from it. The copy
/// only gets its name when it is complete.
fn seed_isolated_save(original: &str, isolated: &str) {
    let (src, dst) = (Path::new(original), Path::new(isolated));
    if dst.exists() || !src.is_file() {
        return;
    }
    let part = PathBuf::from(format!("{isolated}.part"));
    let copied = std::fs::copy(src, &part).and_then(|_| std::fs::rename(&part, dst));
    match copied {
        Ok(()) => state::log_line(&format!("[save] copied {original} to {isolated}")),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            state::log_line(&format!("[error] could not copy the save: {e}"));
        }
    }
}

macro_rules! load_trampoline {
    ($slot:ident, $ty:ty) => {{
        // SAFETY: Trampoline pointer was initialized before the hook was installed.
        unsafe { std::mem::transmute::<usize, $ty>($slot.load(Ordering::Acquire)) }
    }};
}

unsafe extern "system" fn hook_create_file_w(
    filename: *const u16,
    access: u32,
    share: u32,
    sec: *const SECURITY_ATTRIBUTES,
    disp: u32,
    flags: u32,
    template: HANDLE,
) -> HANDLE {
    let orig = load_trampoline!(ORIG_CREATE_FILE_W, CreateFileWF);
    let purpose = Purpose::of_open(access, disp, flags);
    let rewritten = ReentryGuard::enter().and_then(|_g| rewrite_wide(filename, purpose));
    let ptr = rewritten.as_ref().map_or(filename, RewrittenPath::as_ptr);
    // SAFETY: Forwarding to original `CreateFileW` trampoline with valid UTF-16 path.
    unsafe { orig(ptr, access, share, sec, disp, flags, template) }
}

unsafe extern "system" fn hook_create_file_a(
    filename: *const u8,
    access: u32,
    share: u32,
    sec: *const SECURITY_ATTRIBUTES,
    disp: u32,
    flags: u32,
    template: HANDLE,
) -> HANDLE {
    let purpose = Purpose::of_open(access, disp, flags);
    if let Some(_guard) = ReentryGuard::enter()
        && !filename.is_null()
        // SAFETY: Win32 `CreateFileA` passes a NUL-terminated ANSI path string.
        && let Ok(path) = unsafe { CStr::from_ptr(filename.cast()) }.to_str()
    {
        let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
        // The new path goes on as UTF-16: a mod's folder can have any name, and
        // the ANSI code page can't hold every one.
        if let Some(rewritten) = rewrite_wide(wide.as_ptr(), purpose) {
            let orig = load_trampoline!(ORIG_CREATE_FILE_W, CreateFileWF);
            // SAFETY: Forwarding to original `CreateFileW` trampoline with valid UTF-16 path.
            return unsafe {
                orig(
                    rewritten.as_ptr(),
                    access,
                    share,
                    sec,
                    disp,
                    flags,
                    template,
                )
            };
        }
    }
    let orig = load_trampoline!(ORIG_CREATE_FILE_A, CreateFileAF);
    // SAFETY: Forwarding to original `CreateFileA` trampoline with the caller's arguments.
    unsafe { orig(filename, access, share, sec, disp, flags, template) }
}

unsafe extern "system" fn hook_create_file_2(
    filename: *const u16,
    access: u32,
    share: u32,
    disp: u32,
    params: *const CREATEFILE2_EXTENDED_PARAMETERS,
) -> HANDLE {
    let orig = load_trampoline!(ORIG_CREATE_FILE_2, CreateFile2F);
    let flags = if params.is_null() {
        0
    } else {
        // SAFETY: `CreateFile2` takes a valid parameter block or null.
        unsafe { (*params).dwFileFlags }
    };
    let purpose = Purpose::of_open(access, disp, flags);
    let rewritten = ReentryGuard::enter().and_then(|_g| rewrite_wide(filename, purpose));
    let ptr = rewritten.as_ref().map_or(filename, RewrittenPath::as_ptr);
    // SAFETY: Forwarding to original `CreateFile2` trampoline.
    unsafe { orig(ptr, access, share, disp, params) }
}

unsafe extern "system" fn hook_get_file_attr_w(filename: *const u16) -> u32 {
    let orig = load_trampoline!(ORIG_GET_FILE_ATTR_W, GetFileAttributesWF);
    let rewritten = ReentryGuard::enter().and_then(|_g| rewrite_wide(filename, Purpose::Read));
    let ptr = rewritten.as_ref().map_or(filename, RewrittenPath::as_ptr);
    // SAFETY: Forwarding to original `GetFileAttributesW` trampoline.
    unsafe { orig(ptr) }
}

unsafe extern "system" fn hook_get_file_attr_ex_w(
    filename: *const u16,
    level: GET_FILEEX_INFO_LEVELS,
    info: *mut c_void,
) -> i32 {
    let orig = load_trampoline!(ORIG_GET_FILE_ATTR_EX_W, GetFileAttributesExWF);
    let rewritten = ReentryGuard::enter().and_then(|_g| rewrite_wide(filename, Purpose::Read));
    let ptr = rewritten.as_ref().map_or(filename, RewrittenPath::as_ptr);
    // SAFETY: Forwarding to original `GetFileAttributesExW` trampoline.
    unsafe { orig(ptr, level, info) }
}

unsafe extern "system" fn hook_find_first_w(
    filename: *const u16,
    data: *mut WIN32_FIND_DATAW,
) -> HANDLE {
    let orig = load_trampoline!(ORIG_FIND_FIRST_W, FindFirstFileWF);
    let rewritten = ReentryGuard::enter().and_then(|_g| rewrite_wide(filename, Purpose::Read));
    let ptr = rewritten.as_ref().map_or(filename, RewrittenPath::as_ptr);
    // SAFETY: Forwarding to original `FindFirstFileW` trampoline.
    unsafe { orig(ptr, data) }
}

unsafe extern "system" fn hook_find_first_ex_w(
    filename: *const u16,
    level: FINDEX_INFO_LEVELS,
    data: *mut c_void,
    search_op: FINDEX_SEARCH_OPS,
    filter: *const c_void,
    flags: u32,
) -> HANDLE {
    let orig = load_trampoline!(ORIG_FIND_FIRST_EX_W, FindFirstFileExWF);
    let rewritten = ReentryGuard::enter().and_then(|_g| rewrite_wide(filename, Purpose::Read));
    let ptr = rewritten.as_ref().map_or(filename, RewrittenPath::as_ptr);
    // SAFETY: Forwarding to original `FindFirstFileExW` trampoline.
    unsafe { orig(ptr, level, data, search_op, filter, flags) }
}

unsafe extern "system" fn hook_create_dir_w(
    path: *const u16,
    sec: *const SECURITY_ATTRIBUTES,
) -> i32 {
    let orig = load_trampoline!(ORIG_CREATE_DIR_W, CreateDirectoryWF);
    let rewritten = ReentryGuard::enter().and_then(|_g| rewrite_wide(path, Purpose::Remove));
    let ptr = rewritten.as_ref().map_or(path, RewrittenPath::as_ptr);
    // SAFETY: Forwarding to original `CreateDirectoryW` trampoline.
    unsafe { orig(ptr, sec) }
}

unsafe extern "system" fn hook_delete_file_w(path: *const u16) -> i32 {
    let orig = load_trampoline!(ORIG_DELETE_FILE_W, DeleteFileWF);
    let rewritten = ReentryGuard::enter().and_then(|_g| rewrite_wide(path, Purpose::Remove));
    let ptr = rewritten.as_ref().map_or(path, RewrittenPath::as_ptr);
    // SAFETY: Forwarding to original `DeleteFileW` trampoline.
    unsafe { orig(ptr) }
}

/// Two paths of one call, with what the game does to each.
struct Pair {
    from: Option<RewrittenPath>,
    to: Option<RewrittenPath>,
}

impl Pair {
    fn new(from: *const u16, reads: Purpose, to: *const u16) -> Self {
        let Some(_guard) = ReentryGuard::enter() else {
            return Self {
                from: None,
                to: None,
            };
        };
        Self {
            from: rewrite_wide(from, reads),
            to: rewrite_wide(to, Purpose::Remove),
        }
    }

    fn from(&self, given: *const u16) -> *const u16 {
        self.from.as_ref().map_or(given, RewrittenPath::as_ptr)
    }

    fn to(&self, given: *const u16) -> *const u16 {
        self.to.as_ref().map_or(given, RewrittenPath::as_ptr)
    }
}

unsafe extern "system" fn hook_move_file_ex_w(
    existing: *const u16,
    new_name: *const u16,
    flags: u32,
) -> i32 {
    let orig = load_trampoline!(ORIG_MOVE_FILE_EX_W, MoveFileExWF);
    let pair = Pair::new(existing, Purpose::Remove, new_name);
    // SAFETY: Forwarding to original `MoveFileExW` trampoline.
    unsafe { orig(pair.from(existing), pair.to(new_name), flags) }
}

unsafe extern "system" fn hook_move_file_with_progress_w(
    existing: *const u16,
    new_name: *const u16,
    progress: *const c_void,
    data: *const c_void,
    flags: u32,
) -> i32 {
    let orig = load_trampoline!(ORIG_MOVE_FILE_WITH_PROGRESS_W, MoveFileWithProgressWF);
    let pair = Pair::new(existing, Purpose::Remove, new_name);
    // SAFETY: Forwarding to original `MoveFileWithProgressW` trampoline.
    unsafe {
        orig(
            pair.from(existing),
            pair.to(new_name),
            progress,
            data,
            flags,
        )
    }
}

unsafe extern "system" fn hook_copy_file_w(
    existing: *const u16,
    new_name: *const u16,
    fail_if_exists: i32,
) -> i32 {
    let orig = load_trampoline!(ORIG_COPY_FILE_W, CopyFileWF);
    let pair = Pair::new(existing, Purpose::Read, new_name);
    // SAFETY: Forwarding to original `CopyFileW` trampoline.
    unsafe { orig(pair.from(existing), pair.to(new_name), fail_if_exists) }
}

unsafe extern "system" fn hook_copy_file_ex_w(
    existing: *const u16,
    new_name: *const u16,
    progress: *const c_void,
    data: *const c_void,
    cancel: *mut i32,
    flags: u32,
) -> i32 {
    let orig = load_trampoline!(ORIG_COPY_FILE_EX_W, CopyFileExWF);
    let pair = Pair::new(existing, Purpose::Read, new_name);
    let (from, to) = (pair.from(existing), pair.to(new_name));
    // SAFETY: Forwarding to original `CopyFileExW` trampoline.
    unsafe { orig(from, to, progress, data, cancel, flags) }
}

unsafe extern "system" fn hook_copy_file_2(
    existing: *const u16,
    new_name: *const u16,
    params: *const c_void,
) -> i32 {
    let orig = load_trampoline!(ORIG_COPY_FILE_2, CopyFile2F);
    let pair = Pair::new(existing, Purpose::Read, new_name);
    // SAFETY: Forwarding to original `CopyFile2` trampoline.
    unsafe { orig(pair.from(existing), pair.to(new_name), params) }
}

unsafe extern "system" fn hook_replace_file_w(
    replaced: *const u16,
    replacement: *const u16,
    backup: *const u16,
    flags: u32,
    exclude: *const c_void,
    reserved: *const c_void,
) -> i32 {
    let orig = load_trampoline!(ORIG_REPLACE_FILE_W, ReplaceFileWF);
    let pair = Pair::new(replaced, Purpose::Remove, replacement);
    let kept = Pair::new(std::ptr::null(), Purpose::Remove, backup);
    let (from, to) = (pair.from(replaced), pair.to(replacement));
    // SAFETY: Forwarding to original `ReplaceFileW` trampoline.
    unsafe { orig(from, to, kept.to(backup), flags, exclude, reserved) }
}
