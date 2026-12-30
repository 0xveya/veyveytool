//! The installed fonts. fontconfig keeps what it knows about them in a cache,
//! so no font has to be opened to choose one.
use std::ffi::{CStr, CString, c_char, c_int, c_uint};
use std::path::PathBuf;

#[repr(C)]
struct FcFontSet {
    count: c_int,
    _room: c_int,
    fonts: *mut *mut FcPattern,
}

type FcPattern = std::ffi::c_void;
type FcObjectSet = std::ffi::c_void;
type FcCharSet = std::ffi::c_void;

#[link(name = "fontconfig")]
unsafe extern "C" {
    fn FcPatternCreate() -> *mut FcPattern;
    fn FcPatternDestroy(pattern: *mut FcPattern);
    fn FcPatternAddString(pattern: *mut FcPattern, name: *const c_char, text: *const u8) -> c_int;
    fn FcPatternAddCharSet(
        pattern: *mut FcPattern,
        name: *const c_char,
        letters: *const FcCharSet,
    ) -> c_int;
    fn FcPatternGetString(
        pattern: *const FcPattern,
        name: *const c_char,
        at: c_int,
        text: *mut *mut u8,
    ) -> c_int;
    fn FcPatternGetInteger(
        pattern: *const FcPattern,
        name: *const c_char,
        at: c_int,
        number: *mut c_int,
    ) -> c_int;
    fn FcCharSetCreate() -> *mut FcCharSet;
    fn FcCharSetAddChar(letters: *mut FcCharSet, letter: c_uint) -> c_int;
    fn FcCharSetDestroy(letters: *mut FcCharSet);
    fn FcObjectSetCreate() -> *mut FcObjectSet;
    fn FcObjectSetAdd(set: *mut FcObjectSet, name: *const c_char) -> c_int;
    fn FcObjectSetDestroy(set: *mut FcObjectSet);
    fn FcFontList(
        config: *mut std::ffi::c_void,
        pattern: *mut FcPattern,
        wanted: *mut FcObjectSet,
    ) -> *mut FcFontSet;
    fn FcFontSort(
        config: *mut std::ffi::c_void,
        pattern: *mut FcPattern,
        trim: c_int,
        letters: *mut *mut FcCharSet,
        result: *mut c_int,
    ) -> *mut FcFontSet;
    fn FcConfigSubstitute(
        config: *mut std::ffi::c_void,
        pattern: *mut FcPattern,
        kind: c_int,
    ) -> c_int;
    fn FcDefaultSubstitute(pattern: *mut FcPattern);
    fn FcFontSetDestroy(fonts: *mut FcFontSet);
}

const FAMILY: &CStr = c"family";
const FILE: &CStr = c"file";
const INDEX: &CStr = c"index";
const WEIGHT: &CStr = c"weight";
const SLANT: &CStr = c"slant";
const CHARSET: &CStr = c"charset";

/// A font in a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub file: PathBuf,
    /// Which one of the file.
    pub index: u32,
    /// As in OpenType, where 400 is regular.
    pub weight: u16,
    pub is_italic: bool,
}

/// Asks fontconfig, which loads its settings the first time.
pub struct Installed;

impl Installed {
    pub fn new() -> Self {
        Self
    }

    /// The faces of a family, none of them if it isn't installed.
    pub fn family(&self, name: &str) -> Vec<Face> {
        let text = CString::new(name).unwrap_or_default();
        let wanted = [FAMILY, FILE, INDEX, WEIGHT, SLANT];
        // SAFETY: every object is made here, used by this thread only and
        // destroyed once. The strings are null-terminated and copied. A null
        // configuration means the current one.
        unsafe {
            let pattern = FcPatternCreate();
            FcPatternAddString(pattern, FAMILY.as_ptr(), text.as_ptr().cast());
            let set = FcObjectSetCreate();
            for name in wanted {
                FcObjectSetAdd(set, name.as_ptr());
            }
            let fonts = FcFontList(std::ptr::null_mut(), pattern, set);
            // Any of its names matched, also one in another case.
            let faces = faces(fonts, |font| string(font, FAMILY).as_deref() == Some(name));
            FcObjectSetDestroy(set);
            FcPatternDestroy(pattern);
            faces
        }
    }

    /// Fonts that may have `letter`, the most fitting first.
    pub fn with(&self, letter: char) -> Vec<Face> {
        const FOR_FONTS: c_int = 0;
        // SAFETY: as above. The pattern keeps its own hold on the letters.
        unsafe {
            let letters = FcCharSetCreate();
            FcCharSetAddChar(letters, letter as c_uint);
            let pattern = FcPatternCreate();
            FcPatternAddString(pattern, FAMILY.as_ptr(), c"sans-serif".as_ptr().cast());
            FcPatternAddCharSet(pattern, CHARSET.as_ptr(), letters);
            FcConfigSubstitute(std::ptr::null_mut(), pattern, FOR_FONTS);
            FcDefaultSubstitute(pattern);
            let mut result = 0;
            let trim = 1;
            let none = std::ptr::null_mut();
            let fonts = FcFontSort(none, pattern, trim, std::ptr::null_mut(), &raw mut result);
            let faces = faces(fonts, |_| true);
            FcPatternDestroy(pattern);
            FcCharSetDestroy(letters);
            faces
        }
    }
}

/// Those of the fonts that `is_wanted`, and destroys the set.
///
/// # Safety
/// `fonts` is null or a set nobody else uses.
unsafe fn faces(fonts: *mut FcFontSet, is_wanted: impl Fn(*const FcPattern) -> bool) -> Vec<Face> {
    if fonts.is_null() {
        return Vec::new();
    }
    // SAFETY: the set has `count` fonts, and no reference to one leaves this
    // function.
    unsafe {
        let count = (*fonts).count.max(0) as usize;
        let list = if count == 0 {
            &[]
        } else {
            std::slice::from_raw_parts((*fonts).fonts, count)
        };
        let list = list.iter().map(|font| font.cast_const());
        let faces = list.filter(|font| is_wanted(*font));
        let faces = faces.filter_map(|font| face(font)).collect();
        FcFontSetDestroy(fonts);
        faces
    }
}

/// # Safety
/// `font` is a pattern of fontconfig.
unsafe fn face(font: *const FcPattern) -> Option<Face> {
    // SAFETY: passed on.
    let (file, number) = unsafe {
        let number = |name| integer(font, name);
        (
            string(font, FILE)?,
            [number(INDEX), number(WEIGHT), number(SLANT)],
        )
    };
    let file = PathBuf::from(file);
    let kind = file.extension()?.to_str()?.to_ascii_lowercase();
    if !["ttf", "ttc", "otf", "otc"].contains(&kind.as_str()) {
        return None;
    }
    let index = number[0].unwrap_or(0).cast_unsigned();
    // Variable fonts are listed as a whole and with each named weight. A whole
    // one has a range of weights, so it has none here and counts as regular.
    let index = match index >> 16 {
        0 | 0x8000 => index & 0xffff,
        _ => return None,
    };
    Some(Face {
        file,
        index,
        weight: open_type_weight(number[1].unwrap_or(80)),
        is_italic: number[2].unwrap_or(0) != 0,
    })
}

/// # Safety
/// `font` is a pattern of fontconfig.
unsafe fn string(font: *const FcPattern, name: &CStr) -> Option<String> {
    let mut text = std::ptr::null_mut();
    // SAFETY: on success (0), `text` is null-terminated and belongs to the
    // pattern, which outlives the copy made of it.
    unsafe {
        let found = FcPatternGetString(font, name.as_ptr(), 0, &raw mut text) == 0;
        found.then(|| CStr::from_ptr(text.cast()).to_string_lossy().into_owned())
    }
}

/// # Safety
/// `font` is a pattern of fontconfig.
unsafe fn integer(font: *const FcPattern, name: &CStr) -> Option<c_int> {
    let mut number = 0;
    // SAFETY: `number` outlives the call, which writes it on success (0).
    let found = unsafe { FcPatternGetInteger(font, name.as_ptr(), 0, &raw mut number) } == 0;
    found.then_some(number)
}

/// fontconfig's weights go from 0 to 215 with regular at 80.
fn open_type_weight(weight: c_int) -> u16 {
    const WEIGHTS: [(c_int, u16); 12] = [
        (0, 100),
        (40, 200),
        (50, 300),
        (55, 350),
        (75, 380),
        (80, 400),
        (100, 500),
        (180, 600),
        (200, 700),
        (205, 800),
        (210, 900),
        (215, 1000),
    ];
    let nearest = WEIGHTS
        .iter()
        .min_by_key(|(known, _)| known.abs_diff(weight));
    nearest.map_or(400, |(_, weight)| *weight)
}

#[cfg(test)]
mod tests {
    use super::{Installed, open_type_weight};

    #[test]
    fn weights_are_translated() {
        assert_eq!(
            [0, 80, 180, 200].map(open_type_weight),
            [100, 400, 600, 700]
        );
    }

    #[test]
    fn some_font_has_plain_letters() {
        assert!(Installed::new().family("No Such Font").is_empty());
        let faces = Installed::new().with('m');
        assert!(faces.iter().any(|face| face.file.is_file()), "{faces:?}");
    }
}
