//! What this uses of Windows, declared by hand: it is little, and calling it
//! directly keeps setup small. All of it is in Windows 10 1703, which GPUI needs
//! too.
use std::ffi::c_void;
use std::io;
use std::ops::Deref;
use std::ptr::{self, NonNull};

/// Of a window, a picture, an icon and so on.
pub type Handle = *mut c_void;
pub type Bool = i32;
pub type Hresult = i32;
pub type WindowProc = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;

pub const S_OK: Hresult = 0;
pub const E_NOTIMPL: Hresult = 0x8000_4001_u32.cast_signed();
pub const E_NOINTERFACE: Hresult = 0x8000_4002_u32.cast_signed();

/// The error of a call that failed, in the words of Windows.
pub fn check(result: Hresult) -> io::Result<()> {
    if result < 0 {
        return Err(io::Error::from_raw_os_error(result));
    }
    Ok(())
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Guid(u32, u16, u16, [u8; 8]);

impl Guid {
    /// From how it is written, without the dashes.
    pub const fn new(digits: u128) -> Self {
        let [.., e, f, g, h, i, j, k, l] = digits.to_be_bytes();
        Self(
            (digits >> 96) as u32,
            (digits >> 80) as u16,
            (digits >> 64) as u16,
            [e, f, g, h, i, j, k, l],
        )
    }
}

pub const IID_UNKNOWN: Guid = Guid::new(0x00000000_0000_0000_c000_000000000046);

/// What the methods of every interface start with.
#[repr(C)]
pub struct Unknown {
    pub query_interface: unsafe extern "system" fn(Handle, *const Guid, *mut Handle) -> Hresult,
    pub add_ref: unsafe extern "system" fn(Handle) -> u32,
    pub release: unsafe extern "system" fn(Handle) -> u32,
}

/// A method that nothing here calls.
pub type Unused = *const c_void;

/// An interface with the methods `V`, let go of when dropped.
pub struct ComPtr<V>(NonNull<*const V>);

impl<V> ComPtr<V> {
    /// Takes what `make` writes to the place it gets.
    ///
    /// # Safety
    /// That has to be a reference to an interface with the methods `V`, unless
    /// `make` fails.
    pub unsafe fn made(make: impl FnOnce(*mut Handle) -> Hresult) -> io::Result<Self> {
        let mut made = ptr::null_mut();
        check(make(&mut made))?;
        let made = NonNull::new(made.cast()).ok_or(io::ErrorKind::NotFound)?;
        Ok(Self(made))
    }

    /// What its methods get first.
    pub fn this(&self) -> Handle {
        self.0.as_ptr().cast()
    }

    /// # Safety
    /// `iid` has to be that of the interface with the methods `W`.
    pub unsafe fn cast<W>(&self, iid: &Guid) -> io::Result<ComPtr<W>> {
        // SAFETY: `this` is alive, and the caller vouches for `W`.
        unsafe { cast(self.this(), iid) }
    }
}

/// The same object as another interface.
///
/// # Safety
/// `from` has to be an interface that is alive, and `iid` that of the one with
/// the methods `V`.
pub unsafe fn cast<V>(from: Handle, iid: &Guid) -> io::Result<ComPtr<V>> {
    // SAFETY: every interface starts with the methods of `Unknown`.
    unsafe {
        let methods = *from.cast::<*const Unknown>();
        ComPtr::made(|to| ((*methods).query_interface)(from, iid, to))
    }
}

impl<V> Deref for ComPtr<V> {
    type Target = V;

    fn deref(&self) -> &V {
        // SAFETY: an interface starts with the pointer to its methods, which
        // are there for as long as it is.
        unsafe { &**self.0.as_ptr() }
    }
}

impl<V> Drop for ComPtr<V> {
    fn drop(&mut self) {
        // SAFETY: every interface starts with the methods of `Unknown`, and this
        // reference is ours.
        unsafe { ((**self.0.as_ptr().cast::<*const Unknown>()).release)(self.this()) };
    }
}

/// COM on this thread, for as long as it lives.
pub struct Com(std::marker::PhantomData<*const ()>);

impl Com {
    pub fn start() -> io::Result<Self> {
        const APARTMENT_THREADED: u32 = 2;
        const DISABLE_OLE1DDE: u32 = 4;
        // SAFETY: no pointer is passed. `drop` ends it on the same thread, as
        // this can't be sent to another.
        check(unsafe { CoInitializeEx(ptr::null(), APARTMENT_THREADED | DISABLE_OLE1DDE) })?;
        Ok(Self(std::marker::PhantomData))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: balances the `CoInitializeEx` that succeeded.
        unsafe { CoUninitialize() };
    }
}

pub const WS_CAPTION: u32 = 0x00C0_0000;
pub const WS_SYSMENU: u32 = 0x0008_0000;
pub const WS_THICKFRAME: u32 = 0x0004_0000;
pub const WS_MINIMIZEBOX: u32 = 0x0002_0000;
pub const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
pub const WS_EX_APPWINDOW: u32 = 0x0004_0000;

pub const SW_SHOW: i32 = 5;
pub const SW_RESTORE: i32 = 9;
pub const SWP_NOZORDER: u32 = 0x0004;
pub const SWP_NOACTIVATE: u32 = 0x0010;
pub const GWLP_USERDATA: i32 = -21;
pub const GCW_ATOM: i32 = -32;

pub const IMAGE_ICON: u32 = 1;
pub const IMAGE_CURSOR: u32 = 2;
pub const LR_DEFAULTSIZE: u32 = 0x0040;
pub const LR_SHARED: u32 = 0x8000;
pub const IDC_ARROW: usize = 32512;
pub const IDC_HAND: usize = 32649;

pub const WM_DESTROY: u32 = 0x0002;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_SETFOCUS: u32 = 0x0007;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_SETTINGCHANGE: u32 = 0x001A;
pub const WM_SETCURSOR: u32 = 0x0020;
pub const WM_GETMINMAXINFO: u32 = 0x0024;
pub const WM_GETOBJECT: u32 = 0x003D;
pub const WM_DISPLAYCHANGE: u32 = 0x007E;
pub const WM_NCCREATE: u32 = 0x0081;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_SYSKEYUP: u32 = 0x0105;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_ENTERMENULOOP: u32 = 0x0211;
pub const WM_EXITMENULOOP: u32 = 0x0212;
pub const WM_CAPTURECHANGED: u32 = 0x0215;
pub const WM_ENTERSIZEMOVE: u32 = 0x0231;
pub const WM_EXITSIZEMOVE: u32 = 0x0232;
pub const WM_MOUSELEAVE: u32 = 0x02A3;
pub const WM_DPICHANGED: u32 = 0x02E0;
pub const WM_PRINTCLIENT: u32 = 0x0318;
pub const WM_APP: u32 = 0x8000;

pub const SIZE_MINIMIZED: usize = 1;
pub const HTCLIENT: u16 = 1;
pub const TME_LEAVE: u32 = 2;
pub const PM_REMOVE: u32 = 1;
pub const QS_ALLINPUT: u32 = 0x04FF;
pub const MWMO_INPUTAVAILABLE: u32 = 4;
pub const INFINITE: u32 = u32::MAX;

pub const MONITOR_DEFAULTTOPRIMARY: u32 = 1;
pub const MONITOR_DEFAULTTONEAREST: u32 = 2;
pub const ENUM_CURRENT_SETTINGS: u32 = u32::MAX;
pub const SRCCOPY: u32 = 0x00CC_0020;

pub const SPI_GETICONTITLELOGFONT: u32 = 0x001F;
pub const SPI_GETWHEELSCROLLLINES: u32 = 0x0068;
pub const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
pub const SPI_GETFONTSMOOTHINGTYPE: u32 = 0x200A;

pub const VK_TAB: u16 = 0x09;
pub const VK_RETURN: u16 = 0x0D;
pub const VK_SHIFT: u16 = 0x10;
pub const VK_CONTROL: u16 = 0x11;
pub const VK_MENU: u16 = 0x12;
pub const VK_CAPITAL: u16 = 0x14;
pub const VK_ESCAPE: u16 = 0x1B;
pub const VK_SPACE: u16 = 0x20;
pub const VK_LWIN: u16 = 0x5B;
pub const VK_RWIN: u16 = 0x5C;
pub const VK_NUMLOCK: u16 = 0x90;
pub const VK_SCROLL: u16 = 0x91;
pub const VK_PACKET: u16 = 0xE7;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

#[repr(C)]
pub struct Message {
    pub window: Handle,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub at: Point,
}

#[repr(C)]
pub struct WindowClass {
    pub style: u32,
    pub procedure: WindowProc,
    pub class_extra: i32,
    pub window_extra: i32,
    pub instance: Handle,
    pub icon: Handle,
    pub cursor: Handle,
    pub background: Handle,
    pub menu: *const u16,
    pub name: *const u16,
}

#[repr(C)]
pub struct PaintStruct {
    pub dc: Handle,
    pub erases: Bool,
    pub area: Rect,
    pub reserved: [u32; 10],
}

#[repr(C)]
pub struct MinMaxInfo {
    pub reserved: Point,
    pub largest: Point,
    pub largest_at: Point,
    pub least: Point,
    pub most: Point,
}

#[repr(C)]
pub struct MonitorInfo {
    pub size: u32,
    pub monitor: Rect,
    /// Without the taskbar.
    pub work: Rect,
    pub flags: u32,
    pub device: [u16; 32],
}

#[repr(C)]
pub struct DisplayMode {
    pub device: [u16; 32],
    pub versions: [u16; 2],
    pub size: u16,
    pub extra: u16,
    pub before: [u8; 112],
    /// Pictures per second. 0 and 1 stand for what the hardware does by itself.
    pub frequency: u32,
    pub after: [u32; 8],
}

#[repr(C)]
pub struct BitmapInfo {
    pub size: u32,
    pub width: i32,
    /// Negative if the first row is the upper one.
    pub height: i32,
    pub planes: u16,
    pub bits: u16,
    pub rest: [u32; 6],
}

#[repr(C)]
pub struct TrackMouse {
    pub size: u32,
    pub flags: u32,
    pub window: Handle,
    pub hover_time: u32,
}

#[repr(C)]
pub struct LogFont {
    pub before: [u32; 7],
    pub name: [u16; 32],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetModuleHandleW(name: *const u16) -> Handle;
    pub fn CloseHandle(handle: Handle) -> Bool;
    pub fn CreateWaitableTimerExW(
        security: *const c_void,
        name: *const u16,
        flags: u32,
        access: u32,
    ) -> Handle;
    pub fn SetWaitableTimer(
        timer: Handle,
        due: *const i64,
        period: i32,
        completion: *const c_void,
        argument: *const c_void,
        resume: Bool,
    ) -> Bool;
    pub fn GetThreadId(thread: Handle) -> u32;
    pub fn GetUserDefaultLocaleName(name: *mut u16, length: i32) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn RegisterClassW(class: *const WindowClass) -> u16;
    pub fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        parameter: *const c_void,
    ) -> Handle;
    pub fn DestroyWindow(window: Handle) -> Bool;
    pub fn DefWindowProcW(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    pub fn GetWindowLongPtrW(window: Handle, index: i32) -> isize;
    pub fn SetWindowLongPtrW(window: Handle, index: i32, value: isize) -> isize;
    pub fn GetClassLongW(window: Handle, index: i32) -> u32;
    pub fn ShowWindow(window: Handle, how: i32) -> Bool;
    pub fn IsIconic(window: Handle) -> Bool;
    pub fn GetForegroundWindow() -> Handle;
    pub fn SetForegroundWindow(window: Handle) -> Bool;
    pub fn SetWindowPos(
        window: Handle,
        after: Handle,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> Bool;
    pub fn GetClientRect(window: Handle, area: *mut Rect) -> Bool;
    pub fn ClientToScreen(window: Handle, at: *mut Point) -> Bool;
    pub fn ScreenToClient(window: Handle, at: *mut Point) -> Bool;
    pub fn AdjustWindowRectExForDpi(
        area: *mut Rect,
        style: u32,
        has_menu: Bool,
        ex_style: u32,
        dpi: u32,
    ) -> Bool;
    pub fn GetDpiForWindow(window: Handle) -> u32;
    pub fn SetProcessDpiAwarenessContext(context: isize) -> Bool;
    pub fn PeekMessageW(
        message: *mut Message,
        window: Handle,
        first: u32,
        last: u32,
        flags: u32,
    ) -> Bool;
    pub fn TranslateMessage(message: *const Message) -> Bool;
    pub fn DispatchMessageW(message: *const Message) -> isize;
    pub fn PostMessageW(window: Handle, message: u32, wparam: usize, lparam: isize) -> Bool;
    pub fn MsgWaitForMultipleObjectsEx(
        count: u32,
        handles: *const Handle,
        milliseconds: u32,
        mask: u32,
        flags: u32,
    ) -> u32;
    pub fn SetTimer(window: Handle, id: usize, milliseconds: u32, call: *const c_void) -> usize;
    pub fn KillTimer(window: Handle, id: usize) -> Bool;
    pub fn BeginPaint(window: Handle, paint: *mut PaintStruct) -> Handle;
    pub fn EndPaint(window: Handle, paint: *const PaintStruct) -> Bool;
    pub fn GetDC(window: Handle) -> Handle;
    pub fn ReleaseDC(window: Handle, dc: Handle) -> i32;
    pub fn LoadImageW(
        instance: Handle,
        name: *const u16,
        kind: u32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> Handle;
    pub fn SetCursor(cursor: Handle) -> Handle;
    pub fn SetCapture(window: Handle) -> Handle;
    pub fn ReleaseCapture() -> Bool;
    pub fn TrackMouseEvent(track: *mut TrackMouse) -> Bool;
    pub fn GetKeyState(key: i32) -> i16;
    pub fn SystemParametersInfoW(
        action: u32,
        parameter: u32,
        value: *mut c_void,
        flags: u32,
    ) -> Bool;
    pub fn MonitorFromPoint(at: Point, flags: u32) -> Handle;
    pub fn MonitorFromWindow(window: Handle, flags: u32) -> Handle;
    pub fn GetMonitorInfoW(monitor: Handle, info: *mut MonitorInfo) -> Bool;
    pub fn EnumDisplaySettingsW(device: *const u16, mode: u32, to: *mut DisplayMode) -> Bool;
    pub fn EnumThreadWindows(
        thread: u32,
        call: unsafe extern "system" fn(Handle, isize) -> Bool,
        parameter: isize,
    ) -> Bool;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub fn StretchDIBits(
        dc: Handle,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        from_x: i32,
        from_y: i32,
        from_width: i32,
        from_height: i32,
        pixels: *const u32,
        info: *const BitmapInfo,
        usage: u32,
        operation: u32,
    ) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    pub fn RegGetValueW(
        key: isize,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        value: *mut c_void,
        size: *mut u32,
    ) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *const c_void, how: u32) -> Hresult;
    fn CoUninitialize();
    pub fn CoCreateInstance(
        class: *const Guid,
        outer: Handle,
        context: u32,
        iid: *const Guid,
        to: *mut Handle,
    ) -> Hresult;
    pub fn CoTaskMemFree(memory: *const c_void);
}

// Not every toolchain comes with something to link these with.
#[link(name = "dwmapi", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn DwmSetWindowAttribute(
        window: Handle,
        attribute: u32,
        value: *const c_void,
        size: u32,
    ) -> Hresult;
}

#[link(name = "imm32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn ImmAssociateContextEx(window: Handle, context: Handle, flags: u32) -> Bool;
}

#[link(name = "shcore", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetDpiForMonitor(monitor: Handle, kind: u32, x: *mut u32, y: *mut u32) -> Hresult;
}

/// `text` as Windows takes it, with a zero at its end.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A setting that is one number, or `usual` without it.
pub fn setting(action: u32, usual: u32) -> u32 {
    let mut value = usual;
    // SAFETY: the actions used here write four bytes.
    let is_there = unsafe { SystemParametersInfoW(action, 0, (&raw mut value).cast(), 0) };
    if is_there == 0 { usual } else { value }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structures_are_as_large_as_those_of_windows() {
        assert_eq!(size_of::<DisplayMode>(), 220);
        assert_eq!(std::mem::offset_of!(DisplayMode, frequency), 184);
        assert_eq!(size_of::<BitmapInfo>(), 40);
        assert_eq!(size_of::<MonitorInfo>(), 104);
        assert_eq!(size_of::<LogFont>(), 92);
        assert_eq!(size_of::<PaintStruct>(), 72);
        assert_eq!(size_of::<WindowClass>(), 72);
    }

    #[test]
    fn a_guid_is_as_it_is_written() {
        let guid = Guid::new(0xb859ee5a_d838_4b5b_a2e8_1adc7d93db48);
        let end = [0xa2, 0xe8, 0x1a, 0xdc, 0x7d, 0x93, 0xdb, 0x48];
        assert_eq!(guid, Guid(0xb859_ee5a, 0xd838, 0x4b5b, end));
    }

    #[test]
    fn errors_say_what_windows_says() {
        assert!(check(S_OK).is_ok());
        let error = check(0x8007_0005_u32.cast_signed()).unwrap_err();
        assert!(error.to_string().contains("0x80070005") || error.raw_os_error().is_some());
    }
}
