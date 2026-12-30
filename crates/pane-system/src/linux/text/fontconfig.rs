//! The installed fonts. fontconfig keeps what it knows about them in a cache,
//! so no font has to be opened to choose one.
use std::collections::BTreeSet;
use std::ffi::{CStr, c_char, c_int, c_uint};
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
type FcRange = std::ffi::c_void;

#[link(name = "fontconfig")]
unsafe extern "C" {
    fn FcPatternCreate() -> *mut FcPattern;
    fn FcPatternDestroy(pattern: *mut FcPattern);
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
    fn FcPatternGetRange(
        pattern: *const FcPattern,
        name: *const c_char,
        at: c_int,
        range: *mut *const FcRange,
    ) -> c_int;
    fn FcRangeGetDouble(range: *const FcRange, least: *mut f64, most: *mut f64) -> c_int;
    fn FcWeightToOpenTypeDouble(weight: f64) -> f64;
    fn FcFontSetDestroy(fonts: *mut FcFontSet);
}

const FAMILY: &CStr = c"family";
const NAME: &CStr = c"postscriptname";
const WIDTH: &CStr = c"width";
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
    pub family: String,
    pub name: String,
    /// As in OpenType, where 400 is regular.
    pub weight: u16,
    /// The least and the most it can be, if that is up to whoever uses it.
    pub weights: Option<(f32, f32)>,
    /// In percent.
    pub width: u16,
    pub is_italic: bool,
}

/// The faces fontconfig knows, in its order, which is also that of the app. It
/// loads its settings the first time.
pub fn installed() -> Vec<Face> {
    let mut seen = BTreeSet::new();
    let faces = list(&[FAMILY, NAME, FILE, INDEX, WEIGHT, WIDTH, SLANT], None);
    let is_new = |face: &Face| seen.insert((face.file.clone(), face.index));
    faces.into_iter().filter(is_new).collect()
}

/// The file and place in it of those that have `letter`.
pub fn with(letter: char) -> Vec<(PathBuf, u32)> {
    let faces = list(&[FAMILY, FILE, INDEX], Some(letter));
    faces
        .into_iter()
        .map(|face| (face.file, face.index))
        .collect()
}

/// All faces, or those that have `letter`.
fn list(wanted: &[&CStr], letter: Option<char>) -> Vec<Face> {
    // SAFETY: every object is made here, used by this thread only and destroyed
    // once. The names are null-terminated, and the pattern keeps its own hold on
    // the letters. A null configuration means the current one. The set of fonts
    // has `count` of them, and no reference to one leaves this function.
    unsafe {
        let pattern = FcPatternCreate();
        if let Some(letter) = letter {
            let letters = FcCharSetCreate();
            FcCharSetAddChar(letters, letter as c_uint);
            FcPatternAddCharSet(pattern, CHARSET.as_ptr(), letters);
            FcCharSetDestroy(letters);
        }
        let set = FcObjectSetCreate();
        for name in wanted {
            FcObjectSetAdd(set, name.as_ptr());
        }
        let fonts = FcFontList(std::ptr::null_mut(), pattern, set);
        FcObjectSetDestroy(set);
        FcPatternDestroy(pattern);
        if fonts.is_null() {
            return Vec::new();
        }
        let count = (*fonts).count.max(0) as usize;
        let list = if count == 0 {
            &[]
        } else {
            std::slice::from_raw_parts((*fonts).fonts, count)
        };
        let faces = list.iter().filter_map(|font| face(font.cast_const()));
        let faces = faces.collect();
        FcFontSetDestroy(fonts);
        faces
    }
}

/// # Safety
/// `font` is a pattern of fontconfig.
unsafe fn face(font: *const FcPattern) -> Option<Face> {
    // SAFETY: passed on.
    let (file, family, name, numbers, weights) = unsafe {
        let number = |name| integer(font, name);
        (
            string(font, FILE)?,
            string(font, FAMILY)?,
            string(font, NAME).unwrap_or_default(),
            [INDEX, WEIGHT, WIDTH, SLANT].map(number),
            range(font, WEIGHT),
        )
    };
    let file = PathBuf::from(file);
    let kind = file.extension()?.to_str()?.to_ascii_lowercase();
    if !["ttf", "ttc", "otf", "otc"].contains(&kind.as_str()) {
        return None;
    }
    // Variable fonts are listed as a whole and with each named weight. A whole
    // one has a range of weights, so it has none here and counts as regular.
    let [index, weight, width, slant] = numbers;
    let index = index.unwrap_or(0).cast_unsigned();
    let index = match index >> 16 {
        0 | 0x8000 => index & 0xffff,
        _ => return None,
    };
    Some(Face {
        file,
        index,
        family,
        name,
        weight: open_type_weight(weight.unwrap_or(80)),
        weights,
        width: width.unwrap_or(100).clamp(0, 1000) as u16,
        is_italic: slant.unwrap_or(0) != 0,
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

/// # Safety
/// `font` is a pattern of fontconfig.
unsafe fn range(font: *const FcPattern, name: &CStr) -> Option<(f32, f32)> {
    let mut range = std::ptr::null();
    let (mut least, mut most) = (0., 0.);
    // SAFETY: on success (0), `range` belongs to the pattern. The numbers
    // outlive the calls that write them.
    unsafe {
        if FcPatternGetRange(font, name.as_ptr(), 0, &raw mut range) != 0
            || FcRangeGetDouble(range, &raw mut least, &raw mut most) == 0
        {
            return None;
        }
        let weight = |weight| FcWeightToOpenTypeDouble(weight) as f32;
        (least < most).then(|| (weight(least), weight(most)))
    }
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
    use super::{installed, open_type_weight, with};

    #[test]
    fn weights_are_translated() {
        assert_eq!(
            [0, 80, 180, 200].map(open_type_weight),
            [100, 400, 600, 700]
        );
    }

    #[test]
    fn some_font_has_plain_letters() {
        let faces = installed();
        assert!(faces.iter().any(|face| face.file.is_file()), "{faces:?}");
        let with = with('m');
        assert!(!with.is_empty() && with.len() <= faces.len());
    }
}
