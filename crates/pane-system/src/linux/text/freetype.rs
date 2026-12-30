//! Glyphs of a font as outlines or pictures.
use std::ffi::{c_int, c_long, c_short, c_uchar, c_uint, c_ulong, c_ushort, c_void};
use veyveytool_pane_canvas::Mask;

type Library = *mut c_void;

#[repr(C)]
struct Generic {
    data: *mut c_void,
    finalizer: *mut c_void,
}

/// The public part of `FT_FaceRec`, whose layout never changes.
#[repr(C)]
struct FaceRec {
    count: c_long,
    index: c_long,
    flags: c_long,
    style: c_long,
    glyphs: c_long,
    family_name: *mut c_void,
    style_name: *mut c_void,
    size_count: c_int,
    sizes: *mut BitmapSize,
    charmap_count: c_int,
    charmaps: *mut c_void,
    generic: Generic,
    bounds: [c_long; 4],
    units: c_ushort,
    ascender: c_short,
    descender: c_short,
    height: c_short,
    widest: c_short,
    highest: c_short,
    underline: c_short,
    underline_width: c_short,
    glyph: *mut GlyphSlot,
}

#[repr(C)]
struct BitmapSize {
    height: c_short,
    width: c_short,
    size: c_long,
    x: c_long,
    y: c_long,
}

#[repr(C)]
struct Bitmap {
    rows: c_uint,
    width: c_uint,
    pitch: c_int,
    buffer: *mut c_uchar,
    grays: c_ushort,
    mode: c_uchar,
    palette_mode: c_uchar,
    palette: *mut c_void,
}

#[repr(C)]
struct Outline {
    contours: c_short,
    points: c_short,
    rest: [*mut c_void; 3],
    flags: c_int,
}

/// The public part of `FT_GlyphSlotRec`.
#[repr(C)]
struct GlyphSlot {
    library: Library,
    face: *mut c_void,
    next: *mut c_void,
    index: c_uint,
    generic: Generic,
    metrics: [c_long; 8],
    linear: [c_long; 2],
    advance: Vector,
    format: c_uint,
    bitmap: Bitmap,
    left: c_int,
    top: c_int,
    outline: Outline,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Vector {
    x: c_long,
    y: c_long,
}

type To = unsafe extern "C" fn(*const Vector, *mut c_void) -> c_int;
type ConicTo = unsafe extern "C" fn(*const Vector, *const Vector, *mut c_void) -> c_int;
type CubicTo =
    unsafe extern "C" fn(*const Vector, *const Vector, *const Vector, *mut c_void) -> c_int;

#[repr(C)]
struct OutlineFuncs {
    move_to: To,
    line_to: To,
    conic_to: ConicTo,
    cubic_to: CubicTo,
    shift: c_int,
    delta: c_long,
}

#[link(name = "freetype")]
unsafe extern "C" {
    fn FT_Init_FreeType(library: *mut Library) -> c_int;
    fn FT_New_Memory_Face(
        library: Library,
        data: *const u8,
        size: c_long,
        index: c_long,
        face: *mut *mut FaceRec,
    ) -> c_int;
    fn FT_Get_Char_Index(face: *mut FaceRec, letter: c_ulong) -> c_uint;
    fn FT_Set_Char_Size(
        face: *mut FaceRec,
        width: c_long,
        height: c_long,
        x_dpi: c_uint,
        y_dpi: c_uint,
    ) -> c_int;
    fn FT_Get_Sfnt_Table(face: *mut FaceRec, table: c_uint) -> *const c_void;
    fn FT_Get_Kerning(
        face: *mut FaceRec,
        left: c_uint,
        right: c_uint,
        mode: c_uint,
        kerning: *mut Vector,
    ) -> c_int;
    fn FT_Select_Size(face: *mut FaceRec, index: c_int) -> c_int;
    fn FT_Load_Glyph(face: *mut FaceRec, glyph: c_uint, flags: c_int) -> c_int;
    fn FT_Outline_Decompose(
        outline: *mut Outline,
        funcs: *const OutlineFuncs,
        user: *mut c_void,
    ) -> c_int;
}

/// The start of the table `head`.
#[repr(C)]
struct Head {
    before: [c_long; 4],
    flags: c_ushort,
    units: c_ushort,
}

/// The start of the table `hhea`.
#[repr(C)]
struct Lines {
    version: c_long,
    ascender: c_short,
    descender: c_short,
}

/// Lengths of FreeType are in this much of a pixel.
const PART: f32 = 64.;

const HAS_COLOR: c_long = 1 << 14;
const IS_SCALABLE: c_long = 1;

pub struct FreeType(Library);

impl FreeType {
    pub fn new() -> Self {
        let mut library = std::ptr::null_mut();
        // SAFETY: `library` outlives the call, and stays null if it fails.
        unsafe { FT_Init_FreeType(&raw mut library) };
        Self(library)
    }

    pub fn open(&self, data: &'static [u8], index: u32) -> Option<Face> {
        if self.0.is_null() {
            return None;
        }
        let mut face = std::ptr::null_mut();
        let (start, size) = (data.as_ptr(), data.len() as c_long);
        // SAFETY: the library works, and the data is never freed, as FreeType
        // asks for it to outlive the face.
        let failed =
            unsafe { FT_New_Memory_Face(self.0, start, size, c_long::from(index), &raw mut face) };
        (failed == 0 && !face.is_null()).then_some(Face(face))
    }
}

/// How far letters of a font go up and down, in its own units.
#[derive(Clone, Copy, Debug)]
pub struct Metrics {
    pub units: f32,
    pub ascent: f32,
    /// Mostly above 0, though it goes down.
    pub descent: f32,
}

type Outlined = Vec<((f32, f32), (f32, f32))>;

/// An open font, which is never closed.
pub struct Face(*mut FaceRec);

impl Face {
    pub fn has(&self, letter: char) -> bool {
        self.glyph(letter) != 0
    }

    pub fn glyph(&self, letter: char) -> u16 {
        // SAFETY: the face stays open.
        unsafe { FT_Get_Char_Index(self.0, letter as c_ulong) as u16 }
    }

    pub fn metrics(&self) -> Metrics {
        // SAFETY: the face stays open, and only `load` changes parts of it.
        let face = unsafe { &*self.0 };
        let (mut units, mut ascent, mut descent) = (face.units, face.ascender, face.descender);
        if units == 0 {
            // Fonts that only have pictures say it in their tables alone.
            const HEAD: c_uint = 0;
            const HHEA: c_uint = 2;
            // SAFETY: the tables are null or have the layout of FreeType's
            // headers, with whole parts before the ones read here, and stay as
            // long as the face.
            unsafe {
                let head = FT_Get_Sfnt_Table(self.0, HEAD).cast::<Head>();
                let lines = FT_Get_Sfnt_Table(self.0, HHEA).cast::<Lines>();
                if let (Some(head), Some(lines)) = (head.as_ref(), lines.as_ref()) {
                    units = head.units;
                    (ascent, descent) = (lines.ascender, lines.descender);
                }
            }
        }
        Metrics {
            units: f32::from(units.max(1)),
            ascent: f32::from(ascent),
            descent: -f32::from(descent),
        }
    }

    /// How wide a glyph is and how much closer it is to the one before, in the
    /// font's own units.
    pub fn advance(&self, before: u16, glyph: u16) -> (i32, i32) {
        const NO_SCALE: c_int = 1;
        const UNSCALED: c_uint = 2;
        let mut closer = Vector { x: 0, y: 0 };
        let (before, glyph) = (c_uint::from(before), c_uint::from(glyph));
        // SAFETY: the face stays open, and its glyph until the next is loaded.
        unsafe {
            if FT_Load_Glyph(self.0, glyph, NO_SCALE) != 0 {
                return (0, 0);
            }
            FT_Get_Kerning(self.0, before, glyph, UNSCALED, &raw mut closer);
            ((*(*self.0).glyph).metrics[4] as i32, closer.x as i32)
        }
    }

    /// The outline of a glyph as straight lines, with y going down. It is fitted
    /// to the rows of pixels by the font's own rules or else by FreeType's, for
    /// pixels with three parts beside each other.
    pub fn outline(&self, glyph: u16, size: f32) -> Outlined {
        const FLAGS: c_int = NO_BITMAP | FOR_LCD;
        const NO_BITMAP: c_int = 1 << 3;
        const FOR_LCD: c_int = 3 << 16;
        const IS_OUTLINE: c_uint = u32::from_be_bytes(*b"outl");
        const FUNCS: OutlineFuncs = OutlineFuncs {
            move_to,
            line_to,
            conic_to,
            cubic_to,
            shift: 0,
            delta: 0,
        };
        let mut pen = Pen::default();
        // SAFETY: the face stays open. Its glyph is there once loaded and stays
        // until the next one is. The functions get `pen` back, which nothing
        // else uses meanwhile.
        unsafe {
            FT_Set_Char_Size(self.0, 0, (size * PART) as c_long, 72, 72);
            if FT_Load_Glyph(self.0, c_uint::from(glyph), FLAGS) != 0 {
                return Vec::new();
            }
            let slot = (*self.0).glyph;
            if (*slot).format == IS_OUTLINE {
                let user = (&raw mut pen).cast();
                FT_Outline_Decompose(&raw mut (*slot).outline, &FUNCS, user);
            }
        }
        pen.close();
        pen.lines
    }

    /// The picture of a glyph with its own colors, like most emoji.
    pub fn picture(&self, glyph: u16, size: f32) -> Option<Mask> {
        const COLOR: c_int = 1 << 20;
        const BGRA: c_uchar = 7;
        // SAFETY: the face stays open, and its glyph until the next is loaded.
        // The bitmap has `rows` lines of `pitch` bytes.
        let (pixels, width, height, left, top, large) = unsafe {
            let face = &*self.0;
            if face.flags & HAS_COLOR == 0 || face.flags & IS_SCALABLE != 0 {
                return None;
            }
            let sizes = std::slice::from_raw_parts(face.sizes, face.size_count.max(0) as usize);
            let (index, best) = sizes.iter().enumerate().max_by_key(|(_, size)| size.y)?;
            let large = best.y as f32 / PART;
            FT_Select_Size(self.0, index as c_int);
            if FT_Load_Glyph(self.0, c_uint::from(glyph), COLOR) != 0 {
                return None;
            }
            let slot = &*face.glyph;
            let bitmap = &slot.bitmap;
            let (width, height) = (bitmap.width as usize, bitmap.rows as usize);
            if bitmap.mode != BGRA || width == 0 || bitmap.pitch as usize != width * 4 {
                return None;
            }
            let bytes = std::slice::from_raw_parts(bitmap.buffer, width * height * 4);
            let pixels = bytes.as_chunks::<4>().0.to_vec();
            (pixels, width, height, slot.left, slot.top, large)
        };
        Some(smaller(&pixels, (width, height), (left, top), size / large))
    }
}

/// Resizes a picture as GPUI does, whole pixels cut off. The pixels are blue,
/// green, red and alpha, which is multiplied in.
fn smaller(
    pixels: &[[u8; 4]],
    (width, height): (usize, usize),
    (left, top): (c_int, c_int),
    by: f32,
) -> Mask {
    let new = |length: usize| ((length as f32 * by) as usize).max(1);
    let (columns, rows) = (new(width), new(height));
    let pixels: Vec<_> = pixels.iter().map(|pixel| pixel.map(f32::from)).collect();
    let pixels = resample(&resample(&pixels, width, columns), height, rows);
    let colors = pixels.into_iter().map(|[b, g, r, a]| {
        let [r, g, b] = [r, g, b].map(|part| (part * 255. / a.max(1.)) as u8);
        [r, g, b, a as u8]
    });
    Mask {
        left: (left as f32 * by) as i32,
        top: -((top as f32 * by) as i32),
        width: columns,
        covered: Vec::new(),
        colors: colors.collect(),
    }
}

/// Gives every line of `width` pixels the new width. Lines come out as columns,
/// so that a second time does the same for those.
fn resample(pixels: &[[f32; 4]], width: usize, new_width: usize) -> Vec<[f32; 4]> {
    let ratio = width as f32 / new_width as f32;
    let reach = ratio.max(1.);
    let mut out = Vec::with_capacity(new_width * pixels.len() / width);
    for column in 0..new_width {
        let middle = (column as f32 + 0.5) * ratio;
        let first = (middle - 2. * reach).floor() as usize;
        let last = ((middle + 2. * reach).ceil() as usize).min(width);
        let weights = (first..last).map(|x| mitchell((x as f32 + 0.5 - middle) / reach));
        let weights: Vec<f32> = weights.collect();
        let all: f32 = weights.iter().sum();
        for line in pixels.chunks_exact(width) {
            let mut sums = [0.; 4];
            for (pixel, weight) in line[first..].iter().zip(&weights) {
                for (sum, part) in sums.iter_mut().zip(pixel) {
                    *sum += part * weight;
                }
            }
            out.push(sums.map(|sum| sum / all));
        }
    }
    out
}

/// The filter of Mitchell and Netravali, but never below 0 as in GPUI.
fn mitchell(x: f32) -> f32 {
    let x = x.abs();
    if x < 1. {
        (16. + x * x * (21. * x - 36.)) / 18.
    } else if x < 2. {
        ((32. + x * (-60. + x * (36. - 7. * x))) / 18.).abs()
    } else {
        0.
    }
}

/// Follows an outline and keeps the lines.
#[derive(Default)]
struct Pen {
    start: (f32, f32),
    at: (f32, f32),
    lines: Outlined,
}

impl Pen {
    fn line(&mut self, to: (f32, f32)) {
        self.lines.push((self.at, to));
        self.at = to;
    }

    fn close(&mut self) {
        if self.at != self.start {
            self.line(self.start);
        }
    }

    /// A curve in short lines, along what `at` says for 0 to 1.
    fn curve(&mut self, at: impl Fn(f32) -> (f32, f32)) {
        const LINES: usize = 8;
        for step in 1..=LINES {
            self.line(at(step as f32 / LINES as f32));
        }
    }
}

/// # Safety
/// `at` points to a vector and `user` to the pen, and nothing else uses either.
unsafe fn taken<'a>(at: *const Vector, user: *mut c_void) -> ((f32, f32), &'a mut Pen) {
    // SAFETY: the caller promises it.
    let (at, pen) = unsafe { (*at, &mut *user.cast::<Pen>()) };
    ((at.x as f32 / PART, -at.y as f32 / PART), pen)
}

unsafe extern "C" fn move_to(to: *const Vector, user: *mut c_void) -> c_int {
    // SAFETY: FreeType passes what `outline` gave it.
    let (to, pen) = unsafe { taken(to, user) };
    pen.close();
    (pen.start, pen.at) = (to, to);
    0
}

unsafe extern "C" fn line_to(to: *const Vector, user: *mut c_void) -> c_int {
    // SAFETY: FreeType passes what `outline` gave it.
    let (to, pen) = unsafe { taken(to, user) };
    pen.line(to);
    0
}

unsafe extern "C" fn conic_to(
    control: *const Vector,
    to: *const Vector,
    user: *mut c_void,
) -> c_int {
    // SAFETY: FreeType passes what `outline` gave it.
    let b = unsafe { taken(control, user).0 };
    // SAFETY: the same, and the pen of the line above is gone.
    let (c, pen) = unsafe { taken(to, user) };
    let a = pen.at;
    pen.curve(|at| {
        let rest = 1. - at;
        let part = |a: f32, b: f32, c: f32| a * rest * rest + 2. * b * rest * at + c * at * at;
        (part(a.0, b.0, c.0), part(a.1, b.1, c.1))
    });
    0
}

unsafe extern "C" fn cubic_to(
    first: *const Vector,
    second: *const Vector,
    to: *const Vector,
    user: *mut c_void,
) -> c_int {
    // SAFETY: FreeType passes what `outline` gave it.
    let (b, c) = unsafe { (taken(first, user).0, taken(second, user).0) };
    // SAFETY: the same, and the pens of the line above are gone.
    let (d, pen) = unsafe { taken(to, user) };
    let a = pen.at;
    pen.curve(|at| {
        let rest = 1. - at;
        let part = |a: f32, b: f32, c: f32, d: f32| {
            (a * rest + 3. * b * at) * rest * rest + (3. * c * rest + d * at) * at * at
        };
        (part(a.0, b.0, c.0, d.0), part(a.1, b.1, c.1, d.1))
    });
    0
}

#[cfg(test)]
mod tests {
    use super::smaller;

    #[test]
    fn pictures_get_smaller_without_changing_color() {
        let (width, height) = (136, 128);
        // The right half is gone, the rest half see-through red.
        let pixels: Vec<_> = (0..width * height)
            .map(|i| {
                if i % width < 68 {
                    [0, 0, 100, 128]
                } else {
                    [0; 4]
                }
            })
            .collect();
        let mask = smaller(&pixels, (width, height), (0, 101), 14. / 109.);
        assert_eq!((mask.width, mask.colors.len()), (17, 17 * 16));
        assert_eq!((mask.left, mask.top), (0, -12));
        for line in mask.colors.as_chunks::<17>().0 {
            assert_eq!(line[0], [199, 0, 0, 128]);
            assert_eq!(line[16][3], 0);
            assert!(line.is_sorted_by_key(|color| std::cmp::Reverse(color[3])));
        }
    }
}
