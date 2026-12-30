//! Constrained Directional Enhancement Filter (CDEF, 8-bit safe Rust).
//! Adapted from rav1d (BSD-2-Clause; see `LICENSE.rav1d`).
use std::cmp;
use std::ffi::{c_int, c_uint};

use crate::align::AlignedVec64;
use crate::bitdepth::{AsPrimitive, BitDepth, LeftPixelRow2px};
use crate::compat::bitflags;
use crate::compat::intops::{apply_sign, iclip};
use crate::compat::pic_or_buf::PicOrBuf;
use crate::compat::strided::{Strided as _, WithStride};
use crate::compat::with_offset::WithOffset;
use crate::disjoint_mut::DisjointMut;
use crate::picture::Rav1dPictureDataComponentOffset;
use crate::tables::DAV1D_CDEF_DIRECTIONS;

pub type CdefTop<'a> = WithOffset<&'a DisjointMut<AlignedVec64<u8>>>;
pub type CdefBottom<'a> = WithOffset<PicOrBuf<'a, AlignedVec64<u8>>>;

#[derive(Clone, Copy)]
pub struct CdefFn {
    w: usize,
    h: usize,
}

impl CdefFn {
    pub fn call<BD: BitDepth>(
        &self,
        dst: Rav1dPictureDataComponentOffset,
        left: &[LeftPixelRow2px<BD::Pixel>; 8],
        top: CdefTop,
        bottom: CdefBottom,
        pri_strength: c_int,
        sec_strength: u8,
        dir: c_int,
        damping: u8,
        edges: CdefEdgeFlags,
        bd: BD,
    ) {
        cdef_filter_block_rust::<BD>(
            dst,
            left,
            top,
            bottom,
            pri_strength,
            sec_strength as c_int,
            dir,
            damping as c_int,
            self.w,
            self.h,
            edges,
            bd,
        );
    }
}

#[derive(Clone, Copy)]
pub struct CdefDirFn;

impl CdefDirFn {
    pub fn call<BD: BitDepth>(
        &self,
        dst: Rav1dPictureDataComponentOffset,
        variance: &mut c_uint,
        bd: BD,
    ) -> c_int {
        cdef_find_dir_rust::<BD>(dst, variance, bd)
    }
}

pub struct Rav1dCdefDSPContext {
    pub dir: CdefDirFn,
    pub fb: [CdefFn; 3],
}

impl Rav1dCdefDSPContext {
    pub const fn new() -> Self {
        Self {
            dir: CdefDirFn,
            fb: [
                CdefFn { w: 8, h: 8 },
                CdefFn { w: 4, h: 8 },
                CdefFn { w: 4, h: 4 },
            ],
        }
    }
}

impl Default for Rav1dCdefDSPContext {
    fn default() -> Self {
        Self::new()
    }
}

bitflags! {
    #[repr(transparent)]
    #[derive(Clone, Copy)]
    pub struct CdefEdgeFlags: u32 {
        const HAVE_LEFT = 1 << 0;
        const HAVE_RIGHT = 1 << 1;
        const HAVE_TOP = 1 << 2;
        const HAVE_BOTTOM = 1 << 3;
    }
}

#[inline]
pub fn constrain(diff: c_int, threshold: c_int, shift: c_int) -> c_int {
    let adiff = diff.abs();
    apply_sign(
        cmp::min(adiff, cmp::max(0, threshold - (adiff >> shift))),
        diff,
    )
}

const TMP_STRIDE: usize = 12;

#[inline]
pub fn fill(tmp: &mut [i16], w: usize, h: usize) {
    // Use a value that's a large positive number when interpreted as unsigned,
    // and a large negative number when interpreted as signed.
    for y in 0..h {
        tmp[y * TMP_STRIDE..][..w].fill(i16::MIN);
    }
}

#[expect(clippy::eq_op, reason = "easier to reason about")]
fn padding<BD: BitDepth>(
    tmp: &mut [i16; TMP_STRIDE * TMP_STRIDE],
    src: Rav1dPictureDataComponentOffset,
    left: &[LeftPixelRow2px<BD::Pixel>; 8],
    top: CdefTop,
    bottom: CdefBottom,
    w: usize,
    h: usize,
    edges: CdefEdgeFlags,
) {
    let top = top - 2_usize;
    let bottom = bottom - 2_usize;
    let stride = src.pixel_stride::<BD>();

    // Fill extended input buffer.
    let mut x_start = 2 - 2;
    let mut x_end = w + 2 + 2;
    let mut y_start = 2 - 2;
    let mut y_end = h + 2 + 2;
    if !edges.contains(CdefEdgeFlags::HAVE_TOP) {
        fill(tmp, w + 4, 2);
        y_start += 2;
    }
    if !edges.contains(CdefEdgeFlags::HAVE_BOTTOM) {
        fill(&mut tmp[(h + 2) * TMP_STRIDE..], w + 4, 2);
        y_end -= 2;
    }
    if !edges.contains(CdefEdgeFlags::HAVE_LEFT) {
        fill(&mut tmp[y_start * TMP_STRIDE..], 2, y_end - y_start);
        x_start += 2;
    }
    if !edges.contains(CdefEdgeFlags::HAVE_RIGHT) {
        fill(&mut tmp[y_start * TMP_STRIDE + w + 2..], 2, y_end - y_start);
        x_end -= 2;
    }

    for (i, y) in (y_start..2).enumerate() {
        let top = top + i as isize * stride;
        let top = top.data.slice_as::<BD, _>((top.offset.., ..x_end));
        for x in x_start..x_end {
            tmp[x + y * TMP_STRIDE] = top[x].as_::<i16>();
        }
    }
    for y in 0..h {
        for x in x_start..2 {
            tmp[x + (y + 2) * TMP_STRIDE] = left[y][x].as_::<i16>();
        }
    }
    if BD::BITDEPTH == 8 {
        let plane = src.data.borrow_all();
        let mut row_off = src.offset;
        let len = x_end - 2;
        for y in 0..h {
            let dst_row = &mut tmp[(y + 2) * TMP_STRIDE + 2..][..len];
            let src_row = &plane[row_off..row_off + len];
            for x in 0..len {
                dst_row[x] = i16::from(src_row[x]);
            }
            row_off = row_off.wrapping_add_signed(stride);
        }
    } else {
        for y in 0..h {
            let tmp = &mut tmp[(y + 2) * TMP_STRIDE..];
            let src = src + (y as isize * stride);
            let src = &*src.slice::<BD>(x_end - 2);
            for x in 2..x_end {
                tmp[x] = src[x - 2].as_::<i16>();
            }
        }
    }
    for (i, y) in (h + 2..y_end).enumerate() {
        let tmp = &mut tmp[y * TMP_STRIDE..];
        let bottom = bottom + i as isize * stride;
        // This is a fallback `fn`, so perf is not as important here, so an extra branch
        // here should be okay.
        let bottom = match bottom.data {
            PicOrBuf::Pic(pic) => &*pic.slice::<BD, _>((bottom.offset.., ..x_end)),
            PicOrBuf::Buf(buf) => &*buf.slice_as::<BD, _>((bottom.offset.., ..x_end)),
        };
        for x in x_start..x_end {
            tmp[x] = bottom[x].as_::<i16>();
        }
    }
}

#[inline(never)]
fn cdef_filter_block_rust<BD: BitDepth>(
    dst: Rav1dPictureDataComponentOffset,
    left: &[LeftPixelRow2px<BD::Pixel>; 8],
    top: CdefTop,
    bottom: CdefBottom,
    pri_strength: c_int,
    sec_strength: c_int,
    dir: c_int,
    damping: c_int,
    w: usize,
    h: usize,
    edges: CdefEdgeFlags,
    bd: BD,
) {
    let dir = dir as usize;

    assert!((w == 4 || w == 8) && (h == 4 || h == 8));
    if BD::BITDEPTH == 8 {
        let mut tmp = [i16::MIN; TMP_STRIDE * TMP_STRIDE];
        let stride = dst.stride();
        let x_start = if edges.contains(CdefEdgeFlags::HAVE_LEFT) {
            0
        } else {
            2
        };
        let x_end = w + if edges.contains(CdefEdgeFlags::HAVE_RIGHT) {
            4
        } else {
            2
        };

        let mut plane = dst.data.borrow_all_mut();

        if edges.contains(CdefEdgeFlags::HAVE_TOP) {
            let top_buf = top.data.borrow_all();
            let top_len = x_end - x_start;
            let mut row_off = top.offset.wrapping_add_signed(x_start as isize - 2);
            for y in 0..2 {
                let dst_row = &mut tmp[y * TMP_STRIDE + x_start..][..top_len];
                let src_row = &top_buf[row_off..row_off + top_len];
                for x in 0..top_len {
                    dst_row[x] = i16::from(src_row[x]);
                }
                row_off = row_off.wrapping_add_signed(stride);
            }
        }
        if edges.contains(CdefEdgeFlags::HAVE_LEFT) {
            for y in 0..h {
                tmp[(y + 2) * TMP_STRIDE] = left[y][0].as_::<i16>();
                tmp[(y + 2) * TMP_STRIDE + 1] = left[y][1].as_::<i16>();
            }
        }
        {
            let len = x_end - 2;
            let mut row_off = dst.offset;
            for y in 0..h {
                let dst_row = &mut tmp[(y + 2) * TMP_STRIDE + 2..][..len];
                let src_row = &plane[row_off..row_off + len];
                for x in 0..len {
                    dst_row[x] = i16::from(src_row[x]);
                }
                row_off = row_off.wrapping_add_signed(stride);
            }
        }
        if edges.contains(CdefEdgeFlags::HAVE_BOTTOM) {
            let bot_len = x_end - x_start;
            let row_off = bottom.offset.wrapping_add_signed(x_start as isize - 2);
            let copy_bot = |src: &[u8], tmp: &mut [i16; TMP_STRIDE * TMP_STRIDE]| {
                let mut off = row_off;
                for y in h + 2..h + 4 {
                    let dst_row = &mut tmp[y * TMP_STRIDE + x_start..][..bot_len];
                    let src_row = &src[off..off + bot_len];
                    for x in 0..bot_len {
                        dst_row[x] = i16::from(src_row[x]);
                    }
                    off = off.wrapping_add_signed(stride);
                }
            };
            match bottom.data {
                PicOrBuf::Pic(pic) if pic.ref_eq(dst.data) => {
                    copy_bot(&plane, &mut tmp);
                }
                PicOrBuf::Pic(pic) => {
                    let b = pic.borrow_all();
                    copy_bot(&b, &mut tmp);
                }
                PicOrBuf::Buf(buf) => {
                    let b = buf.borrow_all();
                    copy_bot(&b, &mut tmp);
                }
            }
        }

        crate::simd::cdef_filter_block_8bit(
            &mut plane,
            dst.offset,
            stride,
            &tmp,
            pri_strength,
            sec_strength,
            dir,
            damping,
            w,
            h,
        );
        return;
    }

    let mut tmp = [0; TMP_STRIDE * TMP_STRIDE]; // `12 * 12` is the maximum value of `TMP_STRIDE * (h + 4)`.

    padding::<BD>(&mut tmp, dst, left, top, bottom, w, h, edges);

    let tmp = tmp;
    let tmp_offset = 2 * TMP_STRIDE + 2;
    let tmp_index = |x: usize, offset: isize| (x + tmp_offset).wrapping_add_signed(offset);

    let dst = |y| {
        let dst = dst + (y as isize * dst.pixel_stride::<BD>());
        dst.slice_mut::<BD>(w)
    };

    if pri_strength != 0 {
        let bitdepth_min_8 = bd.bitdepth() - 8;
        let pri_tap = 4 - (pri_strength >> bitdepth_min_8 & 1);
        let pri_shift = cmp::max(0, damping - pri_strength.ilog2() as c_int);
        if sec_strength != 0 {
            let sec_shift = damping - sec_strength.ilog2() as c_int;
            for y in 0..h {
                let tmp = &tmp[y * TMP_STRIDE..];
                let dst = &mut *dst(y);
                for x in 0..w {
                    let px = dst[x].as_::<c_int>();
                    let mut sum = 0;
                    let mut max = px;
                    let mut min = px;
                    let mut pri_tap_k = pri_tap;
                    for k in 0..2 {
                        let off1 = DAV1D_CDEF_DIRECTIONS[dir + 2][k] as isize; // dir
                        let p0 = tmp[tmp_index(x, off1)] as c_int;
                        let p1 = tmp[tmp_index(x, -off1)] as c_int;
                        sum += pri_tap_k * constrain(p0 - px, pri_strength, pri_shift);
                        sum += pri_tap_k * constrain(p1 - px, pri_strength, pri_shift);
                        // If `pri_tap_k == 4`, then it becomes 2, else it remains 3.
                        pri_tap_k = pri_tap_k & 3 | 2;
                        min = cmp::min(p0 as c_uint, min as c_uint) as c_int;
                        max = cmp::max(p0, max);
                        min = cmp::min(p1 as c_uint, min as c_uint) as c_int;
                        max = cmp::max(p1, max);
                        let off2 = DAV1D_CDEF_DIRECTIONS[dir + 4][k] as isize;
                        let off3 = DAV1D_CDEF_DIRECTIONS[dir + 0][k] as isize;
                        let s0 = tmp[tmp_index(x, off2)] as c_int;
                        let s1 = tmp[tmp_index(x, -off2)] as c_int;
                        let s2 = tmp[tmp_index(x, off3)] as c_int;
                        let s3 = tmp[tmp_index(x, -off3)] as c_int;
                        // `sec_tap` starts at 2 and becomes 1.
                        let sec_tap = 2 - k as c_int;
                        sum += sec_tap * constrain(s0 - px, sec_strength, sec_shift);
                        sum += sec_tap * constrain(s1 - px, sec_strength, sec_shift);
                        sum += sec_tap * constrain(s2 - px, sec_strength, sec_shift);
                        sum += sec_tap * constrain(s3 - px, sec_strength, sec_shift);
                        min = cmp::min(s0 as c_uint, min as c_uint) as c_int;
                        max = cmp::max(s0, max);
                        min = cmp::min(s1 as c_uint, min as c_uint) as c_int;
                        max = cmp::max(s1, max);
                        min = cmp::min(s2 as c_uint, min as c_uint) as c_int;
                        max = cmp::max(s2, max);
                        min = cmp::min(s3 as c_uint, min as c_uint) as c_int;
                        max = cmp::max(s3, max);
                    }
                    dst[x] = iclip(px + (sum - (sum < 0) as c_int + 8 >> 4), min, max)
                        .as_::<BD::Pixel>();
                }
            }
        } else {
            // pri_strength only
            for y in 0..h {
                let tmp = &tmp[y * TMP_STRIDE..];
                let dst = &mut *dst(y);
                for x in 0..w {
                    let px = dst[x].as_::<c_int>();
                    let mut sum = 0;
                    let mut pri_tap_k = pri_tap;
                    for k in 0..2 {
                        let off = DAV1D_CDEF_DIRECTIONS[dir + 2][k] as isize;
                        let p0 = tmp[tmp_index(x, off)] as c_int;
                        let p1 = tmp[tmp_index(x, -off)] as c_int;
                        sum += pri_tap_k * constrain(p0 - px, pri_strength, pri_shift);
                        sum += pri_tap_k * constrain(p1 - px, pri_strength, pri_shift);
                        pri_tap_k = pri_tap_k & 3 | 2;
                    }
                    dst[x] = (px + (sum - (sum < 0) as c_int + 8 >> 4)).as_::<BD::Pixel>();
                }
            }
        }
    } else {
        // sec_strength only
        let sec_shift = damping - sec_strength.ilog2() as c_int;
        for y in 0..h {
            let tmp = &tmp[y * TMP_STRIDE..];
            let dst = &mut *dst(y);
            for x in 0..w {
                let px = dst[x].as_::<c_int>();
                let mut sum = 0;
                for k in 0..2 {
                    let off1 = DAV1D_CDEF_DIRECTIONS[dir + 4][k] as isize;
                    let off2 = DAV1D_CDEF_DIRECTIONS[dir + 0][k] as isize;
                    let s0 = tmp[tmp_index(x, off1)] as c_int;
                    let s1 = tmp[tmp_index(x, -off1)] as c_int;
                    let s2 = tmp[tmp_index(x, off2)] as c_int;
                    let s3 = tmp[tmp_index(x, -off2)] as c_int;
                    let sec_tap = 2 - k as c_int;
                    sum += sec_tap * constrain(s0 - px, sec_strength, sec_shift);
                    sum += sec_tap * constrain(s1 - px, sec_strength, sec_shift);
                    sum += sec_tap * constrain(s2 - px, sec_strength, sec_shift);
                    sum += sec_tap * constrain(s3 - px, sec_strength, sec_shift);
                }
                dst[x] = (px + (sum - (sum < 0) as c_int + 8 >> 4)).as_::<BD::Pixel>();
            }
        }
    };
}

/// # Safety
///
/// Must be called by [`cdef::Fn::call`].
fn cdef_find_dir_rust<BD: BitDepth>(
    img: Rav1dPictureDataComponentOffset,
    variance: &mut c_uint,
    bd: BD,
) -> c_int {
    if BD::BITDEPTH == 8 {
        let plane = img.data.borrow_all();
        return crate::simd::cdef_find_dir_8bit(&plane, img.offset, img.stride(), variance);
    }
    let bitdepth_min_8 = bd.bitdepth() - 8;
    let mut partial_sum_hv = [[0; 8]; 2];
    let mut partial_sum_diag = [[0; 15]; 2];
    let mut partial_sum_alt = [[0; 11]; 4];

    let (w, h) = (8, 8);
    for y in 0..h {
        let img = img + (y as isize * img.pixel_stride::<BD>());
        let img = &*img.slice::<BD>(w);
        for x in 0..w {
            let px = (img[x].as_::<c_int>() >> bitdepth_min_8) - 128;

            partial_sum_diag[0][y + x] += px;
            partial_sum_alt[0][y + (x >> 1)] += px;
            partial_sum_hv[0][y] += px;
            partial_sum_alt[1][3 + y - (x >> 1)] += px;
            partial_sum_diag[1][7 + y - x] += px;
            partial_sum_alt[2][3 - (y >> 1) + x] += px;
            partial_sum_hv[1][x] += px;
            partial_sum_alt[3][(y >> 1) + x] += px;
        }
    }

    let mut cost = [0; 8];
    for n in 0..8 {
        cost[2] += (partial_sum_hv[0][n] * partial_sum_hv[0][n]) as c_uint;
        cost[6] += (partial_sum_hv[1][n] * partial_sum_hv[1][n]) as c_uint;
    }
    cost[2] *= 105;
    cost[6] *= 105;

    static DIV_TABLE: [u16; 7] = [840, 420, 280, 210, 168, 140, 120];
    for n in 0..7 {
        let d = DIV_TABLE[n] as c_int;
        cost[0] += ((partial_sum_diag[0][n] * partial_sum_diag[0][n]
            + partial_sum_diag[0][14 - n] * partial_sum_diag[0][14 - n])
            * d) as c_uint;
        cost[4] += ((partial_sum_diag[1][n] * partial_sum_diag[1][n]
            + partial_sum_diag[1][14 - n] * partial_sum_diag[1][14 - n])
            * d) as c_uint;
    }
    cost[0] += (partial_sum_diag[0][7] * partial_sum_diag[0][7] * 105) as c_uint;
    cost[4] += (partial_sum_diag[1][7] * partial_sum_diag[1][7] * 105) as c_uint;

    for n in 0..4 {
        let cost_ptr = &mut cost[n * 2 + 1];
        for m in 0..5 {
            *cost_ptr += (partial_sum_alt[n][3 + m] * partial_sum_alt[n][3 + m]) as c_uint;
        }
        *cost_ptr *= 105;
        for m in 0..3 {
            let d = DIV_TABLE[2 * m + 1] as c_int;
            *cost_ptr += ((partial_sum_alt[n][m] * partial_sum_alt[n][m]
                + partial_sum_alt[n][10 - m] * partial_sum_alt[n][10 - m])
                * d) as c_uint;
        }
    }

    let mut best_dir = 0;
    let mut best_cost = cost[0];
    for n in 0..8 {
        if cost[n] > best_cost {
            best_cost = cost[n];
            best_dir = n;
        }
    }

    *variance = (best_cost - cost[best_dir ^ 4]) >> 10;
    best_dir as c_int
}
