//! Arxan-immune FromSoftware `DlDeviceManager` VFS asset overrides.
//!
//! Zero bytes of the game executable's `.text` or `.rdata` sections are ever
//! modified: all interception happens by cloning vtables into our own memory
//! and swapping vtable pointers on heap objects (`disk_device`, EBL archive
//! devices, `DlFileOperator`, and `DLEBL::DLEncryptedBinderLightUtility`).
#![allow(clippy::undocumented_unsafe_blocks)]

use crate::state;
use crate::vfs_map::{UID_LEN, encode_uid_sso};
use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::ptr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

#[repr(C)]
struct CriticalSection([usize; 5]);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn EnterCriticalSection(cs: *mut CriticalSection);
    fn LeaveCriticalSection(cs: *mut CriticalSection);
}

const VTABLE_SLOTS: usize = 128;

static ARMED: AtomicBool = AtomicBool::new(false);
static DEVICE_MGR: AtomicUsize = AtomicUsize::new(0);
static MSVC2012: AtomicBool = AtomicBool::new(false);
static EBL_UTILITY_HOOKED: AtomicBool = AtomicBool::new(false);
/// Looking for the archive utility reads the game's whole data section, and not
/// every game has one: give up after this many tries.
const EBL_UTILITY_TRIES: usize = 24;
static EBL_UTILITY_TRIED: AtomicUsize = AtomicUsize::new(0);
static VFS_OVERRIDE_LOG_COUNT: AtomicUsize = AtomicUsize::new(0);

static ORIG_DISK_OPEN: AtomicUsize = AtomicUsize::new(0);
static HOOKED_DISK_VTABLE: AtomicUsize = AtomicUsize::new(0);
static DISK_DEVICE: AtomicUsize = AtomicUsize::new(0);

static ORIG_MAKE_EBL: AtomicUsize = AtomicUsize::new(0);

/// Cache of cloned vtables for EBL archive devices (up to 8 distinct classes).
const MAX_EBL_VTABLES: usize = 8;
static EBL_ORIG_VTABLES: [AtomicUsize; MAX_EBL_VTABLES] =
    [const { AtomicUsize::new(0) }; MAX_EBL_VTABLES];
static EBL_CLONED_VTABLES: [AtomicUsize; MAX_EBL_VTABLES] =
    [const { AtomicUsize::new(0) }; MAX_EBL_VTABLES];
static EBL_ORIG_OPENS: [AtomicUsize; MAX_EBL_VTABLES] =
    [const { AtomicUsize::new(0) }; MAX_EBL_VTABLES];

/// Cache of cloned vtables for `DlFileOperator` (up to 8 distinct classes).
const MAX_OP_VTABLES: usize = 8;
static OP_ORIG_VTABLES: [AtomicUsize; MAX_OP_VTABLES] =
    [const { AtomicUsize::new(0) }; MAX_OP_VTABLES];
static OP_CLONED_VTABLES: [AtomicUsize; MAX_OP_VTABLES] =
    [const { AtomicUsize::new(0) }; MAX_OP_VTABLES];
static OP_ORIG_SET1: [AtomicUsize; MAX_OP_VTABLES] =
    [const { AtomicUsize::new(0) }; MAX_OP_VTABLES];
static OP_ORIG_SET2: [AtomicUsize; MAX_OP_VTABLES] =
    [const { AtomicUsize::new(0) }; MAX_OP_VTABLES];
static OP_ORIG_SET3: [AtomicUsize; MAX_OP_VTABLES] =
    [const { AtomicUsize::new(0) }; MAX_OP_VTABLES];

static INSTALL_LOCK: Mutex<()> = Mutex::new(());

#[repr(C)]
#[derive(Clone, Copy)]
struct DlVectorRaw {
    words: [usize; 4],
}

impl DlVectorRaw {
    fn parts(self, msvc2012: bool) -> (usize, usize, usize, usize) {
        if msvc2012 {
            (self.words[0], self.words[1], self.words[2], self.words[3])
        } else {
            (self.words[1], self.words[2], self.words[3], self.words[0])
        }
    }

    fn valid_parts(
        self,
        elem_align: usize,
        msvc2012: bool,
    ) -> Option<(usize, usize, usize, usize)> {
        let (first, last, end, alloc) = self.parts(msvc2012);
        let ok = alloc != 0
            && alloc.is_multiple_of(8)
            && first.is_multiple_of(elem_align)
            && last.is_multiple_of(elem_align)
            && end.is_multiple_of(elem_align)
            && first <= last
            && last <= end;
        ok.then_some((first, last, end, alloc))
    }
}

#[repr(C)]
struct DlDeviceManager {
    devices: DlVectorRaw,
    spis: DlVectorRaw,
    disk_device: *mut DlDevice,
    virtual_roots: DlVectorRaw,
    bnd3_mounts: DlVectorRaw,
    bnd4_mounts: DlVectorRaw,
    bnd3_spi: usize,
    bnd4_spi: usize,
    mutex_vtable: usize,
    critical_section: CriticalSection,
    _unke8: u8,
}

#[repr(C)]
struct DlDevice {
    vtable: *const usize,
}

#[repr(C)]
struct DlFileOperator {
    vtable: *const usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawCxxString {
    buf: [u8; 16],
    len: usize,
    cap: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DlString2015 {
    alloc: usize,
    raw: RawCxxString,
    encoding: u8,
    _pad: [u8; 7],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DlString2012 {
    raw: RawCxxString,
    alloc: usize,
    encoding: u8,
    _pad: [u8; 7],
}

#[repr(C)]
#[derive(Clone, Copy)]
union DlUtf16String {
    msvc2015: DlString2015,
    msvc2012: DlString2012,
}

#[repr(C)]
struct DlVirtualRoot {
    root: DlUtf16String,
    expanded: DlUtf16String,
}

#[repr(C)]
struct DlVirtualMount {
    root: DlUtf16String,
    device: *mut DlDevice,
    size: usize,
}

type DlDeviceOpen = unsafe extern "C" fn(
    *mut DlDevice,
    *const DlUtf16String,
    *const u16,
    *mut c_void,
    usize,
    bool,
) -> *mut DlFileOperator;

type DlFileOpSetPath =
    unsafe extern "C" fn(*mut DlFileOperator, *const DlUtf16String, bool, bool) -> bool;

type MakeEblObject = unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void;

pub fn arm() {
    if let Some(host) = state::get() {
        MSVC2012.store(host.config.msvc2012, Ordering::Relaxed);
    }
    ARMED.store(true, Ordering::Release);
}

/// Attempt to locate `DlDeviceManager` and attach heap-vtable hooks. Safe to
/// call repeatedly; retries until `DlDeviceManager` and `EblUtility` exist.
pub fn try_install() {
    if !ARMED.load(Ordering::Acquire) {
        return;
    }
    let Ok(_guard) = INSTALL_LOCK.try_lock() else {
        return;
    };
    let Some(host) = state::get() else {
        return;
    };
    if host.vfs.is_empty() {
        return;
    }

    let mut mgr = DEVICE_MGR.load(Ordering::Acquire) as *mut DlDeviceManager;
    if mgr.is_null() {
        let Some(found) = (unsafe { find_device_manager(host.config.msvc2012) }) else {
            return;
        };
        DEVICE_MGR.store(found as usize, Ordering::Release);
        mgr = found;
        state::log_line(&format!("[vfs] found DlDeviceManager at {mgr:?}"));
    }

    unsafe {
        hook_manager_devices(mgr);
    }

    if EBL_UTILITY_HOOKED.load(Ordering::Acquire) {
        return;
    }
    if unsafe { try_hook_ebl_utility() } {
        EBL_UTILITY_HOOKED.store(true, Ordering::Release);
    } else if EBL_UTILITY_TRIED.fetch_add(1, Ordering::AcqRel) + 1 >= EBL_UTILITY_TRIES {
        state::log_line("[vfs] no EblUtility in this game");
        EBL_UTILITY_HOOKED.store(true, Ordering::Release);
    }
}

/// Refresh EBL device hooks whenever new archives (`DLC.bhd`, etc.) are mounted.
unsafe fn hook_manager_devices(mgr: *mut DlDeviceManager) {
    unsafe { EnterCriticalSection(&raw mut (*mgr).critical_section) };
    let msvc2012 = MSVC2012.load(Ordering::Relaxed);

    let disk = unsafe { (*mgr).disk_device };
    if !disk.is_null() {
        DISK_DEVICE.store(disk as usize, Ordering::Release);
        let cur_vt = unsafe { (*disk).vtable };
        let hooked_vt = HOOKED_DISK_VTABLE.load(Ordering::Acquire) as *const usize;
        if hooked_vt.is_null() {
            let orig_open = unsafe { *cur_vt.add(1) };
            let mut cloned = unsafe { clone_vtable(cur_vt) };
            cloned[1] = hook_disk_open_file as *const () as usize;
            let cloned_ptr = cloned.as_ptr();
            ORIG_DISK_OPEN.store(orig_open, Ordering::Release);
            HOOKED_DISK_VTABLE.store(cloned_ptr as usize, Ordering::Release);
            unsafe { (*disk).vtable = cloned_ptr };
            state::log_line(&format!(
                "[vfs] hooked disk_device={disk:?} (orig vtable={cur_vt:?})"
            ));
        } else if cur_vt != hooked_vt {
            unsafe { (*disk).vtable = hooked_vt };
        }
    }

    let mut newly_hooked = 0usize;
    let (d_first, d_last, _, _) = unsafe { (*mgr).devices.parts(msvc2012) };
    if d_first != 0 && d_last >= d_first {
        let count = (d_last - d_first) / std::mem::size_of::<*mut DlDevice>();
        for i in 0..count.min(256) {
            let dev = unsafe { *(d_first as *const *mut DlDevice).add(i) };
            if !dev.is_null() && dev != disk && unsafe { hook_ebl_device(dev) } {
                newly_hooked += 1;
            }
        }
    }

    for vec_raw in [unsafe { (*mgr).bnd4_mounts }, unsafe { (*mgr).bnd3_mounts }] {
        let (m_first, m_last, _, _) = vec_raw.parts(msvc2012);
        if m_first != 0 && m_last >= m_first {
            let count = (m_last - m_first) / std::mem::size_of::<DlVirtualMount>();
            for i in 0..count.min(256) {
                let mount = unsafe { &*(m_first as *const DlVirtualMount).add(i) };
                if !mount.device.is_null()
                    && mount.device != disk
                    && unsafe { hook_ebl_device(mount.device) }
                {
                    newly_hooked += 1;
                }
            }
        }
    }

    unsafe { LeaveCriticalSection(&raw mut (*mgr).critical_section) };
    if newly_hooked > 0 {
        state::log_line(&format!(
            "[vfs] hooked {newly_hooked} EBL archive device(s)"
        ));
    }
}

unsafe fn hook_ebl_device(dev: *mut DlDevice) -> bool {
    let cur_vt = unsafe { (*dev).vtable };
    if cur_vt.is_null() {
        return false;
    }
    for cloned in &EBL_CLONED_VTABLES {
        if cloned.load(Ordering::Acquire) == cur_vt as usize {
            return false;
        }
    }
    for i in 0..MAX_EBL_VTABLES {
        if EBL_ORIG_VTABLES[i].load(Ordering::Acquire) == cur_vt as usize {
            let cloned_ptr = EBL_CLONED_VTABLES[i].load(Ordering::Acquire) as *const usize;
            if !cloned_ptr.is_null() {
                unsafe { (*dev).vtable = cloned_ptr };
                return true;
            }
        }
    }
    let tramps: [DlDeviceOpen; MAX_EBL_VTABLES] = [
        hook_ebl_open::<0>,
        hook_ebl_open::<1>,
        hook_ebl_open::<2>,
        hook_ebl_open::<3>,
        hook_ebl_open::<4>,
        hook_ebl_open::<5>,
        hook_ebl_open::<6>,
        hook_ebl_open::<7>,
    ];
    for i in 0..MAX_EBL_VTABLES {
        if EBL_ORIG_VTABLES[i]
            .compare_exchange(0, cur_vt as usize, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let orig_open = unsafe { *cur_vt.add(1) };
            let mut cloned = unsafe { clone_vtable(cur_vt) };
            cloned[1] = tramps[i] as usize;
            let cloned_ptr = cloned.as_ptr();
            EBL_ORIG_OPENS[i].store(orig_open, Ordering::Release);
            EBL_CLONED_VTABLES[i].store(cloned_ptr as usize, Ordering::Release);
            unsafe { (*dev).vtable = cloned_ptr };
            return true;
        }
    }
    false
}

unsafe fn hook_file_operator(op: *mut DlFileOperator) {
    if op.is_null() {
        return;
    }
    let cur_vt = unsafe { (*op).vtable };
    if cur_vt.is_null() {
        return;
    }
    for cloned in &OP_CLONED_VTABLES {
        if cloned.load(Ordering::Acquire) == cur_vt as usize {
            return;
        }
    }
    for i in 0..MAX_OP_VTABLES {
        if OP_ORIG_VTABLES[i].load(Ordering::Acquire) == cur_vt as usize {
            let cloned_ptr = OP_CLONED_VTABLES[i].load(Ordering::Acquire) as *const usize;
            if !cloned_ptr.is_null() {
                unsafe { (*op).vtable = cloned_ptr };
            }
            return;
        }
    }
    let s1: [DlFileOpSetPath; MAX_OP_VTABLES] = [
        hook_op_set1::<0>,
        hook_op_set1::<1>,
        hook_op_set1::<2>,
        hook_op_set1::<3>,
        hook_op_set1::<4>,
        hook_op_set1::<5>,
        hook_op_set1::<6>,
        hook_op_set1::<7>,
    ];
    let s2: [DlFileOpSetPath; MAX_OP_VTABLES] = [
        hook_op_set2::<0>,
        hook_op_set2::<1>,
        hook_op_set2::<2>,
        hook_op_set2::<3>,
        hook_op_set2::<4>,
        hook_op_set2::<5>,
        hook_op_set2::<6>,
        hook_op_set2::<7>,
    ];
    let s3: [DlFileOpSetPath; MAX_OP_VTABLES] = [
        hook_op_set3::<0>,
        hook_op_set3::<1>,
        hook_op_set3::<2>,
        hook_op_set3::<3>,
        hook_op_set3::<4>,
        hook_op_set3::<5>,
        hook_op_set3::<6>,
        hook_op_set3::<7>,
    ];
    for i in 0..MAX_OP_VTABLES {
        if OP_ORIG_VTABLES[i]
            .compare_exchange(0, cur_vt as usize, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let mut cloned = unsafe { clone_vtable(cur_vt) };
            OP_ORIG_SET1[i].store(cloned[2], Ordering::Release);
            OP_ORIG_SET2[i].store(cloned[3], Ordering::Release);
            OP_ORIG_SET3[i].store(cloned[4], Ordering::Release);
            cloned[2] = s1[i] as usize;
            cloned[3] = s2[i] as usize;
            cloned[4] = s3[i] as usize;
            let cloned_ptr = cloned.as_ptr();
            OP_CLONED_VTABLES[i].store(cloned_ptr as usize, Ordering::Release);
            unsafe { (*op).vtable = cloned_ptr };
            return;
        }
    }
}

/// A copy of a vtable that stays for good. The slot before the first function
/// holds the class information (`dynamic_cast`, `typeid`) and is copied too.
struct ClonedVtable(&'static mut [usize; VTABLE_SLOTS + 1]);

impl ClonedVtable {
    fn as_ptr(&self) -> *const usize {
        self.0[1..].as_ptr()
    }
}

impl std::ops::Index<usize> for ClonedVtable {
    type Output = usize;
    fn index(&self, slot: usize) -> &usize {
        &self.0[slot + 1]
    }
}

impl std::ops::IndexMut<usize> for ClonedVtable {
    fn index_mut(&mut self, slot: usize) -> &mut usize {
        &mut self.0[slot + 1]
    }
}

unsafe fn clone_vtable(vtable: *const usize) -> ClonedVtable {
    let mut copy = Box::new([0usize; VTABLE_SLOTS + 1]);
    let limit = main_pe_section(b".rdata")
        .and_then(|(start, end)| {
            let addr = vtable as usize;
            (addr >= start && addr < end)
                .then_some(((end - addr) / std::mem::size_of::<usize>()).min(VTABLE_SLOTS))
        })
        .unwrap_or(16);
    copy[0] = unsafe { *vtable.sub(1) };
    for (i, slot) in copy[1..].iter_mut().enumerate().take(limit) {
        *slot = unsafe { *vtable.add(i) };
    }
    ClonedVtable(Box::leak(copy))
}

unsafe extern "C" fn hook_disk_open_file(
    device: *mut DlDevice,
    path: *const DlUtf16String,
    path_cstr: *const u16,
    container: *mut c_void,
    allocator: usize,
    is_temp_file: bool,
) -> *mut DlFileOperator {
    if !EBL_UTILITY_HOOKED.load(Ordering::Acquire) {
        try_install();
    } else if let Ok(_g) = INSTALL_LOCK.try_lock() {
        let mgr = DEVICE_MGR.load(Ordering::Acquire) as *mut DlDeviceManager;
        if !mgr.is_null() {
            unsafe { hook_manager_devices(mgr) };
        }
    }

    let orig: DlDeviceOpen = unsafe { std::mem::transmute(ORIG_DISK_OPEN.load(Ordering::Acquire)) };
    let mut op = ptr::null_mut();
    if let Some((sso_str, uid_buf)) = unsafe { override_dl_string(path, path_cstr) } {
        op = unsafe {
            orig(
                device,
                &sso_str,
                uid_buf.as_ptr(),
                container,
                allocator,
                is_temp_file,
            )
        };
    }
    if op.is_null() {
        // Not in a mod, or the mod's file can't be opened: the game's own file.
        op = unsafe { orig(device, path, path_cstr, container, allocator, is_temp_file) };
    }
    if !op.is_null() {
        unsafe { hook_file_operator(op) };
    }
    op
}

unsafe extern "C" fn hook_ebl_open<const IDX: usize>(
    device: *mut DlDevice,
    path: *const DlUtf16String,
    path_cstr: *const u16,
    container: *mut c_void,
    allocator: usize,
    is_temp_file: bool,
) -> *mut DlFileOperator {
    if let Some((sso_str, uid_buf)) = unsafe { override_dl_string(path, path_cstr) } {
        let disk = DISK_DEVICE.load(Ordering::Acquire) as *mut DlDevice;
        let disk_open = ORIG_DISK_OPEN.load(Ordering::Acquire);
        if !disk.is_null() && disk_open != 0 {
            let orig_disk: DlDeviceOpen = unsafe { std::mem::transmute(disk_open) };
            let op = unsafe {
                orig_disk(
                    disk,
                    &sso_str,
                    uid_buf.as_ptr(),
                    container,
                    allocator,
                    is_temp_file,
                )
            };
            if !op.is_null() {
                unsafe { hook_file_operator(op) };
                return op;
            }
        }
    }
    let orig: DlDeviceOpen =
        unsafe { std::mem::transmute(EBL_ORIG_OPENS[IDX].load(Ordering::Acquire)) };
    unsafe { orig(device, path, path_cstr, container, allocator, is_temp_file) }
}

unsafe extern "C" fn hook_op_set1<const IDX: usize>(
    op: *mut DlFileOperator,
    path: *const DlUtf16String,
    b1: bool,
    b2: bool,
) -> bool {
    let orig: DlFileOpSetPath =
        unsafe { std::mem::transmute(OP_ORIG_SET1[IDX].load(Ordering::Acquire)) };
    if let Some((sso, _)) = unsafe { override_dl_string(path, ptr::null()) } {
        return unsafe { orig(op, &sso, b1, b2) };
    }
    unsafe { orig(op, path, b1, b2) }
}

unsafe extern "C" fn hook_op_set2<const IDX: usize>(
    op: *mut DlFileOperator,
    path: *const DlUtf16String,
    b1: bool,
    b2: bool,
) -> bool {
    let orig: DlFileOpSetPath =
        unsafe { std::mem::transmute(OP_ORIG_SET2[IDX].load(Ordering::Acquire)) };
    if let Some((sso, _)) = unsafe { override_dl_string(path, ptr::null()) } {
        return unsafe { orig(op, &sso, b1, b2) };
    }
    unsafe { orig(op, path, b1, b2) }
}

unsafe extern "C" fn hook_op_set3<const IDX: usize>(
    op: *mut DlFileOperator,
    path: *const DlUtf16String,
    b1: bool,
    b2: bool,
) -> bool {
    let orig: DlFileOpSetPath =
        unsafe { std::mem::transmute(OP_ORIG_SET3[IDX].load(Ordering::Acquire)) };
    if let Some((sso, _)) = unsafe { override_dl_string(path, ptr::null()) } {
        return unsafe { orig(op, &sso, b1, b2) };
    }
    unsafe { orig(op, path, b1, b2) }
}

unsafe extern "C" fn hook_make_ebl_object(
    this: *mut c_void,
    path: *const u16,
    allocator: usize,
) -> *mut c_void {
    if unsafe { is_virtual_overridden(ptr::null(), path) } {
        return ptr::null_mut();
    }
    let orig: MakeEblObject = unsafe { std::mem::transmute(ORIG_MAKE_EBL.load(Ordering::Acquire)) };
    unsafe { orig(this, path, allocator) }
}

unsafe fn is_virtual_overridden(path: *const DlUtf16String, path_cstr: *const u16) -> bool {
    let Some(host) = state::get() else {
        return false;
    };
    let Some(wide) = (unsafe { read_path_wide(path, path_cstr) }) else {
        return false;
    };
    let expanded = unsafe { expand_virtual_roots(&wide) };
    let text = OsString::from_wide(&expanded)
        .to_string_lossy()
        .into_owned();
    host.vfs.virtual_index(&text).is_some()
}

unsafe fn override_dl_string(
    path: *const DlUtf16String,
    path_cstr: *const u16,
) -> Option<(DlUtf16String, [u16; 8])> {
    let host = state::get()?;
    let wide = unsafe { read_path_wide(path, path_cstr) }?;
    let expanded = unsafe { expand_virtual_roots(&wide) };
    let text = OsString::from_wide(&expanded)
        .to_string_lossy()
        .into_owned();
    let idx = host.vfs.virtual_index(&text)?;
    let uid = encode_uid_sso(idx)?;
    if let Some(entry) = host.vfs.entry(idx)
        && VFS_OVERRIDE_LOG_COUNT.fetch_add(1, Ordering::Relaxed) < 60
    {
        state::log_line(&format!("[vfs] {text} -> {}", entry.display));
    }

    let msvc2012 = MSVC2012.load(Ordering::Relaxed);
    let alloc = if !path.is_null() {
        unsafe {
            if msvc2012 {
                (*path).msvc2012.alloc
            } else {
                (*path).msvc2015.alloc
            }
        }
    } else {
        0
    };

    let mut raw_buf = [0u8; 16];
    for (i, &unit) in uid.iter().enumerate() {
        let [lo, hi] = unit.to_le_bytes();
        raw_buf[i * 2] = lo;
        raw_buf[i * 2 + 1] = hi;
    }
    let raw = RawCxxString {
        buf: raw_buf,
        len: UID_LEN,
        cap: UID_LEN,
    };
    let dl_str = if msvc2012 {
        DlUtf16String {
            msvc2012: DlString2012 {
                raw,
                alloc,
                encoding: 1,
                _pad: [0; 7],
            },
        }
    } else {
        DlUtf16String {
            msvc2015: DlString2015 {
                alloc,
                raw,
                encoding: 1,
                _pad: [0; 7],
            },
        }
    };
    Some((dl_str, uid))
}

unsafe fn read_dl_string_slice<'a>(s: *const DlUtf16String, msvc2012: bool) -> Option<&'a [u16]> {
    if s.is_null() {
        return None;
    }
    let (raw, encoding) = unsafe {
        if msvc2012 {
            ((*s).msvc2012.raw, (*s).msvc2012.encoding)
        } else {
            ((*s).msvc2015.raw, (*s).msvc2015.encoding)
        }
    };
    if encoding != 1 || raw.len > 4096 || raw.cap < raw.len {
        return None;
    }
    let ptr = if raw.cap < 8 {
        if msvc2012 {
            unsafe { (&raw const (*s).msvc2012.raw.buf) as *const u16 }
        } else {
            unsafe { (&raw const (*s).msvc2015.raw.buf) as *const u16 }
        }
    } else {
        let heap = usize::from_le_bytes(raw.buf[..8].try_into().ok()?) as *const u16;
        if heap.is_null() {
            return None;
        }
        heap
    };
    Some(unsafe { std::slice::from_raw_parts(ptr, raw.len) })
}

unsafe fn read_path_wide(path: *const DlUtf16String, path_cstr: *const u16) -> Option<Vec<u16>> {
    let msvc2012 = MSVC2012.load(Ordering::Relaxed);
    if let Some(slice) = unsafe { read_dl_string_slice(path, msvc2012) }
        && !slice.is_empty()
    {
        return Some(slice.to_vec());
    }
    if !path_cstr.is_null() {
        let mut len = 0usize;
        while len < 4096 && unsafe { *path_cstr.add(len) } != 0 {
            len += 1;
        }
        if len > 0 {
            return Some(unsafe { std::slice::from_raw_parts(path_cstr, len) }.to_vec());
        }
    }
    None
}

unsafe fn expand_virtual_roots(path: &[u16]) -> Vec<u16> {
    let mgr = DEVICE_MGR.load(Ordering::Acquire) as *mut DlDeviceManager;
    if mgr.is_null() {
        return path.to_vec();
    }
    let msvc2012 = MSVC2012.load(Ordering::Relaxed);
    let mut cur = path.to_vec();

    unsafe { EnterCriticalSection(&raw mut (*mgr).critical_section) };
    let (v_first, v_last, _, _) = unsafe { (*mgr).virtual_roots.parts(msvc2012) };
    let count = if v_first != 0 && v_last >= v_first {
        ((v_last - v_first) / std::mem::size_of::<DlVirtualRoot>()).min(256)
    } else {
        0
    };
    for _ in 0..8 {
        let Some(pos) = cur
            .windows(2)
            .position(|w| w[0] == b':' as u16 && (w[1] == b'/' as u16 || w[1] == b'\\' as u16))
        else {
            break;
        };
        let root = &cur[..pos];
        let mut replaced = None;
        for i in 0..count {
            let entry = unsafe { &*(v_first as *const DlVirtualRoot).add(i) };
            let Some(eroot) = (unsafe { read_dl_string_slice(&entry.root, msvc2012) }) else {
                continue;
            };
            if eq_wide_ascii_ci(root, eroot)
                && let Some(exp) = unsafe { read_dl_string_slice(&entry.expanded, msvc2012) }
            {
                let mut next = Vec::with_capacity(exp.len() + cur.len() - pos);
                next.extend_from_slice(exp);
                if !exp.ends_with(&[b'/' as u16]) && !exp.ends_with(&[b'\\' as u16]) {
                    next.push(b'/' as u16);
                }
                next.extend_from_slice(&cur[pos + 2..]);
                replaced = Some(next);
                break;
            }
        }
        match replaced {
            Some(next) => cur = next,
            None => break,
        }
    }
    unsafe { LeaveCriticalSection(&raw mut (*mgr).critical_section) };
    cur
}

fn eq_wide_ascii_ci(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b.iter()).all(|(&x, &y)| {
            let lx = if (b'A' as u16..=b'Z' as u16).contains(&x) {
                x + 32
            } else {
                x
            };
            let ly = if (b'A' as u16..=b'Z' as u16).contains(&y) {
                y + 32
            } else {
                y
            };
            lx == ly
        })
}

unsafe fn find_device_manager(msvc2012: bool) -> Option<*mut DlDeviceManager> {
    let (data_start, data_end) = main_pe_section(b".data")?;
    let (rdata_start, rdata_end) = main_pe_section(b".rdata")?;
    let struct_size = std::mem::size_of::<DlDeviceManager>();

    let mut cursor = (data_start + 7) & !7;
    while cursor + 8 <= data_end {
        let candidate = unsafe { *(cursor as *const usize) };
        if candidate >= data_start
            && candidate.saturating_add(struct_size) <= data_end
            && candidate.is_multiple_of(8)
        {
            let mgr = candidate as *const DlDeviceManager;
            if unsafe {
                verify_manager(mgr, data_start..data_end, rdata_start..rdata_end, msvc2012)
            } {
                return Some(mgr as *mut DlDeviceManager);
            }
        }
        cursor += 8;
    }
    None
}

unsafe fn verify_manager(
    mgr: *const DlDeviceManager,
    data: std::ops::Range<usize>,
    rdata: std::ops::Range<usize>,
    msvc2012: bool,
) -> bool {
    let Some((_, _, _, alloc)) = (unsafe { (*mgr).devices.valid_parts(8, msvc2012) }) else {
        return false;
    };
    if !data.contains(&alloc) {
        return false;
    }
    for vec_raw in [
        unsafe { (*mgr).spis },
        unsafe { (*mgr).virtual_roots },
        unsafe { (*mgr).bnd3_mounts },
        unsafe { (*mgr).bnd4_mounts },
    ] {
        let Some((_, _, _, other_alloc)) = vec_raw.valid_parts(8, msvc2012) else {
            return false;
        };
        if other_alloc != alloc {
            return false;
        }
    }
    let disk = unsafe { (*mgr).disk_device as usize };
    let bnd3 = unsafe { (*mgr).bnd3_spi };
    let bnd4 = unsafe { (*mgr).bnd4_spi };
    let mutex_vt = unsafe { (*mgr).mutex_vtable };
    disk != 0
        && disk.is_multiple_of(8)
        && bnd3 != 0
        && bnd3.is_multiple_of(8)
        && bnd4 != 0
        && bnd4.is_multiple_of(8)
        && mutex_vt.is_multiple_of(8)
        && rdata.contains(&mutex_vt)
}

/// The game's only object of a class, by the class's name in its type info
/// (ending with a zero): the address of its vtable, and its own.
pub unsafe fn find_object(class: &[u8]) -> Option<(usize, usize)> {
    let base = unsafe { GetModuleHandleW(ptr::null()) as usize };
    if base == 0 {
        return None;
    }
    let (data_start, data_end) = main_pe_section(b".data")?;
    let (rdata_start, rdata_end) = main_pe_section(b".rdata")?;
    let data =
        unsafe { std::slice::from_raw_parts(data_start as *const u8, data_end - data_start) };
    let name_off = data.windows(class.len()).position(|w| w == class)?;
    let td_addr = data_start + name_off - 16;
    let td_rva = (td_addr - base) as u32;

    let rdata =
        unsafe { std::slice::from_raw_parts(rdata_start as *const u8, rdata_end - rdata_start) };
    let mut col_addr = None;
    for off in (0..rdata.len().saturating_sub(24)).step_by(4) {
        let sig = u32::from_le_bytes(rdata[off..off + 4].try_into().unwrap());
        let v_off = u32::from_le_bytes(rdata[off + 4..off + 8].try_into().unwrap());
        let td = u32::from_le_bytes(rdata[off + 12..off + 16].try_into().unwrap());
        if sig == 1 && v_off == 0 && td == td_rva {
            col_addr = Some(rdata_start + off);
            break;
        }
    }
    let col_addr = col_addr?;

    let mut vtable_addr = None;
    for off in (0..rdata.len().saturating_sub(16)).step_by(8) {
        let q = usize::from_le_bytes(rdata[off..off + 8].try_into().unwrap());
        if q == col_addr {
            vtable_addr = Some(rdata_start + off + 8);
            break;
        }
    }
    let vtable_addr = vtable_addr?;

    for off in (0..data.len().saturating_sub(8)).step_by(8) {
        let q = usize::from_le_bytes(data[off..off + 8].try_into().unwrap());
        if q == vtable_addr {
            return Some((vtable_addr, data_start + off));
        }
        if q > 0x10000
            && q.is_multiple_of(8)
            && !(rdata_start..rdata_end).contains(&q)
            && (0x0000_0000_0100_0000..0x0000_7fff_ffff_0000).contains(&q)
            && is_writable_ptr(q)
            && unsafe { *(q as *const usize) } == vtable_addr
        {
            return Some((vtable_addr, q));
        }
    }
    None
}

unsafe fn try_hook_ebl_utility() -> bool {
    let class = b".?AVDLEncryptedBinderLightUtility@DLEBL@@\0";
    let Some((vtable_addr, instance)) = (unsafe { find_object(class) }) else {
        return false;
    };
    let instance_ptr = instance as *mut *const usize;
    let orig_vt = vtable_addr as *const usize;
    let orig_make = unsafe { *orig_vt.add(1) };
    let mut cloned = unsafe { clone_vtable(orig_vt) };
    cloned[1] = hook_make_ebl_object as *const () as usize;
    let cloned_ptr = cloned.as_ptr();
    ORIG_MAKE_EBL.store(orig_make, Ordering::Release);
    unsafe { *instance_ptr = cloned_ptr };
    state::log_line(&format!(
        "[vfs] hooked EblUtility instance={instance_ptr:?} (vtable={orig_vt:?})"
    ));
    true
}

pub fn is_writable_ptr(addr: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualQuery,
    };
    let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let sz = unsafe {
        VirtualQuery(
            addr as *const c_void,
            &mut mbi,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    sz != 0 && mbi.State == MEM_COMMIT && (mbi.Protect & PAGE_READWRITE) != 0
}

fn main_pe_section(name: &[u8]) -> Option<(usize, usize)> {
    let base = unsafe { GetModuleHandleW(ptr::null()) as usize };
    if base == 0 {
        return None;
    }
    unsafe {
        if *(base as *const u16) != 0x5A4D {
            return None;
        }
        let nt_off = *((base + 0x3C) as *const u32) as usize;
        let nt = base + nt_off;
        if *(nt as *const u32) != 0x0000_4550 {
            return None;
        }
        let count = *((nt + 6) as *const u16) as usize;
        let opt_size = *((nt + 20) as *const u16) as usize;
        let first = nt + 24 + opt_size;
        for i in 0..count {
            let hdr = first + i * 40;
            let raw_name = std::slice::from_raw_parts(hdr as *const u8, 8);
            let len = raw_name.iter().position(|&b| b == 0).unwrap_or(8);
            if &raw_name[..len] == name {
                let vsize = *((hdr + 8) as *const u32) as usize;
                let va = *((hdr + 12) as *const u32) as usize;
                let rsize = *((hdr + 16) as *const u32) as usize;
                let size = vsize.max(rsize);
                return Some((base + va, base + va + size));
            }
        }
    }
    None
}
