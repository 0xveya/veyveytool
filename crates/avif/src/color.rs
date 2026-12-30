//! From the planes a decoder gives to pixels at the size they're shown, in
//! one step.
#[allow(unsafe_code)]
mod simd;

use anyhow::{Result, bail, ensure};
use veyveytool_arena::scratch_small;
use veyveytool_av1::{Picture, PixelLayout};

/// What the numbers of a picture mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Colors {
    /// As in ISO/IEC 23091-2.
    pub(crate) matrix: u16,
    /// From 0 to 255, and not from 16 to 235.
    pub(crate) is_full: bool,
}

const RGB: u16 = 0;
/// Upscale factor on `1.0 / sum_a` so exact multiples `q * sum_a` never round
/// below `q`, while `(q + 1) * sum_a - 1` stays well below `q + 1` for all
/// `sum_a <= 255 * 65536`.
const INV_BIAS: f64 = 1.0 + 1e-12;

/// How to get red, green and blue, as 1/65536ths.
#[derive(Clone, Copy)]
pub(crate) struct Matrix {
    pub(crate) black: i32,
    pub(crate) y: i32,
    pub(crate) red_v: i32,
    pub(crate) green_u: i32,
    pub(crate) green_v: i32,
    pub(crate) blue_u: i32,
}

impl Colors {
    pub(crate) fn of(picture: &Picture) -> Self {
        Self {
            matrix: picture.matrix_coefficients(),
            is_full: picture.is_full_range(),
        }
    }

    pub(crate) fn validate(self) -> Result<()> {
        if self.matrix == RGB {
            Ok(())
        } else {
            self.to_rgb().map(|_| ())
        }
    }

    fn to_rgb(self) -> Result<Matrix> {
        // The shares red and blue have in the brightness.
        let (red, blue) = match self.matrix {
            1 => (0.2126, 0.0722),
            // Most often nobody said it, and then it's this one.
            2 | 5 | 6 => (0.299, 0.114),
            9 => (0.2627, 0.0593),
            _ => bail!("Its colors aren't supported"),
        };
        let green = 1. - red - blue;
        let (y, c) = if self.is_full {
            (1., 1.)
        } else {
            (255. / 219., 255. / 224.)
        };
        let whole = |share: f64| (share * 65536.).round() as i32;
        Ok(Matrix {
            black: if self.is_full { 0 } else { 16 },
            y: whole(y),
            red_v: whole(2. * (1. - red) * c),
            green_u: whole(-2. * (1. - blue) * blue / green * c),
            green_v: whole(-2. * (1. - red) * red / green * c),
            blue_u: whole(2. * (1. - blue) * c),
        })
    }
}

/// Fixed 4-tap representation when every span is at most 4 pixels wide and
/// `from >= 4`. Stored as separate slices so pairs of weight vectors are
/// contiguous for 256-bit SIMD loads.
pub(crate) struct Taps4 {
    pub(crate) bases: Vec<usize>,
    pub(crate) weights: Vec<[u32; 4]>,
}

impl Taps4 {
    fn is_empty(&self) -> bool {
        self.bases.is_empty()
    }
}

/// Which pixels on one side of the picture go into each one that's shown, with
/// shares that add up to 256.
struct Spans {
    /// `(first_src, weights_offset, len)` for each output pixel.
    entries: Vec<(usize, usize, usize)>,
    weights: Vec<u32>,
    taps4: Taps4,
}

impl Spans {
    fn new(from: usize, to: usize) -> Self {
        let mut entries = Vec::with_capacity(to);
        let mut weights = Vec::with_capacity(from + to);
        let mut max_len = 0usize;
        for at in 0..to {
            // In units of 1/to of a pixel, so everything stays whole.
            let (start, end) = (at * from, (at + 1) * from);
            let first = start / to;
            let offset = weights.len();
            let mut sum = 0u32;
            for pixel in first..end.div_ceil(to) {
                let covered = end.min((pixel + 1) * to) - start.max(pixel * to);
                let share = (covered * 256 / from) as u32;
                weights.push(share);
                sum += share;
            }
            let len = weights.len() - offset;
            // What rounding took goes to the one in the middle.
            weights[offset + len / 2] += 256 - sum;
            max_len = max_len.max(len);
            entries.push((first, offset, len));
        }

        let taps4 = if from >= 4 && max_len <= 4 {
            let mut bases = Vec::with_capacity(to);
            let mut tap_weights = Vec::with_capacity(to);
            for &(first, offset, len) in &entries {
                let base = first.min(from - 4);
                let shift = first - base;
                let mut w = [0u32; 4];
                w[shift..shift + len].copy_from_slice(&weights[offset..offset + len]);
                bases.push(base);
                tap_weights.push(w);
            }
            Taps4 {
                bases,
                weights: tap_weights,
            }
        } else {
            Taps4 {
                bases: Vec::new(),
                weights: Vec::new(),
            }
        };

        Self {
            entries,
            weights,
            taps4,
        }
    }

    fn iter(&self) -> impl Iterator<Item = (usize, &[u32])> {
        self.entries
            .iter()
            .map(|&(first, offset, len)| (first, &self.weights[offset..offset + len]))
    }
}

/// Turns pictures of one size into pixels of another, or the same.
pub(crate) struct Scaler {
    from: (usize, usize),
    pub(crate) to: (usize, usize),
    across: Spans,
    down: Spans,
}

/// A plane with its rows.
#[derive(Clone, Copy)]
pub(crate) struct Rows<'a> {
    pixels: &'a [u8],
    stride: usize,
    /// How often a pixel is used, as a shift.
    shift: (usize, usize),
}

impl<'a> Rows<'a> {
    fn from_slice(pixels: &'a [u8], stride: usize, shift: (usize, usize)) -> Self {
        Self {
            pixels,
            stride,
            shift,
        }
    }

    /// The row at `y` of the full picture, `width` of its pixels long.
    fn row(&self, y: usize, width: usize) -> &'a [u8] {
        let start = (y >> self.shift.1) * self.stride;
        &self.pixels[start..start + width.div_ceil(1 << self.shift.0)]
    }
}

/// Alpha source for [`Scaler::pixels_into`]: either a decoded picture plane or
/// a tightly-packed cached plane (stride == width).
#[derive(Clone, Copy)]
pub(crate) enum AlphaPlane<'a> {
    Picture(&'a Picture),
    Packed(&'a [u8]),
}
#[derive(Clone, Copy)]
pub(crate) struct Source<'a> {
    y: Rows<'a>,
    chroma: Option<(Rows<'a>, Rows<'a>, usize)>,
    alpha: Option<Rows<'a>>,
}

fn size_of(picture: &Picture) -> (usize, usize) {
    (picture.width() as usize, picture.height() as usize)
}

#[inline(always)]
fn yuv_to_bgra(y: i32, u: i32, v: i32, alpha: u8, matrix: Option<&Matrix>) -> [u8; 4] {
    match matrix {
        None => [u as u8, y as u8, v as u8, alpha],
        Some(m) => {
            let ym = m.y * (y - m.black);
            let uc = u - 128;
            let vc = v - 128;
            let b = ((ym + m.blue_u * uc + (1 << 15)) >> 16).clamp(0, 255) as u8;
            let g = ((ym + m.green_u * uc + m.green_v * vc + (1 << 15)) >> 16).clamp(0, 255) as u8;
            let r = ((ym + m.red_v * vc + (1 << 15)) >> 16).clamp(0, 255) as u8;
            [b, g, r, alpha]
        }
    }
}

impl Scaler {
    /// For pictures like this one, no higher than `height`.
    pub(crate) fn new(picture: &Picture, height: u32) -> Result<Self> {
        Self::from_size(size_of(picture), height)
    }

    fn from_size(from: (usize, usize), height: u32) -> Result<Self> {
        ensure!(from.0 > 0 && from.1 > 0, "It has no pixels");
        let height = from.1.min(height.max(1) as usize);
        let to = ((from.0 * height).div_ceil(from.1), height);
        let (across, down) = if from == to {
            let empty = || Spans {
                entries: Vec::new(),
                weights: Vec::new(),
                taps4: Taps4 {
                    bases: Vec::new(),
                    weights: Vec::new(),
                },
            };
            (empty(), empty())
        } else {
            (Spans::new(from.0, to.0), Spans::new(from.1, to.1))
        };
        Ok(Self {
            from,
            to,
            across,
            down,
        })
    }

    /// Writes the pixels in BGRA into `pixels`, reusing its allocation.
    pub(crate) fn pixels_into(
        &self,
        picture: &Picture,
        alpha: Option<AlphaPlane<'_>>,
        colors: Colors,
        pixels: &mut Vec<u8>,
    ) -> Result<()> {
        let fits = |picture: &Picture| size_of(picture) == self.from;
        let alpha_fits = match alpha {
            None => true,
            Some(AlphaPlane::Picture(pic)) => fits(pic),
            Some(AlphaPlane::Packed(buf)) => buf.len() == self.from.0 * self.from.1,
        };
        ensure!(fits(picture) && alpha_fits, "Its frames differ in size");
        let alpha_ref = match alpha {
            Some(AlphaPlane::Picture(pic)) => Some((pic.plane(0), pic.stride_of(0))),
            _ => None,
        };
        let alpha = match (&alpha_ref, alpha) {
            (Some((plane, stride)), _) => Some(Rows::from_slice(plane, *stride, (0, 0))),
            (None, Some(AlphaPlane::Packed(buf))) => {
                Some(Rows::from_slice(buf, self.from.0, (0, 0)))
            }
            _ => None,
        };
        let y_ref = picture.plane(0);
        let y = Rows::from_slice(&y_ref, picture.stride_of(0), (0, 0));
        let chroma_shift = match picture.pixel_layout() {
            PixelLayout::I400 => None,
            PixelLayout::I420 => Some((1, 1)),
            PixelLayout::I422 => Some((1, 0)),
            PixelLayout::I444 => Some((0, 0)),
        };
        let uv_refs = chroma_shift.map(|shift| (picture.plane(1), picture.plane(2), shift));
        let chroma = uv_refs.as_ref().map(|(u, v, shift)| {
            let stride = picture.stride_of(1);
            (
                Rows::from_slice(u, stride, *shift),
                Rows::from_slice(v, stride, *shift),
                shift.0,
            )
        });
        // Red, green and blue can be stored as they are.
        let matrix = if colors.matrix == RGB {
            None
        } else {
            Some(colors.to_rgb()?)
        };
        pixels.resize(self.to.0 * self.to.1 * 4, 0);
        self.convert(Source { y, chroma, alpha }, matrix.as_ref(), pixels);
        Ok(())
    }

    fn convert(&self, src: Source<'_>, matrix: Option<&Matrix>, out: &mut [u8]) {
        if self.from == self.to {
            self.convert_1to1(src, matrix, out);
        } else {
            self.convert_downscale(src, matrix, out);
        }
    }

    /// Fast path when the picture is shown at its native size: no scaling, no
    /// division.
    fn convert_1to1(&self, src: Source<'_>, matrix: Option<&Matrix>, out: &mut [u8]) {
        let (width, height) = self.from;
        for (row, out_row) in out.chunks_exact_mut(width * 4).take(height).enumerate() {
            let y = src.y.row(row, width);
            let alpha = src.alpha.map(|a| a.row(row, width));
            let chroma = src
                .chroma
                .map(|(u, v, shift)| (u.row(row, width), v.row(row, width), shift));
            row_1to1(y, chroma, alpha, matrix, out_row);
        }
    }

    /// Two-pass separable downscaling: each source row is horizontally summed
    /// once and reused if it straddles two output rows.
    fn convert_downscale(&self, src: Source<'_>, matrix: Option<&Matrix>, out: &mut [u8]) {
        let width = self.from.0;
        let to_w = self.to.0;
        let need_expand = src.chroma.is_some_and(|(_, _, shift)| shift == 1);

        scratch_small(|arena| {
            let gray: &[u8] = if src.chroma.is_none() {
                arena.alloc_slice_fill(128u8, width)
            } else {
                &[]
            };
            let (u_exp, v_exp) = if need_expand {
                (
                    arena.alloc_slice_zeroed::<u8>(width),
                    arena.alloc_slice_zeroed::<u8>(width),
                )
            } else {
                (&mut [][..], &mut [][..])
            };
            let horiz = arena.alloc_slice_zeroed::<[u32; 4]>(to_w);
            let sums = arena.alloc_slice_zeroed::<[u32; 4]>(to_w);
            let mut expanded_chroma_row = usize::MAX;
            let mut cached_row = usize::MAX;

            for ((first_row, down_shares), out_row) in
                self.down.iter().zip(out.chunks_exact_mut(to_w * 4))
            {
                for (step, (row, &down)) in (first_row..).zip(down_shares).enumerate() {
                    if row != cached_row {
                        let y = src.y.row(row, width);
                        let alpha = src.alpha.map(|a| a.row(row, width));
                        let (u, v) = match &src.chroma {
                            Some((u_rows, v_rows, 0)) => {
                                (u_rows.row(row, width), v_rows.row(row, width))
                            }
                            Some((u_rows, v_rows, _)) => {
                                let chroma_row = row >> u_rows.shift.1;
                                if chroma_row != expanded_chroma_row {
                                    expand_2x(u_rows.row(row, width), u_exp);
                                    expand_2x(v_rows.row(row, width), v_exp);
                                    expanded_chroma_row = chroma_row;
                                }
                                (&*u_exp, &*v_exp)
                            }
                            None => (gray, gray),
                        };
                        horiz_row(&self.across, y, u, v, alpha, horiz);
                        cached_row = row;
                    }
                    vert_row(horiz, down, sums, step != 0);
                }
                finish_row(sums, src.alpha.is_some(), matrix, out_row);
            }
        });
    }
}

fn expand_2x(src: &[u8], dst: &mut [u8]) {
    let pairs = dst.len() / 2;
    for (s, d) in src[..pairs].iter().zip(dst.as_chunks_mut::<2>().0) {
        *d = [*s, *s];
    }
    if dst.len() & 1 != 0 {
        dst[dst.len() - 1] = src[pairs];
    }
}

fn row_1to1(
    y: &[u8],
    chroma: Option<(&[u8], &[u8], usize)>,
    alpha: Option<&[u8]>,
    matrix: Option<&Matrix>,
    out: &mut [u8],
) {
    let done = simd::row_1to1(y, chroma, alpha, matrix, out);
    if done < y.len() {
        let tail_chroma =
            chroma.map(|(u, v, shift)| (&u[done >> shift..], &v[done >> shift..], shift));
        let tail_alpha = alpha.map(|a| &a[done..]);
        row_1to1_scalar(
            &y[done..],
            tail_chroma,
            tail_alpha,
            matrix,
            &mut out[done * 4..],
        );
    }
}

fn horiz_row(
    across: &Spans,
    y: &[u8],
    u: &[u8],
    v: &[u8],
    alpha: Option<&[u8]>,
    out: &mut [[u32; 4]],
) {
    if !across.taps4.is_empty() {
        let done = simd::horiz_taps4(
            &across.taps4.bases,
            &across.taps4.weights,
            y,
            u,
            v,
            alpha,
            out,
        );
        if done < across.taps4.bases.len() {
            horiz_taps4_scalar(
                &across.taps4.bases[done..],
                &across.taps4.weights[done..],
                y,
                u,
                v,
                alpha,
                &mut out[done..],
            );
        }
    } else {
        horiz_general_scalar(across, y, u, v, alpha, out);
    }
}

fn vert_row(horiz: &[[u32; 4]], down: u32, sums: &mut [[u32; 4]], add: bool) {
    let done = simd::vert_row(horiz, down, sums, add);
    if done < horiz.len() {
        vert_row_scalar(&horiz[done..], down, &mut sums[done..], add);
    }
}

fn finish_row(sums: &[[u32; 4]], has_alpha: bool, matrix: Option<&Matrix>, out: &mut [u8]) {
    let done = simd::finish_row(sums, has_alpha, matrix, out);
    if done < sums.len() {
        if has_alpha {
            finish_row_alpha_scalar(&sums[done..], matrix, &mut out[done * 4..]);
        } else {
            finish_row_opaque_scalar(&sums[done..], matrix, &mut out[done * 4..]);
        }
    }
}

fn row_1to1_scalar(
    y: &[u8],
    chroma: Option<(&[u8], &[u8], usize)>,
    alpha: Option<&[u8]>,
    matrix: Option<&Matrix>,
    out: &mut [u8],
) {
    let width = y.len();
    let dst_pixels = &mut out.as_chunks_mut::<4>().0[..width];
    match (chroma, alpha) {
        (Some((u, v, 0)), Some(a)) => {
            for (x, dst) in dst_pixels.iter_mut().enumerate() {
                let av = a[x];
                let (yv, uv, vv) = if av == 0 {
                    (0, 0, 0)
                } else {
                    (i32::from(y[x]), i32::from(u[x]), i32::from(v[x]))
                };
                *dst = yuv_to_bgra(yv, uv, vv, av, matrix);
            }
        }
        (Some((u, v, 0)), None) => {
            for (x, dst) in dst_pixels.iter_mut().enumerate() {
                *dst = yuv_to_bgra(
                    i32::from(y[x]),
                    i32::from(u[x]),
                    i32::from(v[x]),
                    255,
                    matrix,
                );
            }
        }
        (Some((u, v, shift)), alpha) => {
            for (x, dst) in dst_pixels.iter_mut().enumerate() {
                let av = alpha.map_or(255, |a| a[x]);
                let (yv, uv, vv) = if av == 0 {
                    (0, 0, 0)
                } else {
                    (
                        i32::from(y[x]),
                        i32::from(u[x >> shift]),
                        i32::from(v[x >> shift]),
                    )
                };
                *dst = yuv_to_bgra(yv, uv, vv, av, matrix);
            }
        }
        (None, alpha) => {
            for (x, dst) in dst_pixels.iter_mut().enumerate() {
                let av = alpha.map_or(255, |a| a[x]);
                let (yv, uv, vv) = if av == 0 {
                    (0, 0, 0)
                } else {
                    (i32::from(y[x]), 128, 128)
                };
                *dst = yuv_to_bgra(yv, uv, vv, av, matrix);
            }
        }
    }
}

fn horiz_taps4_scalar(
    bases: &[usize],
    weights: &[[u32; 4]],
    y: &[u8],
    u: &[u8],
    v: &[u8],
    alpha: Option<&[u8]>,
    out: &mut [[u32; 4]],
) {
    if let Some(a) = alpha {
        for ((&base, w), dst) in bases.iter().zip(weights).zip(out) {
            let (mut sa, mut sy, mut su, mut sv) = (0u32, 0u32, 0u32, 0u32);
            let (a4, y4, u4, v4) = (
                &a[base..base + 4],
                &y[base..base + 4],
                &u[base..base + 4],
                &v[base..base + 4],
            );
            for i in 0..4 {
                let share = w[i] * u32::from(a4[i]);
                sa += share;
                sy += share * u32::from(y4[i]);
                su += share * u32::from(u4[i]);
                sv += share * u32::from(v4[i]);
            }
            *dst = [sa, sy, su, sv];
        }
    } else {
        for ((&base, w), dst) in bases.iter().zip(weights).zip(out) {
            let (mut sy, mut su, mut sv) = (0u32, 0u32, 0u32);
            let (y4, u4, v4) = (&y[base..base + 4], &u[base..base + 4], &v[base..base + 4]);
            for i in 0..4 {
                sy += w[i] * u32::from(y4[i]);
                su += w[i] * u32::from(u4[i]);
                sv += w[i] * u32::from(v4[i]);
            }
            *dst = [0, sy, su, sv];
        }
    }
}

fn horiz_general_scalar(
    across: &Spans,
    y: &[u8],
    u: &[u8],
    v: &[u8],
    alpha: Option<&[u8]>,
    out: &mut [[u32; 4]],
) {
    if let Some(a) = alpha {
        for ((first, shares), dst) in across.iter().zip(out) {
            let (mut sa, mut sy, mut su, mut sv) = (0u32, 0u32, 0u32, 0u32);
            for (at, &share) in (first..).zip(shares) {
                let w = share * u32::from(a[at]);
                sa += w;
                sy += w * u32::from(y[at]);
                su += w * u32::from(u[at]);
                sv += w * u32::from(v[at]);
            }
            *dst = [sa, sy, su, sv];
        }
    } else {
        for ((first, shares), dst) in across.iter().zip(out) {
            let (mut sy, mut su, mut sv) = (0u32, 0u32, 0u32);
            for (at, &share) in (first..).zip(shares) {
                sy += share * u32::from(y[at]);
                su += share * u32::from(u[at]);
                sv += share * u32::from(v[at]);
            }
            *dst = [0, sy, su, sv];
        }
    }
}

fn vert_row_scalar(horiz: &[[u32; 4]], down: u32, sums: &mut [[u32; 4]], add: bool) {
    if add {
        for (h, s) in horiz.iter().zip(sums) {
            s[0] += h[0] * down;
            s[1] += h[1] * down;
            s[2] += h[2] * down;
            s[3] += h[3] * down;
        }
    } else {
        for (h, s) in horiz.iter().zip(sums) {
            s[0] = h[0] * down;
            s[1] = h[1] * down;
            s[2] = h[2] * down;
            s[3] = h[3] * down;
        }
    }
}

fn finish_row_alpha_scalar(sums: &[[u32; 4]], matrix: Option<&Matrix>, out: &mut [u8]) {
    for (&[sa, sy, su, sv], dst) in sums.iter().zip(out.as_chunks_mut::<4>().0) {
        let inv = INV_BIAS / f64::from(sa.max(1));
        let y = (f64::from(sy) * inv) as i32;
        let u = (f64::from(su) * inv) as i32;
        let v = (f64::from(sv) * inv) as i32;
        let alpha = ((sa + (1 << 15)) >> 16) as u8;
        *dst = yuv_to_bgra(y, u, v, alpha, matrix);
    }
}

fn finish_row_opaque_scalar(sums: &[[u32; 4]], matrix: Option<&Matrix>, out: &mut [u8]) {
    for (&[_, sy, su, sv], dst) in sums.iter().zip(out.as_chunks_mut::<4>().0) {
        let y = (sy >> 16) as i32;
        let u = (su >> 16) as i32;
        let v = (sv >> 16) as i32;
        *dst = yuv_to_bgra(y, u, v, 255, matrix);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The original single-pass reference implementation.
    fn reference_convert(scaler: &Scaler, src: Source<'_>, matrix: Option<&Matrix>) -> Vec<u8> {
        let width = scaler.from.0;
        let down = Spans::new(scaler.from.1, scaler.to.1);
        let across = Spans::new(scaler.from.0, scaler.to.0);
        let (opaque, gray) = (vec![255u8; width], vec![128u8; width]);
        let mut pixels = Vec::with_capacity(scaler.to.0 * scaler.to.1 * 4);
        let mut sums = vec![[0u32; 4]; scaler.to.0];
        for (first, shares) in down.iter() {
            sums.fill([0; 4]);
            for (row, &down_w) in (first..).zip(shares) {
                let y = src.y.row(row, width);
                let alpha = src.alpha.map_or(&opaque[..], |a| a.row(row, width));
                let (u, v, shift) = match src.chroma {
                    Some((u, v, shift)) => (u.row(row, width), v.row(row, width), shift),
                    None => (&gray[..], &gray[..], 0),
                };
                for ((first, shares), sum) in across.iter().zip(&mut sums) {
                    for (at, &across_w) in (first..).zip(shares) {
                        let share = down_w * across_w * u32::from(alpha[at]);
                        sum[0] += share;
                        sum[1] += share * u32::from(y[at]);
                        sum[2] += share * u32::from(u[at >> shift]);
                        sum[3] += share * u32::from(v[at >> shift]);
                    }
                }
            }
            for [alpha, y, u, v] in &sums {
                let value = |sum: &u32| (sum / (*alpha).max(1)) as i32;
                let (y, u, v) = (value(y), value(u), value(v));
                let alpha = ((alpha + (1 << 15)) >> 16) as u8;
                pixels.extend(yuv_to_bgra(y, u, v, alpha, matrix));
            }
        }
        pixels
    }

    fn make_plane(width: usize, height: usize, stride: usize, offset: usize, seed: u32) -> Vec<u8> {
        let mut buf = vec![0xAAu8; offset + height * stride];
        let mut x = seed ^ 0x9E37_79B9;
        for row in 0..height {
            for col in 0..width {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                // Mix extremes (0, 255) with arbitrary values.
                buf[offset + row * stride + col] = match x & 15 {
                    0 => 0,
                    1 => 255,
                    _ => (x >> 8) as u8,
                };
            }
        }
        buf
    }

    #[test]
    fn every_pixel_is_shown_by_as_much_as_it_covers() {
        for (from, to) in [(64, 64), (64, 44), (3, 2), (1024, 1), (7, 5), (1, 1)] {
            let spans = Spans::new(from, to);
            assert_eq!(spans.entries.len(), to);
            for (first, shares) in spans.iter() {
                assert_eq!(shares.iter().sum::<u32>(), 256);
                assert!(first + shares.len() <= from);
            }
        }
        let s = Spans::new(3, 2);
        let (first, shares) = s.iter().next().unwrap();
        assert_eq!((first, shares), (0, &[170, 86][..]));
    }

    #[test]
    fn fast_paths_match_reference_over_sizes_subsamplings_and_matrices() {
        let sizes = [
            (1, 1),
            (2, 2),
            (3, 3),
            (4, 4),
            (5, 3),
            (7, 5),
            (8, 8),
            (9, 7),
            (15, 11),
            (16, 16),
            (17, 13),
            (31, 19),
            (32, 32),
            (33, 25),
            (64, 64),
            (65, 44),
            (130, 64),
        ];
        let subsamplings: [Option<(usize, usize)>; 4] =
            [None, Some((0, 0)), Some((1, 0)), Some((1, 1))];
        let color_modes = [
            Colors {
                matrix: 0,
                is_full: true,
            },
            Colors {
                matrix: 1,
                is_full: true,
            },
            Colors {
                matrix: 1,
                is_full: false,
            },
            Colors {
                matrix: 6,
                is_full: true,
            },
            Colors {
                matrix: 6,
                is_full: false,
            },
            Colors {
                matrix: 9,
                is_full: true,
            },
            Colors {
                matrix: 9,
                is_full: false,
            },
        ];

        for &(w, h) in &sizes {
            // Unaligned start offsets and padded strides.
            let y_stride = w + 13;
            let y_off = 3;
            let y_buf = make_plane(w, h, y_stride, y_off, (w * 31 + h) as u32);
            let a_stride = w + 7;
            let a_off = 5;
            let a_buf = make_plane(w, h, a_stride, a_off, (w * 17 + h * 3) as u32);

            for &sub in &subsamplings {
                let (u_buf, v_buf, uv_stride, uv_off) = if let Some((sx, sy)) = sub {
                    let cw = w.div_ceil(1 << sx);
                    let ch = h.div_ceil(1 << sy);
                    let stride = cw + 11;
                    let off = 1;
                    (
                        make_plane(cw, ch, stride, off, (w * 7 + h + 1) as u32),
                        make_plane(cw, ch, stride, off, (w * 11 + h + 2) as u32),
                        stride,
                        off,
                    )
                } else {
                    (Vec::new(), Vec::new(), 0, 0)
                };

                for &with_alpha in &[false, true] {
                    let src = Source {
                        y: Rows {
                            pixels: &y_buf[y_off..],
                            stride: y_stride,
                            shift: (0, 0),
                        },
                        chroma: sub.map(|shift| {
                            (
                                Rows {
                                    pixels: &u_buf[uv_off..],
                                    stride: uv_stride,
                                    shift,
                                },
                                Rows {
                                    pixels: &v_buf[uv_off..],
                                    stride: uv_stride,
                                    shift,
                                },
                                shift.0,
                            )
                        }),
                        alpha: with_alpha.then_some(Rows {
                            pixels: &a_buf[a_off..],
                            stride: a_stride,
                            shift: (0, 0),
                        }),
                    };

                    // Test own size, scaled down, and height 1.
                    let targets = [h as u32, (h * 2 / 3).max(1) as u32, 1];
                    for &target_h in &targets {
                        let scaler = Scaler::from_size((w, h), target_h).unwrap();
                        for &colors in &color_modes {
                            let matrix = if colors.matrix == RGB {
                                None
                            } else {
                                Some(colors.to_rgb().unwrap())
                            };
                            let expected = reference_convert(&scaler, src, matrix.as_ref());
                            let mut got = vec![0u8; scaler.to.0 * scaler.to.1 * 4];
                            scaler.convert(src, matrix.as_ref(), &mut got);
                            assert_eq!(
                                got, expected,
                                "mismatch for {w}x{h} -> {:?}, sub={sub:?}, alpha={with_alpha}, colors={colors:?}",
                                scaler.to
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn f64_reciprocal_matches_exact_u32_division_at_boundaries() {
        let max_a = 255u32 << 16;
        let test_a = [
            1u32,
            2,
            3,
            7,
            255,
            256,
            65535,
            65536,
            1_000_000,
            max_a - 1,
            max_a,
        ];
        for sa in test_a {
            let inv = INV_BIAS / f64::from(sa);
            for q in 0u32..=255 {
                let exact = q * sa;
                assert_eq!((f64::from(exact) * inv) as u32, q, "exact sa={sa} q={q}");
                if q < 255 {
                    let below = (q + 1) * sa - 1;
                    assert_eq!((f64::from(below) * inv) as u32, q, "below sa={sa} q={q}");
                }
            }
        }
    }
}
