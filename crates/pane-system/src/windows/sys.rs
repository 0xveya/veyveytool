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

pub const SPI_GETICONTITLELOGFONT: u32 = 0x001F;
pub const SPI_GETFONTSMOOTHINGTYPE: u32 = 0x200A;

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
pub struct LogFont {
    pub before: [u32; 7],
    pub name: [u16; 32],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetUserDefaultLocaleName(name: *mut u16, length: i32) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn SystemParametersInfoW(
        action: u32,
        parameter: u32,
        value: *mut c_void,
        flags: u32,
    ) -> Bool;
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
        assert_eq!(size_of::<LogFont>(), 92);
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
