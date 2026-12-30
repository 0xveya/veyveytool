//! Safe 8-bit AV1 film grain synthesis.
//! Adapted from rav1d (`filmgrain.rs` and `fg_apply.rs`, BSD-2-Clause; see `LICENSE.rav1d`).
use std::cmp;
use std::ffi::{c_int, c_uint};
use std::ops::{Add, Shl, Shr};

use crate::Rav1dResult;
use crate::bitdepth::{AsPrimitive as _, BitDepth, BitDepth8};
use crate::compat::intops::iclip;
use crate::compat::strided::Strided as _;
use crate::headers::{
    Rav1dFilmGrainData, Rav1dMatrixCoefficients, Rav1dPixelLayout, Rav1dPixelLayoutSubSampled,
};
use crate::picture::{Rav1dPicture, Rav1dPictureDataComponentOffset, rav1d_picture_alloc_copy};
use crate::tables::dav1d_gaussian_sequence;

pub const GRAIN_WIDTH: usize = 82;
pub const GRAIN_HEIGHT: usize = 73;
pub const FG_BLOCK_SIZE: usize = 32;

const SUB_GRAIN_WIDTH: usize = 44;
const SUB_GRAIN_HEIGHT: usize = 38;
const AR_PAD: usize = 3;

type GrainLut = [[i8; GRAIN_WIDTH]; GRAIN_HEIGHT + 1];

struct GrainState {
    grain_lut: [GrainLut; 3],
    scaling: [[u8; 256]; 3],
}

impl Default for GrainState {
    fn default() -> Self {
        Self {
            grain_lut: [[[0; GRAIN_WIDTH]; GRAIN_HEIGHT + 1]; 3],
            scaling: [[0; 256]; 3],
        }
    }
}

#[inline]
fn get_random_number(bits: u8, state: &mut c_uint) -> c_int {
    let r = *state;
    let bit = (r ^ (r >> 1) ^ (r >> 3) ^ (r >> 12)) & 1;
    *state = (r >> 1) | (bit << 15);
    ((*state >> (16 - bits)) & ((1 << bits) - 1)) as c_int
}

#[inline]
fn round2<T>(x: T, shift: u8) -> T
where
    T: Add<Output = T> + From<u8> + Shl<u8, Output = T> + Shr<u8, Output = T>,
{
    (x + (T::from(1) << shift >> 1)) >> shift
}

fn row_seed(rows: usize, row_num: usize, data: &Rav1dFilmGrainData) -> [c_uint; 2] {
    let mut seed = [0; 2];
    for (i, seed) in seed.iter_mut().enumerate().take(rows) {
        *seed = data.seed;
        *seed ^= ((((row_num - i) * 37 + 178) & 0xFF) << 8) as c_uint;
        *seed ^= (((row_num - i) * 173 + 105) & 0xFF) as c_uint;
    }
    seed
}

fn generate_scaling(points: &[[u8; 2]]) -> [u8; 256] {
    let mut scaling = [0u8; 256];
    if points.is_empty() {
        return scaling;
    }
    scaling[..points[0][0] as usize].fill(points[0][1]);
    for ps in points.windows(2) {
        let bx = ps[0][0] as usize;
        let by = ps[0][1] as isize;
        let ex = ps[1][0] as usize;
        let ey = ps[1][1] as isize;
        let dx = ex - bx;
        let dy = ey - by;
        if dx == 0 {
            continue;
        }
        let delta = dy * ((0x10000 + (dx >> 1)) / dx) as isize;
        let mut d = 0x8000isize;
        for x in 0..dx {
            scaling[bx + x] = (by + (d >> 16)) as u8;
            d += delta;
        }
    }
    let last = points[points.len() - 1];
    let n = last[0] as usize;
    scaling[n..].fill(last[1]);
    scaling
}

fn generate_grain_y(buf: &mut GrainLut, data: &Rav1dFilmGrainData) {
    let mut seed = data.seed;
    let shift = 4 + data.grain_scale_shift;
    let grain_min = -128;
    let grain_max = 127;

    for row in &mut buf[..GRAIN_HEIGHT] {
        row[..GRAIN_WIDTH].fill_with(|| {
            let value = get_random_number(11, &mut seed);
            round2(dav1d_gaussian_sequence[value as usize], shift) as i8
        });
    }

    let ar_lag = data.ar_coeff_lag as usize & 3;
    for y in 0..GRAIN_HEIGHT - AR_PAD {
        for x in 0..GRAIN_WIDTH - 2 * AR_PAD {
            let mut coeff = &data.ar_coeffs_y[..];
            let mut sum = 0;
            for (dy, buf_row) in buf[y..][AR_PAD - ar_lag..=AR_PAD].iter().enumerate() {
                for (dx, &buf_val) in buf_row[x..][AR_PAD - ar_lag..=AR_PAD + ar_lag]
                    .iter()
                    .enumerate()
                {
                    if dx == ar_lag && dy == ar_lag {
                        break;
                    }
                    sum += coeff[0] as c_int * buf_val as c_int;
                    coeff = &coeff[1..];
                }
            }
            let buf_yx = &mut buf[y + AR_PAD][x + AR_PAD];
            let grain = *buf_yx as c_int + round2(sum, data.ar_coeff_shift);
            *buf_yx = iclip(grain, grain_min, grain_max) as i8;
        }
    }
}

fn generate_grain_uv(
    buf: &mut GrainLut,
    buf_y: &GrainLut,
    data: &Rav1dFilmGrainData,
    is_uv: bool,
    is_subx: bool,
    is_suby: bool,
) {
    let uv = is_uv as usize;
    let chroma_h = if is_suby {
        SUB_GRAIN_HEIGHT
    } else {
        GRAIN_HEIGHT
    };
    let chroma_w = if is_subx {
        SUB_GRAIN_WIDTH
    } else {
        GRAIN_WIDTH
    };
    let len_h = chroma_h - AR_PAD;
    let len_w = chroma_w - 2 * AR_PAD;

    let mut seed = data.seed ^ if is_uv { 0x49d8 } else { 0xb524 };
    let shift = 4 + data.grain_scale_shift;
    let grain_min = -128;
    let grain_max = 127;

    for row in &mut buf[..chroma_h] {
        row[..chroma_w].fill_with(|| {
            let value = get_random_number(11, &mut seed);
            round2(dav1d_gaussian_sequence[value as usize], shift) as i8
        });
    }

    let ar_lag = data.ar_coeff_lag as usize & 3;
    for y in 0..len_h {
        for x in 0..len_w {
            let mut coeff = &data.ar_coeffs_uv[uv][..];
            let mut sum = 0;
            for (dy, buf_row) in buf[y..][AR_PAD - ar_lag..=AR_PAD].iter().enumerate() {
                for (dx, &buf_val) in buf_row[x..][AR_PAD - ar_lag..=AR_PAD + ar_lag]
                    .iter()
                    .enumerate()
                {
                    if dx == ar_lag && dy == ar_lag {
                        let luma_y = (y << is_suby as usize) + AR_PAD;
                        let luma_x = (x << is_subx as usize) + AR_PAD;
                        let mut luma = 0;
                        for i in 0..1 + is_suby as usize {
                            for j in 0..1 + is_subx as usize {
                                luma += buf_y[luma_y + i][luma_x + j] as c_int;
                            }
                        }
                        luma = round2(luma, is_suby as u8 + is_subx as u8);
                        sum += luma * coeff[0] as c_int;
                        break;
                    }
                    sum += coeff[0] as c_int * buf_val as c_int;
                    coeff = &coeff[1..];
                }
            }
            let buf_yx = &mut buf[y + AR_PAD][x + AR_PAD];
            let grain = *buf_yx as c_int + round2(sum, data.ar_coeff_shift);
            *buf_yx = iclip(grain, grain_min, grain_max) as i8;
        }
    }
}

#[inline]
fn sample_lut(
    grain_lut: &GrainLut,
    offsets: &[[c_int; 2]; 2],
    is_subx: bool,
    is_suby: bool,
    is_bx: bool,
    is_by: bool,
    x: usize,
    y: usize,
) -> i32 {
    let [subx, suby, bx, by] = [is_subx, is_suby, is_bx, is_by].map(|it| it as usize);
    let randval = offsets[bx][by] as usize;
    let offx = 3 + (2 >> subx) * (3 + (randval >> 4));
    let offy = 3 + (2 >> suby) * (3 + (randval & 15));
    grain_lut[offy + y + (FG_BLOCK_SIZE >> suby) * by][offx + x + (FG_BLOCK_SIZE >> subx) * bx]
        as i32
}

fn fgy_32x32xn(
    dst_row: Rav1dPictureDataComponentOffset<'_>,
    src_row: Rav1dPictureDataComponentOffset<'_>,
    data: &Rav1dFilmGrainData,
    pw: usize,
    scaling: &[u8; 256],
    grain_lut: &GrainLut,
    bh: usize,
    row_num: usize,
) {
    let rows = 1 + (data.overlap_flag && row_num > 0) as usize;
    let grain_min = -128;
    let grain_max = 127;
    let (min_value, max_value) = if data.clip_to_restricted_range {
        (16, 235)
    } else {
        (0, 255)
    };
    let mut seed = row_seed(rows, row_num, data);
    let mut offsets: [[c_int; 2]; 2] = [[0; 2]; 2];

    for bx in (0..pw).step_by(FG_BLOCK_SIZE) {
        let bw = cmp::min(FG_BLOCK_SIZE, pw - bx);
        if data.overlap_flag && bx != 0 {
            for i in 0..rows {
                offsets[1][i] = offsets[0][i];
            }
        }
        for i in 0..rows {
            offsets[0][i] = get_random_number(8, &mut seed[i]);
        }
        let ystart = if data.overlap_flag && row_num != 0 {
            cmp::min(2, bh)
        } else {
            0
        };
        let xstart = if data.overlap_flag && bx != 0 {
            cmp::min(2, bw)
        } else {
            0
        };
        const W: [[c_int; 2]; 2] = [[27, 17], [17, 27]];

        let noise_y = |src: u8, grain: i32| -> u8 {
            let noise = round2(scaling[src as usize] as c_int * grain, data.scaling_shift);
            iclip(src as c_int + noise, min_value, max_value) as u8
        };

        for y in ystart..bh {
            let s_row = src_row + y as isize * src_row.pixel_stride::<BitDepth8>() + bx;
            let d_row = dst_row + y as isize * dst_row.pixel_stride::<BitDepth8>() + bx;
            let src = s_row.slice::<BitDepth8>(bw);
            let mut dst = d_row.slice_mut::<BitDepth8>(bw);

            for x in xstart..bw {
                let grain = sample_lut(grain_lut, &offsets, false, false, false, false, x, y);
                dst[x] = noise_y(src[x], grain);
            }
            for x in 0..xstart {
                let grain = sample_lut(grain_lut, &offsets, false, false, false, false, x, y);
                let old = sample_lut(grain_lut, &offsets, false, false, true, false, x, y);
                let grain = iclip(
                    round2(old * W[x][0] + grain * W[x][1], 5),
                    grain_min,
                    grain_max,
                );
                dst[x] = noise_y(src[x], grain);
            }
        }
        for y in 0..ystart {
            let s_row = src_row + y as isize * src_row.pixel_stride::<BitDepth8>() + bx;
            let d_row = dst_row + y as isize * dst_row.pixel_stride::<BitDepth8>() + bx;
            let src = s_row.slice::<BitDepth8>(bw);
            let mut dst = d_row.slice_mut::<BitDepth8>(bw);

            for x in xstart..bw {
                let grain = sample_lut(grain_lut, &offsets, false, false, false, false, x, y);
                let old = sample_lut(grain_lut, &offsets, false, false, false, true, x, y);
                let grain = iclip(
                    round2(old * W[y][0] + grain * W[y][1], 5),
                    grain_min,
                    grain_max,
                );
                dst[x] = noise_y(src[x], grain);
            }
            for x in 0..xstart {
                let top = sample_lut(grain_lut, &offsets, false, false, false, true, x, y);
                let old = sample_lut(grain_lut, &offsets, false, false, true, true, x, y);
                let top = iclip(
                    round2(old * W[x][0] + top * W[x][1], 5),
                    grain_min,
                    grain_max,
                );
                let grain = sample_lut(grain_lut, &offsets, false, false, false, false, x, y);
                let old = sample_lut(grain_lut, &offsets, false, false, true, false, x, y);
                let grain = iclip(
                    round2(old * W[x][0] + grain * W[x][1], 5),
                    grain_min,
                    grain_max,
                );
                let grain = iclip(
                    round2(top * W[y][0] + grain * W[y][1], 5),
                    grain_min,
                    grain_max,
                );
                dst[x] = noise_y(src[x], grain);
            }
        }
    }
}

fn fguv_32x32xn(
    dst_row: Rav1dPictureDataComponentOffset<'_>,
    src_row: Rav1dPictureDataComponentOffset<'_>,
    data: &Rav1dFilmGrainData,
    pw: usize,
    scaling: &[u8; 256],
    grain_lut: &GrainLut,
    bh: usize,
    row_num: usize,
    luma_row: Rav1dPictureDataComponentOffset<'_>,
    is_uv: bool,
    is_id: bool,
    is_sx: bool,
    is_sy: bool,
) {
    let [uv, sx, sy] = [is_uv, is_sx, is_sy].map(|it| it as usize);
    let rows = 1 + (data.overlap_flag && row_num > 0) as usize;
    let grain_min = -128;
    let grain_max = 127;
    let (min_value, max_value) = if data.clip_to_restricted_range {
        (16, if is_id { 235 } else { 240 })
    } else {
        (0, 255)
    };
    let mut seed = row_seed(rows, row_num, data);
    let mut offsets: [[c_int; 2]; 2] = [[0; 2]; 2];
    let bd = BitDepth8::from_c(255);

    for bx in (0..pw).step_by(FG_BLOCK_SIZE >> sx) {
        let bw = cmp::min(FG_BLOCK_SIZE >> sx, pw - bx);
        if data.overlap_flag && bx != 0 {
            for i in 0..rows {
                offsets[1][i] = offsets[0][i];
            }
        }
        for i in 0..rows {
            offsets[0][i] = get_random_number(8, &mut seed[i]);
        }
        let ystart = if data.overlap_flag && row_num != 0 {
            cmp::min(2 >> sy, bh)
        } else {
            0
        };
        let xstart = if data.overlap_flag && bx != 0 {
            cmp::min(2 >> sx, bw)
        } else {
            0
        };
        const W: [[[c_int; 2]; 2]; 2] = [[[27, 17], [17, 27]], [[23, 22], [0; 2]]];

        let noise_uv = |src: u8, grain: i32, luma: &[u8]| -> u8 {
            let mut avg = luma[0];
            if is_sx {
                avg = ((avg as c_int + luma[1] as c_int + 1) >> 1) as u8;
            }
            let mut val = avg as c_int;
            if !data.chroma_scaling_from_luma {
                let combined =
                    avg as c_int * data.uv_luma_mult[uv] + src as c_int * data.uv_mult[uv];
                val = bd
                    .iclip_pixel((combined >> 6) + data.uv_offset[uv])
                    .as_::<c_int>();
            }
            let noise = round2(
                scaling[val as usize & 255] as c_int * grain,
                data.scaling_shift,
            );
            iclip(src as c_int + noise, min_value, max_value) as u8
        };

        for y in ystart..bh {
            let l_row =
                luma_row + ((y << sy) as isize * luma_row.pixel_stride::<BitDepth8>()) + (bx << sx);
            let s_row = src_row + y as isize * src_row.pixel_stride::<BitDepth8>() + bx;
            let d_row = dst_row + y as isize * dst_row.pixel_stride::<BitDepth8>() + bx;
            let luma = l_row.slice::<BitDepth8>(bw << sx);
            let src = s_row.slice::<BitDepth8>(bw);
            let mut dst = d_row.slice_mut::<BitDepth8>(bw);

            for x in xstart..bw {
                let grain = sample_lut(grain_lut, &offsets, is_sx, is_sy, false, false, x, y);
                dst[x] = noise_uv(src[x], grain, &luma[x << sx..]);
            }
            for x in 0..xstart {
                let grain = sample_lut(grain_lut, &offsets, is_sx, is_sy, false, false, x, y);
                let old = sample_lut(grain_lut, &offsets, is_sx, is_sy, true, false, x, y);
                let grain = iclip(
                    round2(old * W[sx][x][0] + grain * W[sx][x][1], 5),
                    grain_min,
                    grain_max,
                );
                dst[x] = noise_uv(src[x], grain, &luma[x << sx..]);
            }
        }
        for y in 0..ystart {
            let l_row =
                luma_row + ((y << sy) as isize * luma_row.pixel_stride::<BitDepth8>()) + (bx << sx);
            let s_row = src_row + y as isize * src_row.pixel_stride::<BitDepth8>() + bx;
            let d_row = dst_row + y as isize * dst_row.pixel_stride::<BitDepth8>() + bx;
            let luma = l_row.slice::<BitDepth8>(bw << sx);
            let src = s_row.slice::<BitDepth8>(bw);
            let mut dst = d_row.slice_mut::<BitDepth8>(bw);

            for x in xstart..bw {
                let grain = sample_lut(grain_lut, &offsets, is_sx, is_sy, false, false, x, y);
                let old = sample_lut(grain_lut, &offsets, is_sx, is_sy, false, true, x, y);
                let grain = iclip(
                    round2(old * W[sy][y][0] + grain * W[sy][y][1], 5),
                    grain_min,
                    grain_max,
                );
                dst[x] = noise_uv(src[x], grain, &luma[x << sx..]);
            }
            for x in 0..xstart {
                let top = sample_lut(grain_lut, &offsets, is_sx, is_sy, false, true, x, y);
                let old = sample_lut(grain_lut, &offsets, is_sx, is_sy, true, true, x, y);
                let top = iclip(
                    round2(old * W[sx][x][0] + top * W[sx][x][1], 5),
                    grain_min,
                    grain_max,
                );
                let grain = sample_lut(grain_lut, &offsets, is_sx, is_sy, false, false, x, y);
                let old = sample_lut(grain_lut, &offsets, is_sx, is_sy, true, false, x, y);
                let grain = iclip(
                    round2(old * W[sx][x][0] + grain * W[sx][x][1], 5),
                    grain_min,
                    grain_max,
                );
                let grain = iclip(
                    round2(top * W[sy][y][0] + grain * W[sy][y][1], 5),
                    grain_min,
                    grain_max,
                );
                dst[x] = noise_uv(src[x], grain, &luma[x << sx..]);
            }
        }
    }
}

pub(crate) fn apply_grain(input: &Rav1dPicture) -> Rav1dResult<Rav1dPicture> {
    let mut out = Rav1dPicture::default();
    rav1d_picture_alloc_copy(&mut out, input.p.w, input)?;

    let mut grain = Box::<GrainState>::default();
    let seq_hdr = input.seq_hdr.as_ref().unwrap();
    let frame_hdr = input.frame_hdr.as_ref().unwrap();
    let data = &frame_hdr.film_grain.data;

    let [lut_y, lut_u, lut_v] = &mut grain.grain_lut;
    generate_grain_y(lut_y, data);
    if let Ok(layout) = Rav1dPixelLayoutSubSampled::try_from(input.p.layout) {
        let is_subx = layout != Rav1dPixelLayoutSubSampled::I444;
        let is_suby = layout == Rav1dPixelLayoutSubSampled::I420;
        if data.num_uv_points[0] != 0 || data.chroma_scaling_from_luma {
            generate_grain_uv(lut_u, lut_y, data, false, is_subx, is_suby);
        }
        if data.num_uv_points[1] != 0 || data.chroma_scaling_from_luma {
            generate_grain_uv(lut_v, lut_y, data, true, is_subx, is_suby);
        }
    }

    grain.scaling[0] = generate_scaling(&data.y_points[..data.num_y_points as usize]);
    grain.scaling[1] = generate_scaling(&data.uv_points[0][..data.num_uv_points[0] as usize]);
    grain.scaling[2] = generate_scaling(&data.uv_points[1][..data.num_uv_points[1] as usize]);

    let has_chroma = input.p.layout != Rav1dPixelLayout::I400 && !data.chroma_scaling_from_luma;
    let num_points = [
        data.num_y_points,
        data.num_uv_points[0],
        data.num_uv_points[1],
    ];
    let in_data = &input.data.as_ref().unwrap().data;
    let out_data = &out.data.as_ref().unwrap().data;
    for i in 0..3 {
        if (i == 0 || has_chroma) && num_points[i] == 0 {
            out_data[i]
                .data
                .borrow_all_mut()
                .copy_from_slice(&in_data[i].data.borrow_all());
        }
    }

    let w = out.p.w as usize;
    let h = out.p.h as usize;
    let ss_y = (input.p.layout == Rav1dPixelLayout::I420) as usize;
    let ss_x = (input.p.layout != Rav1dPixelLayout::I444) as usize;
    let cpw = (w + ss_x) >> ss_x;
    let is_id = seq_hdr.mtrx == Rav1dMatrixCoefficients::IDENTITY;
    let rows = h.div_ceil(FG_BLOCK_SIZE);

    for row in 0..rows {
        let row_y = row * FG_BLOCK_SIZE;
        if data.num_y_points != 0 {
            let bh = cmp::min(h - row_y, FG_BLOCK_SIZE);
            let dst = out_data[0].with_offset::<BitDepth8>()
                + row_y as isize * out_data[0].pixel_stride::<BitDepth8>();
            let src = in_data[0].with_offset::<BitDepth8>()
                + row_y as isize * in_data[0].pixel_stride::<BitDepth8>();
            fgy_32x32xn(
                dst,
                src,
                data,
                w,
                &grain.scaling[0],
                &grain.grain_lut[0],
                bh,
                row,
            );
        }

        if input.p.layout == Rav1dPixelLayout::I400
            || (data.num_uv_points[0] == 0
                && data.num_uv_points[1] == 0
                && !data.chroma_scaling_from_luma)
        {
            continue;
        }

        let bh = (cmp::min(h - row_y, FG_BLOCK_SIZE) + ss_y) >> ss_y;
        if w & ss_x != 0 {
            let luma = in_data[0].with_offset::<BitDepth8>()
                + row_y as isize * in_data[0].pixel_stride::<BitDepth8>();
            for y in 0..bh {
                let luma = luma + (y as isize * (luma.pixel_stride::<BitDepth8>() << ss_y));
                let mut padding = (luma + (w - 1)).slice_mut::<BitDepth8>(2);
                padding[1] = padding[0];
            }
        }

        let is_sx = ss_x != 0;
        let is_sy = ss_y != 0;
        let luma_row = in_data[0].with_offset::<BitDepth8>()
            + row_y as isize * in_data[0].pixel_stride::<BitDepth8>();
        let row_uv = (row_y >> ss_y) as isize;
        for pl in 0..2 {
            let scaling = if data.chroma_scaling_from_luma {
                &grain.scaling[0]
            } else if data.num_uv_points[pl] != 0 {
                &grain.scaling[1 + pl]
            } else {
                continue;
            };
            let dst = out_data[1 + pl].with_offset::<BitDepth8>()
                + row_uv * out_data[1 + pl].pixel_stride::<BitDepth8>();
            let src = in_data[1 + pl].with_offset::<BitDepth8>()
                + row_uv * in_data[1 + pl].pixel_stride::<BitDepth8>();
            fguv_32x32xn(
                dst,
                src,
                data,
                cpw,
                scaling,
                &grain.grain_lut[1 + pl],
                bh,
                row,
                luma_row,
                pl != 0,
                is_id,
                is_sx,
                is_sy,
            );
        }
    }

    Ok(out)
}
