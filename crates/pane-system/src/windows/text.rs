//! Letters from DirectWrite, set up the way GPUI does it.
use super::sys::{self, Bool, ComPtr, Guid, Handle, Hresult, Rect, S_OK, Unknown, Unused};
use crate::{Glyph, Letters, Line};
use anyhow::{Context as _, Result, ensure};
use std::io;
use std::ptr;
use veyveytool_pane_canvas::Mask;

/// Taken in this order if the system's own isn't there.
const FAMILIES: [&str; 2] = ["Segoe UI", "Arial"];

const IID_FACTORY4: Guid = Guid::new(0x4b0b5bd3_0797_4549_8ac5_fe915cc53856);
const IID_FONT_FACE3: Guid = Guid::new(0xd37d7598_09be_4222_a236_2081341cc1f2);
const IID_RENDERING_PARAMS1: Guid = Guid::new(0x94413cf4_a6fc_4248_8b50_6674348fcad3);

const MEASURING_NATURAL: u32 = 0;
/// With a color and a shape for each layer, which is how Windows draws emoji.
const FORMAT_LAYERS: u32 = 4;
const FORMAT_TRUETYPE: u32 = 1;

#[link(name = "dwrite", kind = "raw-dylib")]
unsafe extern "system" {
    fn DWriteCreateFactory(kind: u32, iid: *const Guid, to: *mut Handle) -> Hresult;
}

/// `IDWriteFactory4`, after which there is nothing of use here.
#[repr(C)]
struct Factory {
    unknown: Unknown,
    get_system_fonts: unsafe extern "system" fn(Handle, *mut Handle, Bool) -> Hresult,
    _files: [Unused; 6],
    create_rendering_params: unsafe extern "system" fn(Handle, *mut Handle) -> Hresult,
    create_monitor_rendering_params:
        unsafe extern "system" fn(Handle, Handle, *mut Handle) -> Hresult,
    _loaders: [Unused; 3],
    create_text_format: unsafe extern "system" fn(
        Handle,
        *const u16,
        Handle,
        i32,
        u32,
        u32,
        f32,
        *const u16,
        *mut Handle,
    ) -> Hresult,
    create_typography: unsafe extern "system" fn(Handle, *mut Handle) -> Hresult,
    _get_gdi_interop: Unused,
    create_text_layout: unsafe extern "system" fn(
        Handle,
        *const u16,
        u32,
        Handle,
        f32,
        f32,
        *mut Handle,
    ) -> Hresult,
    _rest: [Unused; 5],
    _factory1: [Unused; 2],
    _factory2: [Unused; 5],
    create_glyph_run_analysis: unsafe extern "system" fn(
        Handle,
        *const Run,
        *const Matrix,
        u32,
        u32,
        u32,
        u32,
        f32,
        f32,
        *mut Handle,
    ) -> Hresult,
    _factory3: [Unused; 8],
    translate_color_glyph_run: unsafe extern "system" fn(
        Handle,
        At,
        *const Run,
        *const RunText,
        u32,
        u32,
        *const Matrix,
        u32,
        *mut Handle,
    ) -> Hresult,
}

#[repr(C)]
struct Collection {
    unknown: Unknown,
    get_font_family_count: unsafe extern "system" fn(Handle) -> u32,
    _get_font_family: Unused,
    find_family_name: unsafe extern "system" fn(Handle, *const u16, *mut u32, *mut Bool) -> Hresult,
}

#[repr(C)]
struct Typography {
    unknown: Unknown,
    add_font_feature: unsafe extern "system" fn(Handle, Feature) -> Hresult,
}

#[repr(C)]
struct Layout {
    unknown: Unknown,
    _format: [Unused; 25],
    _setters: [Unused; 12],
    set_typography: unsafe extern "system" fn(Handle, Handle, Range) -> Hresult,
    _getters: [Unused; 17],
    draw: unsafe extern "system" fn(Handle, Handle, Handle, f32, f32) -> Hresult,
    get_line_metrics: unsafe extern "system" fn(Handle, *mut LineMetrics, u32, *mut u32) -> Hresult,
}

/// `IDWriteFontFace3`.
#[repr(C)]
struct Face {
    unknown: Unknown,
    _face: [Unused; 15],
    _face1: [Unused; 12],
    is_color_font: unsafe extern "system" fn(Handle) -> Bool,
    _face2: [Unused; 4],
    _face3: [Unused; 9],
    get_recommended_rendering_mode: unsafe extern "system" fn(
        Handle,
        f32,
        f32,
        f32,
        *const Matrix,
        Bool,
        u32,
        u32,
        Handle,
        *mut u32,
        *mut u32,
    ) -> Hresult,
}

#[repr(C)]
struct Analysis {
    unknown: Unknown,
    get_alpha_texture_bounds: unsafe extern "system" fn(Handle, u32, *mut Rect) -> Hresult,
    create_alpha_texture:
        unsafe extern "system" fn(Handle, u32, *const Rect, *mut u8, u32) -> Hresult,
}

/// `IDWriteRenderingParams1`, of which others have all but the last method.
#[repr(C)]
struct RenderingParams {
    unknown: Unknown,
    _numbers: [Unused; 3],
    get_pixel_geometry: unsafe extern "system" fn(Handle) -> u32,
    _get_rendering_mode: Unused,
    get_grayscale_enhanced_contrast: unsafe extern "system" fn(Handle) -> f32,
}

#[repr(C)]
struct ColorRuns {
    unknown: Unknown,
    move_next: unsafe extern "system" fn(Handle, *mut Bool) -> Hresult,
    _get_current_run: Unused,
    get_current_run1: unsafe extern "system" fn(Handle, *mut *const ColorRun) -> Hresult,
}

/// `IDWriteTextRenderer`, which gets the glyphs of a [`Layout`].
#[repr(C)]
struct Renderer {
    unknown: Unknown,
    is_pixel_snapping_disabled: unsafe extern "system" fn(Handle, Handle, *mut Bool) -> Hresult,
    get_current_transform: unsafe extern "system" fn(Handle, Handle, *mut Matrix) -> Hresult,
    get_pixels_per_dip: unsafe extern "system" fn(Handle, Handle, *mut f32) -> Hresult,
    draw_glyph_run: unsafe extern "system" fn(
        Handle,
        Handle,
        f32,
        f32,
        u32,
        *const Run,
        *const RunText,
        Handle,
    ) -> Hresult,
    /// Of lines under and through text, which there are none of.
    draw_line: [unsafe extern "system" fn(Handle, Handle, f32, f32, Handle, Handle) -> Hresult; 2],
    draw_inline_object:
        unsafe extern "system" fn(Handle, Handle, f32, f32, Handle, Bool, Bool, Handle) -> Hresult,
}

#[repr(C)]
struct Matrix([f32; 6]);

#[repr(C)]
struct At {
    x: f32,
    y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Offset {
    /// The way the text is read.
    along: f32,
    up: f32,
}

#[repr(C)]
struct Run {
    face: Handle,
    size: f32,
    count: u32,
    glyphs: *const u16,
    advances: *const f32,
    offsets: *const Offset,
    is_sideways: Bool,
    /// Odd if it is read from right to left.
    bidi_level: u32,
}

#[repr(C)]
struct RunText {
    locale: *const u16,
    text: *const u16,
    length: u32,
    /// The first glyph of each part of the text.
    clusters: *const u16,
    start: u32,
}

#[repr(C)]
struct ColorRun {
    run: Run,
    text: *const RunText,
    x: f32,
    y: f32,
    color: [f32; 4],
    palette_index: u16,
    format: u32,
    measuring_mode: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct LineMetrics {
    length: u32,
    spaces: u32,
    newline: u32,
    height: f32,
    baseline: f32,
    is_trimmed: Bool,
}

#[repr(C)]
struct Range {
    start: u32,
    length: u32,
}

#[repr(C)]
struct Feature {
    name: [u8; 4],
    value: u32,
}

pub struct Fonts(Option<DirectWrite>);

impl Letters for Fonts {
    fn new() -> Self {
        // Opening the window says why if there is none.
        Self(DirectWrite::new().ok())
    }

    fn shape(&mut self, text: &str, size: f32, weight: f32) -> Line {
        let line = self.0.as_mut().filter(|_| !text.is_empty());
        line.and_then(|fonts| fonts.shape(text, size, weight).ok())
            .unwrap_or_default()
    }

    fn mask(&mut self, font: u16, glyph: u16, size: f32, right: f32) -> Mask {
        let fonts = self.0.as_ref();
        fonts
            .and_then(|fonts| fonts.mask(font, glyph, size, right).ok())
            .unwrap_or_default()
    }
}

/// Says what is wrong if there is nothing to write with.
pub fn check() -> Result<()> {
    let factory = factory().context("Can't start DirectWrite, which draws text")?;
    let fonts = system_fonts(&factory).context("Can't read the fonts of Windows")?;
    // SAFETY: `fonts` is alive.
    let count = unsafe { (fonts.get_font_family_count)(fonts.this()) };
    ensure!(count > 0, "Windows has no fonts to write with");
    Ok(())
}

/// Whether the parts of a pixel of `monitor` go from blue to red.
pub fn is_bgr(monitor: Handle) -> bool {
    const BGR: u32 = 2;
    let Ok(factory) = factory() else {
        return false;
    };
    // SAFETY: `factory` is alive, and makes the interface that is expected. The
    // method that others don't have isn't called.
    let params = unsafe {
        ComPtr::<RenderingParams>::made(|to| {
            (factory.create_monitor_rendering_params)(factory.this(), monitor, to)
        })
    };
    // SAFETY: `params` is alive.
    params.is_ok_and(|params| unsafe { (params.get_pixel_geometry)(params.this()) } == BGR)
}

fn factory() -> io::Result<ComPtr<Factory>> {
    const SHARED: u32 = 0;
    // SAFETY: the interface is the one of the methods.
    unsafe { ComPtr::made(|to| DWriteCreateFactory(SHARED, &IID_FACTORY4, to)) }
}

fn system_fonts(factory: &ComPtr<Factory>) -> io::Result<ComPtr<Collection>> {
    // SAFETY: `factory` is alive, and makes the interface that is expected.
    unsafe { ComPtr::made(|to| (factory.get_system_fonts)(factory.this(), to, 0)) }
}

/// The font of Windows itself, or another one that is there. If there is none
/// of these, DirectWrite takes one for each letter.
fn family(fonts: &ComPtr<Collection>) -> Vec<u16> {
    let mut font = sys::LogFont {
        before: [0; 7],
        name: [0; 32],
    };
    let size = size_of_val(&font) as u32;
    // SAFETY: `font` is as large as this says.
    unsafe {
        sys::SystemParametersInfoW(
            sys::SPI_GETICONTITLELOGFONT,
            size,
            (&raw mut font).cast(),
            0,
        );
    }
    let end = font.name.iter().position(|unit| *unit == 0);
    let mut own = font.name[..end.unwrap_or(31)].to_vec();
    own.push(0);
    let is_there = |name: &Vec<u16>| {
        let (mut index, mut is_there) = (0, 0);
        // SAFETY: `fonts` is alive, and `name` ends with a zero.
        unsafe { (fonts.find_family_name)(fonts.this(), name.as_ptr(), &mut index, &mut is_there) };
        is_there != 0
    };
    let mut names = std::iter::once(own).chain(FAMILIES.map(sys::wide));
    names
        .find(is_there)
        .unwrap_or_else(|| sys::wide(FAMILIES[0]))
}

/// A font that was in a line.
struct Font {
    face: ComPtr<Face>,
    /// Two references to the same object can only be told by this.
    identity: Handle,
    has_colors: bool,
}

struct DirectWrite {
    factory: ComPtr<Factory>,
    system_fonts: ComPtr<Collection>,
    typography: ComPtr<Typography>,
    family: Vec<u16>,
    locale: [u16; 85],
    /// Whether letters are drawn in thirds of pixels.
    is_subpixel: bool,
    /// How much thicker letters with colors get where they are half covered.
    contrast: f32,
    fonts: Vec<Font>,
}

impl DirectWrite {
    fn new() -> io::Result<Self> {
        const CLEAR_TYPE: u32 = 2;
        let factory = factory()?;
        let system_fonts = system_fonts(&factory)?;
        // SAFETY: `factory` is alive, and makes the interfaces that are expected.
        let (typography, params) = unsafe {
            (
                ComPtr::<Typography>::made(|to| (factory.create_typography)(factory.this(), to))?,
                ComPtr::<Unknown>::made(|to| {
                    (factory.create_rendering_params)(factory.this(), to)
                })?
                .cast::<RenderingParams>(&IID_RENDERING_PARAMS1)?,
            )
        };
        for name in [*b"liga", *b"clig", *b"calt"] {
            let feature = Feature { name, value: 1 };
            // SAFETY: `typography` is alive.
            sys::check(unsafe { (typography.add_font_feature)(typography.this(), feature) })?;
        }
        let mut locale = [0; 85];
        // SAFETY: `locale` is as long as this says, and stays empty if it fails.
        unsafe { sys::GetUserDefaultLocaleName(locale.as_mut_ptr(), locale.len() as i32) };
        Ok(Self {
            family: family(&system_fonts),
            // SAFETY: `params` is alive.
            contrast: unsafe { (params.get_grayscale_enhanced_contrast)(params.this()) },
            is_subpixel: sys::setting(sys::SPI_GETFONTSMOOTHINGTYPE, CLEAR_TYPE) == CLEAR_TYPE,
            fonts: Vec::new(),
            factory,
            system_fonts,
            typography,
            locale,
        })
    }

    fn shape(&mut self, text: &str, size: f32, weight: f32) -> io::Result<Line> {
        let mut units = Vec::with_capacity(text.len());
        let mut starts = Vec::with_capacity(text.len());
        for (at, letter) in text.char_indices() {
            // A tab has no glyph, and the others start a new line.
            let is_space = matches!(letter, '\t' | '\u{2028}' | '\u{2029}');
            let letter = if is_space { ' ' } else { letter };
            units.extend_from_slice(letter.encode_utf16(&mut [0; 2]));
            starts.resize(units.len(), at);
        }
        let layout = self.layout(&units, size, weight)?;
        let mut metrics = [LineMetrics::default()];
        let mut count = 0;
        let mut drawing = Drawing {
            fonts: &mut self.fonts,
            starts: &starts,
            runs: Vec::new(),
        };
        // SAFETY: `layout` is alive, there is room for one line, and `RENDERER`
        // gets its `Drawing`, which it only uses during the call.
        unsafe {
            sys::check((layout.get_line_metrics)(
                layout.this(),
                metrics.as_mut_ptr(),
                1,
                &mut count,
            ))?;
            sys::check((layout.draw)(
                layout.this(),
                (&raw mut drawing).cast(),
                (&raw const RENDERER).cast_mut().cast(),
                0.,
                0.,
            ))?;
        }
        let mut runs = drawing.runs;
        runs.sort_by(|a, b| a.left.total_cmp(&b.left));
        let [metrics] = metrics;
        Ok(Line {
            width: runs.iter().map(|run| run.right).fold(0., f32::max),
            glyphs: runs.into_iter().flat_map(|run| run.glyphs).collect(),
            ascent: metrics.baseline,
            descent: metrics.height - metrics.baseline,
        })
    }

    fn layout(&self, units: &[u16], size: f32, weight: f32) -> io::Result<ComPtr<Layout>> {
        const UPRIGHT: u32 = 0;
        const USUAL_WIDTH: u32 = 5;
        let factory = &self.factory;
        let length = units.len() as u32;
        // SAFETY: the interfaces are alive and make those that are expected. The
        // family and locale end with a zero, and `units` is as long as it says.
        unsafe {
            let format = ComPtr::<Unknown>::made(|to| {
                (factory.create_text_format)(
                    factory.this(),
                    self.family.as_ptr(),
                    self.system_fonts.this(),
                    weight.round() as i32,
                    UPRIGHT,
                    USUAL_WIDTH,
                    size,
                    self.locale.as_ptr(),
                    to,
                )
            })?;
            let layout = ComPtr::<Layout>::made(|to| {
                (factory.create_text_layout)(
                    factory.this(),
                    units.as_ptr(),
                    length,
                    format.this(),
                    f32::INFINITY,
                    f32::INFINITY,
                    to,
                )
            })?;
            let all = Range { start: 0, length };
            sys::check((layout.set_typography)(
                layout.this(),
                self.typography.this(),
                all,
            ))?;
            Ok(layout)
        }
    }

    fn mask(&self, font: u16, glyph: u16, size: f32, right: f32) -> io::Result<Mask> {
        let font = self.fonts.get(usize::from(font));
        let font = font.ok_or(io::ErrorKind::NotFound)?;
        let mode = Mode::new(&font.face, size)?;
        let (advance, offset) = (0., Offset::default());
        let run = Run {
            face: font.face.this(),
            size,
            count: 1,
            glyphs: &glyph,
            advances: &advance,
            offsets: &offset,
            is_sideways: 0,
            bidi_level: 0,
        };
        if font.has_colors {
            let layers = self.layers(&run, right, mode)?;
            if !layers.is_empty() {
                return Ok(flattened(&layers, self.contrast));
            }
        }
        let coverage = self.cover(&run, At { x: right, y: 0. }, mode, self.is_subpixel)?;
        let covered = if self.is_subpixel {
            coverage.covered.as_chunks().0.to_vec()
        } else {
            coverage.covered.iter().map(|part| [*part; 3]).collect()
        };
        Ok(Mask {
            left: coverage.area.left,
            top: coverage.area.top,
            width: coverage.area.width() as usize,
            covered,
            colors: Vec::new(),
        })
    }

    /// The colors of a glyph and where they are, the lowest first. There are
    /// none if it takes the color of the text.
    fn layers(&self, run: &Run, right: f32, mode: Mode) -> io::Result<Vec<Layer>> {
        let factory = &self.factory;
        // SAFETY: `factory` is alive and makes the interface that is expected.
        // `run` has all that it points to.
        let runs = unsafe {
            ComPtr::<ColorRuns>::made(|to| {
                (factory.translate_color_glyph_run)(
                    factory.this(),
                    At { x: right, y: 0. },
                    run,
                    ptr::null(),
                    FORMAT_LAYERS,
                    MEASURING_NATURAL,
                    ptr::null(),
                    0,
                    to,
                )
            })
        };
        let mut layers = Vec::new();
        let Ok(runs) = runs else {
            return Ok(layers);
        };
        loop {
            let (mut is_there, mut run) = (0, ptr::null());
            // SAFETY: `runs` is alive, and what it gives stays until the next
            // `move_next`.
            let run = unsafe {
                sys::check((runs.move_next)(runs.this(), &mut is_there))?;
                if is_there == 0 {
                    return Ok(layers);
                }
                sys::check((runs.get_current_run1)(runs.this(), &mut run))?;
                &*run
            };
            if run.format & !FORMAT_TRUETYPE == FORMAT_LAYERS {
                let at = At { x: run.x, y: run.y };
                let coverage = self.cover(&run.run, at, mode, false)?;
                layers.push((run.color, coverage));
            }
        }
    }

    /// Which pixels, or thirds of them, glyphs cover and how much.
    fn cover(&self, run: &Run, at: At, mode: Mode, is_subpixel: bool) -> io::Result<Coverage> {
        // The first are for smoothing, the others for what comes out.
        let (smoothing, texture, parts) = if is_subpixel { (0, 1, 3) } else { (1, 0, 1) };
        let factory = &self.factory;
        let mut area = Rect::default();
        // SAFETY: the interfaces are alive, `run` has all that it points to, and
        // `covered` is as large as DirectWrite expects for `area`.
        unsafe {
            let analysis = ComPtr::<Analysis>::made(|to| {
                (factory.create_glyph_run_analysis)(
                    factory.this(),
                    run,
                    ptr::null(),
                    mode.rendering,
                    MEASURING_NATURAL,
                    mode.grid_fit,
                    smoothing,
                    at.x,
                    at.y,
                    to,
                )
            })?;
            sys::check((analysis.get_alpha_texture_bounds)(
                analysis.this(),
                texture,
                &mut area,
            ))?;
            let count = area.width().max(0) as usize * area.height().max(0) as usize;
            let mut covered = vec![0; count * parts];
            if count > 0 {
                sys::check((analysis.create_alpha_texture)(
                    analysis.this(),
                    texture,
                    &area,
                    covered.as_mut_ptr(),
                    covered.len() as u32,
                ))?;
            }
            Ok(Coverage { area, covered })
        }
    }
}

/// How DirectWrite turns outlines into pixels.
#[derive(Clone, Copy)]
struct Mode {
    rendering: u32,
    grid_fit: u32,
}

impl Mode {
    /// The one that the font wants for `size`.
    fn new(face: &ComPtr<Face>, size: f32) -> io::Result<Self> {
        const SMOOTH: u32 = 0;
        const NATURAL_SYMMETRIC: u32 = 5;
        const OUTLINE: u32 = 6;
        let (mut rendering, mut grid_fit) = (0, 0);
        // SAFETY: `face` is alive, and it does without what isn't there.
        sys::check(unsafe {
            (face.get_recommended_rendering_mode)(
                face.this(),
                size,
                96.,
                96.,
                ptr::null(),
                0,
                SMOOTH,
                MEASURING_NATURAL,
                ptr::null_mut(),
                &mut rendering,
                &mut grid_fit,
            )
        })?;
        if rendering == OUTLINE {
            // Which there are no pixels of.
            rendering = NATURAL_SYMMETRIC;
        }
        Ok(Self {
            rendering,
            grid_fit,
        })
    }
}

struct Coverage {
    area: Rect,
    covered: Vec<u8>,
}

/// Red, green, blue and alpha, and where that is.
type Layer = ([f32; 4], Coverage);

/// All layers on top of each other, with the same numbers as in GPUI.
fn flattened(layers: &[Layer], contrast: f32) -> Mask {
    let areas = layers.iter().map(|(_, coverage)| coverage.area);
    let area = areas.filter(|area| area.width() > 0).reduce(|a, b| Rect {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    });
    let Some(area) = area else {
        return Mask::default();
    };
    let width = area.width() as usize;
    let mut pixels = vec![[0_f32; 4]; width * area.height() as usize];
    for ([red, green, blue, alpha], coverage) in layers {
        let brightness = red * 0.30 + green * 0.59 + blue * 0.11;
        let correct = correction(brightness, contrast);
        let across = coverage.area.width().max(1) as usize;
        let left = (coverage.area.left - area.left) as usize;
        let top = (coverage.area.top - area.top) as usize;
        for (y, row) in coverage.covered.chunks_exact(across).enumerate() {
            let start = (top + y) * width + left;
            for (pixel, covered) in pixels[start..].iter_mut().zip(row) {
                let alpha = (correct(f32::from(*covered) / 255.) * alpha).clamp(0., 1.);
                let above = [red * alpha, green * alpha, blue * alpha, alpha];
                for (below, above) in pixel.iter_mut().zip(above) {
                    *below = above + *below * (1. - alpha);
                }
            }
        }
    }
    let colors = pixels.into_iter().map(|[red, green, blue, alpha]| {
        let alpha = alpha.clamp(0., 1.);
        let whole = if alpha > 0. { 1. / alpha } else { 0. };
        [red * whole, green * whole, blue * whole, alpha]
            .map(|part| (part.clamp(0., 1.) * 255. + 0.5) as u8)
    });
    Mask {
        left: area.left,
        top: area.top,
        width,
        covered: Vec::new(),
        colors: colors.collect(),
    }
}

/// Makes up for the gamma of 1.8 that displays have.
fn correction(brightness: f32, contrast: f32) -> impl Fn(f32) -> f32 {
    const NARROW: f32 = 65536. / (255. * 255.);
    const WIDE: f32 = 256. / 255.;
    let contrast = contrast * (4. * (0.75 - brightness)).clamp(0., 1.);
    let steep = 0.1469 * NARROW * brightness - 0.8911 * WIDE;
    let bias = 1.4644 * NARROW * brightness - 0.3234 * WIDE;
    move |covered| {
        let covered = covered * (contrast + 1.) / (covered * contrast + 1.);
        covered + covered * (1. - covered) * (steep * covered + bias)
    }
}

/// Glyphs next to each other.
#[derive(Debug, PartialEq)]
struct Drawn {
    left: f32,
    right: f32,
    glyphs: Vec<Glyph>,
}

/// What [`RENDERER`] is given to draw to.
struct Drawing<'a> {
    fonts: &'a mut Vec<Font>,
    /// Where the letter of each part of the text starts, in bytes.
    starts: &'a [usize],
    runs: Vec<Drawn>,
}

impl Drawing<'_> {
    /// Remembers the font and says its number.
    fn font(&mut self, face: Handle) -> io::Result<u16> {
        // SAFETY: DirectWrite gives a font that is alive, and the interfaces are
        // those of the methods.
        let (face, identity) = unsafe {
            (
                sys::cast::<Face>(face, &IID_FONT_FACE3)?,
                sys::cast::<Unknown>(face, &sys::IID_UNKNOWN)?.this(),
            )
        };
        let mut fonts = self.fonts.iter();
        let known = fonts.position(|font| font.identity == identity);
        let index = known.unwrap_or_else(|| {
            // SAFETY: `face` is alive.
            let has_colors = unsafe { (face.is_color_font)(face.this()) } != 0;
            self.fonts.push(Font {
                face,
                identity,
                has_colors,
            });
            self.fonts.len() - 1
        });
        Ok(index as u16)
    }
}

/// Glyphs in the order of the text.
struct Unplaced<'a> {
    font: u16,
    /// Where the first one starts, which is on the right if they go to the left.
    x: f32,
    goes_left: bool,
    glyphs: &'a [u16],
    advances: &'a [f32],
    offsets: &'a [Offset],
    clusters: &'a [u16],
    starts: &'a [usize],
}

impl Unplaced<'_> {
    fn place(&self) -> Drawn {
        let mut x = self.x;
        let mut index = 0;
        let mut glyphs = Vec::with_capacity(self.glyphs.len());
        for (number, id) in self.glyphs.iter().enumerate() {
            // The other glyphs of a cluster don't have text of their own.
            let clusters = self.clusters;
            let unit = clusters.partition_point(|first| usize::from(*first) < number);
            if clusters.get(unit).copied().map(usize::from) == Some(number) {
                index = self.starts.get(unit).copied().unwrap_or(index);
            }
            let Offset { along, up } = self.offsets[number];
            let advance = self.advances[number];
            let at = if self.goes_left {
                x -= advance;
                x - along
            } else {
                x += advance;
                x - advance + along
            };
            glyphs.push(Glyph {
                index,
                font: self.font,
                id: *id,
                x: at,
                y: up,
            });
        }
        if self.goes_left {
            glyphs.reverse();
        }
        Drawn {
            left: x.min(self.x),
            right: x.max(self.x),
            glyphs,
        }
    }
}

/// An interface is a pointer to its methods. This one has nothing else and is
/// always there, so that nobody needs to count who uses it.
static RENDERER: &Renderer = &Renderer {
    unknown: Unknown {
        query_interface: renderer_query_interface,
        add_ref: renderer_count,
        release: renderer_count,
    },
    is_pixel_snapping_disabled: renderer_is_pixel_snapping_disabled,
    get_current_transform: renderer_get_current_transform,
    get_pixels_per_dip: renderer_get_pixels_per_dip,
    draw_glyph_run: renderer_draw_glyph_run,
    draw_line: [renderer_draw_line; 2],
    draw_inline_object: renderer_draw_inline_object,
};

unsafe extern "system" fn renderer_query_interface(
    _: Handle,
    _: *const Guid,
    to: *mut Handle,
) -> Hresult {
    // SAFETY: there is always a place for the answer. DirectWrite knows what it
    // got, so it doesn't ask for anything else.
    unsafe { *to = ptr::null_mut() };
    sys::E_NOINTERFACE
}

unsafe extern "system" fn renderer_count(_: Handle) -> u32 {
    1
}

unsafe extern "system" fn renderer_is_pixel_snapping_disabled(
    _: Handle,
    _: Handle,
    to: *mut Bool,
) -> Hresult {
    // SAFETY: there is always a place for the answer.
    unsafe { *to = 0 };
    S_OK
}

unsafe extern "system" fn renderer_get_current_transform(
    _: Handle,
    _: Handle,
    to: *mut Matrix,
) -> Hresult {
    // SAFETY: there is always a place for the answer.
    unsafe { *to = Matrix([1., 0., 0., 1., 0., 0.]) };
    S_OK
}

unsafe extern "system" fn renderer_get_pixels_per_dip(
    _: Handle,
    _: Handle,
    to: *mut f32,
) -> Hresult {
    // SAFETY: there is always a place for the answer.
    unsafe { *to = 1. };
    S_OK
}

unsafe extern "system" fn renderer_draw_glyph_run(
    _: Handle,
    drawing: Handle,
    x: f32,
    _: f32,
    _: u32,
    run: *const Run,
    text: *const RunText,
    _: Handle,
) -> Hresult {
    /// `count` of what is at `start`, which is null for nothing.
    unsafe fn slice<'a, T>(start: *const T, count: u32) -> &'a [T] {
        if start.is_null() {
            return &[];
        }
        // SAFETY: up to the caller.
        unsafe { std::slice::from_raw_parts(start, count as usize) }
    }
    // SAFETY: `DirectWrite::shape` passes a `Drawing`, and nothing else uses it
    // during the call. DirectWrite passes the others, and says how long what
    // they point to is.
    unsafe {
        let drawing = &mut *drawing.cast::<Drawing>();
        let (run, text) = (&*run, &*text);
        let Ok(font) = drawing.font(run.face) else {
            return sys::E_NOINTERFACE;
        };
        let unplaced = Unplaced {
            font,
            x,
            goes_left: run.bidi_level % 2 == 1,
            glyphs: slice(run.glyphs, run.count),
            advances: slice(run.advances, run.count),
            offsets: slice(run.offsets, run.count),
            clusters: slice(text.clusters, text.length),
            starts: &drawing.starts[text.start as usize..],
        };
        drawing.runs.push(unplaced.place());
    }
    S_OK
}

unsafe extern "system" fn renderer_draw_line(
    _: Handle,
    _: Handle,
    _: f32,
    _: f32,
    _: Handle,
    _: Handle,
) -> Hresult {
    sys::E_NOTIMPL
}

unsafe extern "system" fn renderer_draw_inline_object(
    _: Handle,
    _: Handle,
    _: f32,
    _: f32,
    _: Handle,
    _: Bool,
    _: Bool,
    _: Handle,
) -> Hresult {
    sys::E_NOTIMPL
}

#[cfg(test)]
mod tests;
