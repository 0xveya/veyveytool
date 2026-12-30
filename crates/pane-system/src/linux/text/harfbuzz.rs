//! Puts the glyphs of a word together with the system's HarfBuzz.
//!
//! Every desktop has it, but nothing promises that. So it is only opened once
//! text is needed, and without it letters stand beside each other as wide as
//! they are: fine for most languages, but not for Arabic.
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::ptr::{null, null_mut};

type Object = *mut c_void;

#[repr(C)]
struct Info {
    glyph: u32,
    mask: u32,
    cluster: u32,
    rest: [u32; 2],
}

#[repr(C)]
struct Position {
    x_advance: i32,
    y_advance: i32,
    x_offset: i32,
    y_offset: i32,
    rest: u32,
}

#[repr(C)]
struct Variation {
    tag: u32,
    value: f32,
}

type Destroy = Option<unsafe extern "C" fn(*mut c_void)>;

/// The functions of the library, by its own names without `hb`.
#[derive(Clone, Copy)]
struct Functions {
    blob_create: unsafe extern "C" fn(*const u8, c_uint, c_int, *mut c_void, Destroy) -> Object,
    face_create: unsafe extern "C" fn(Object, c_uint) -> Object,
    font_create: unsafe extern "C" fn(Object) -> Object,
    font_set_variations: unsafe extern "C" fn(Object, *const Variation, c_uint),
    buffer_create: unsafe extern "C" fn() -> Object,
    buffer_clear_contents: unsafe extern "C" fn(Object),
    buffer_add_utf8: unsafe extern "C" fn(Object, *const u8, c_int, c_uint, c_int),
    buffer_set_direction: unsafe extern "C" fn(Object, c_int),
    buffer_guess_segment_properties: unsafe extern "C" fn(Object),
    shape: unsafe extern "C" fn(Object, Object, *const c_void, c_uint),
    buffer_get_glyph_infos: unsafe extern "C" fn(Object, *mut c_uint) -> *const Info,
    buffer_get_glyph_positions: unsafe extern "C" fn(Object, *mut c_uint) -> *const Position,
}

/// A glyph of a word, in the font's own units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shaped {
    pub glyph: u16,
    /// Where its letters start in the word, in bytes.
    pub index: usize,
    pub advance: i32,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy)]
pub struct HarfBuzz {
    functions: Functions,
    buffer: Object,
}

/// A font as HarfBuzz sees it. It is never closed.
#[derive(Clone, Copy)]
pub struct Font(Object);

impl HarfBuzz {
    /// `None` if the system has none.
    pub fn open() -> Option<Self> {
        Self::open_library(c"libharfbuzz.so.0")
    }

    fn open_library(name: &CStr) -> Option<Self> {
        // SAFETY: the name is null-terminated. The library is never closed.
        let library = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if library.is_null() {
            return None;
        }
        /// # Safety
        /// `T` is the type of a function pointer with this name in the library.
        unsafe fn find<T: Copy>(library: *mut c_void, name: &CStr) -> Option<T> {
            const { assert!(size_of::<T>() == size_of::<*mut c_void>()) };
            // SAFETY: the library is open and the name is null-terminated.
            let found = unsafe { libc::dlsym(library, name.as_ptr().cast::<c_char>()) };
            // SAFETY: the caller promises the type, and the size is the same.
            (!found.is_null()).then(|| unsafe { std::mem::transmute_copy(&found) })
        }
        // SAFETY: the types are those of HarfBuzz's headers, which never change.
        let functions = unsafe {
            Functions {
                blob_create: find(library, c"hb_blob_create")?,
                face_create: find(library, c"hb_face_create")?,
                font_create: find(library, c"hb_font_create")?,
                font_set_variations: find(library, c"hb_font_set_variations")?,
                buffer_create: find(library, c"hb_buffer_create")?,
                buffer_clear_contents: find(library, c"hb_buffer_clear_contents")?,
                buffer_add_utf8: find(library, c"hb_buffer_add_utf8")?,
                buffer_set_direction: find(library, c"hb_buffer_set_direction")?,
                buffer_guess_segment_properties: find(
                    library,
                    c"hb_buffer_guess_segment_properties",
                )?,
                shape: find(library, c"hb_shape")?,
                buffer_get_glyph_infos: find(library, c"hb_buffer_get_glyph_infos")?,
                buffer_get_glyph_positions: find(library, c"hb_buffer_get_glyph_positions")?,
            }
        };
        // SAFETY: it takes nothing, and what it returns works even if it failed.
        let buffer = unsafe { (functions.buffer_create)() };
        Some(Self { functions, buffer })
    }

    /// The font at `index` in a file, as heavy as `weight` if it can be.
    pub fn font(&self, data: &'static [u8], index: u32, weight: u16) -> Font {
        const READ_ONLY: c_int = 1;
        let functions = &self.functions;
        let heavy = Variation {
            tag: u32::from_be_bytes(*b"wght"),
            value: f32::from(weight),
        };
        // SAFETY: the data lives until the program ends, as do the objects,
        // which work even if they couldn't be made. `heavy` is copied.
        unsafe {
            let size = data.len() as c_uint;
            let blob = (functions.blob_create)(data.as_ptr(), size, READ_ONLY, null_mut(), None);
            let font = (functions.font_create)((functions.face_create)(blob, index));
            (functions.font_set_variations)(font, &raw const heavy, 1);
            Font(font)
        }
    }

    /// The glyphs of a word from left to right, also if it is read the other
    /// way. Those that aren't in the font are 0.
    pub fn shape(&self, font: Font, word: &str, is_backwards: bool) -> Vec<Shaped> {
        const LEFT_TO_RIGHT: c_int = 4;
        const RIGHT_TO_LEFT: c_int = 5;
        let (functions, buffer) = (&self.functions, self.buffer);
        let direction = if is_backwards {
            RIGHT_TO_LEFT
        } else {
            LEFT_TO_RIGHT
        };
        // SAFETY: buffer and font work, and only this thread uses them. The word
        // is copied. The two lists have `count` parts until the buffer changes.
        unsafe {
            (functions.buffer_clear_contents)(buffer);
            let length = word.len() as c_int;
            (functions.buffer_add_utf8)(buffer, word.as_ptr(), length, 0, length);
            (functions.buffer_set_direction)(buffer, direction);
            (functions.buffer_guess_segment_properties)(buffer);
            (functions.shape)(font.0, buffer, null(), 0);
            let mut count = 0;
            let infos = (functions.buffer_get_glyph_infos)(buffer, &raw mut count);
            let places = (functions.buffer_get_glyph_positions)(buffer, &raw mut count);
            if infos.is_null() || places.is_null() {
                return Vec::new();
            }
            let count = count as usize;
            let infos = std::slice::from_raw_parts(infos, count);
            let places = std::slice::from_raw_parts(places, count);
            let glyphs = infos.iter().zip(places).map(|(info, place)| Shaped {
                glyph: info.glyph as u16,
                index: info.cluster as usize,
                advance: place.x_advance,
                x: place.x_offset,
                y: place.y_offset,
            });
            glyphs.collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::HarfBuzz;

    #[test]
    fn a_missing_library_is_no_error() {
        assert!(HarfBuzz::open_library(c"libno-such-thing.so.7").is_none());
        // CI and every desktop have it.
        assert!(HarfBuzz::open().is_some());
    }
}
