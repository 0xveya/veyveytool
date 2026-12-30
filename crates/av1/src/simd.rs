//! Checked SIMD entry points for hot 8-bit AV1 kernels (AVX2 / SSE4.1 / SSSE3 /
//! SSE2 on x86-64, with fast portable scalar fallbacks everywhere).
//!
//! This is the only module in `av1` that permits `unsafe` code. Every public
//! function validates slice bounds and preconditions in safe Rust before
//! dispatching to `std::arch` intrinsics, and every `unsafe` block documents
//! why its invariants hold.
use std::cmp;

use super::msac::{MsacContext, ctx_norm, msac_decode_symbol_adapt_scalar};
use super::tables::DAV1D_CDEF_DIRECTIONS;

const EC_WIN_SIZE: usize = std::mem::size_of::<usize>() << 3;
const CDEF_TMP_STRIDE: usize = 12;

// ============================================================================
// MSAC symbol decode (SSE2 on x86-64)
// ============================================================================

#[inline(always)]
pub(crate) fn msac_decode_symbol_adapt4(s: &mut MsacContext, cdf: &mut [u16], n_symbols: u8) -> u8 {
    #[cfg(target_arch = "x86_64")]
    {
        if cdf.len() >= 4 && n_symbols < 4 {
            // SAFETY: x86-64 guarantees SSE2; `cdf.len() >= 4` and `n_symbols < 4`
            // verified above so the 8-byte load/store is strictly in bounds.
            return unsafe { x86::msac_decode_symbol_adapt4_sse2(s, cdf, n_symbols) };
        }
    }
    msac_decode_symbol_adapt_scalar(s, cdf, n_symbols)
}

#[inline(always)]
pub(crate) fn msac_decode_symbol_adapt8(s: &mut MsacContext, cdf: &mut [u16], n_symbols: u8) -> u8 {
    #[cfg(target_arch = "x86_64")]
    {
        if cdf.len() >= 8 && n_symbols < 8 {
            // SAFETY: x86-64 guarantees SSE2; `cdf.len() >= 8` and `n_symbols < 8`
            // verified above so the 16-byte load/store is strictly in bounds.
            return unsafe { x86::msac_decode_symbol_adapt8_sse2(s, cdf, n_symbols) };
        }
    }
    msac_decode_symbol_adapt_scalar(s, cdf, n_symbols)
}

#[inline(always)]
pub(crate) fn msac_decode_symbol_adapt16(
    s: &mut MsacContext,
    cdf: &mut [u16],
    n_symbols: u8,
) -> u8 {
    #[cfg(target_arch = "x86_64")]
    {
        if cdf.len() >= 16 && n_symbols < 16 {
            // SAFETY: x86-64 guarantees SSE2; `cdf.len() >= 16` and `n_symbols < 16`
            // verified above so the 32-byte load/store is strictly in bounds.
            return unsafe { x86::msac_decode_symbol_adapt16_sse2(s, cdf, n_symbols) };
        }
    }
    msac_decode_symbol_adapt_scalar(s, cdf, n_symbols)
}

// ============================================================================
// CDEF filter & direction (SSE4.1 on x86-64 + fast single-borrow scalar)
// ============================================================================

fn check_rect_bounds(len: usize, off: usize, stride: isize, w: usize, h: usize) -> bool {
    if w == 0 || h == 0 {
        return true;
    }
    let first_start = off;
    let Some(first_end) = first_start.checked_add(w) else {
        return false;
    };
    if first_end > len {
        return false;
    }
    if h == 1 {
        return true;
    }
    let Some(delta) = (h as isize - 1).checked_mul(stride) else {
        return false;
    };
    let Some(last_start) = off.checked_add_signed(delta) else {
        return false;
    };
    let Some(last_end) = last_start.checked_add(w) else {
        return false;
    };
    last_end <= len
}

#[inline]
pub(crate) fn cdef_filter_block_8bit(
    dst: &mut [u8],
    dst_off: usize,
    dst_stride: isize,
    tmp: &[i16; CDEF_TMP_STRIDE * CDEF_TMP_STRIDE],
    pri_strength: i32,
    sec_strength: i32,
    dir: usize,
    damping: i32,
    w: usize,
    h: usize,
) {
    assert!((w == 4 || w == 8) && (h == 4 || h == 8));
    assert!(dir < 8);
    assert!(check_rect_bounds(dst.len(), dst_off, dst_stride, w, h));

    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("sse4.1") {
        // SAFETY: SSE4.1 verified at runtime; `w in {4, 8}`, `h in {4, 8}`,
        // `dir < 8`, `tmp` has length 144, and `dst` bounds for all `h` rows
        // of width `w` were verified above.
        unsafe {
            x86::cdef_filter_block_sse41(
                dst,
                dst_off,
                dst_stride,
                tmp,
                pri_strength,
                sec_strength,
                dir,
                damping,
                w,
                h,
            );
        }
        return;
    }

    cdef_filter_block_scalar(
        dst,
        dst_off,
        dst_stride,
        tmp,
        pri_strength,
        sec_strength,
        dir,
        damping,
        w,
        h,
    );
}

#[inline(always)]
fn cdef_constrain(diff: i32, threshold: i32, shift: i32) -> i32 {
    let adiff = diff.abs();
    let val = cmp::min(adiff, cmp::max(0, threshold - (adiff >> shift)));
    if diff < 0 { -val } else { val }
}

pub(crate) fn cdef_filter_block_scalar(
    dst: &mut [u8],
    dst_off: usize,
    dst_stride: isize,
    tmp: &[i16; CDEF_TMP_STRIDE * CDEF_TMP_STRIDE],
    pri_strength: i32,
    sec_strength: i32,
    dir: usize,
    damping: i32,
    w: usize,
    h: usize,
) {
    let tmp_offset = 2 * CDEF_TMP_STRIDE + 2;
    let mut row_off = dst_off;
    if pri_strength != 0 {
        let pri_tap = 4 - (pri_strength & 1);
        let pri_shift = cmp::max(0, damping - pri_strength.ilog2() as i32);
        if sec_strength != 0 {
            let sec_shift = damping - sec_strength.ilog2() as i32;
            for y in 0..h {
                let trow = &tmp[y * CDEF_TMP_STRIDE..];
                let drow = &mut dst[row_off..row_off + w];
                for x in 0..w {
                    let px = i32::from(drow[x]);
                    let mut sum = 0;
                    let mut max = px;
                    let mut min = px;
                    let mut pri_tap_k = pri_tap;
                    let base = x + tmp_offset;
                    for k in 0..2 {
                        let off1 = DAV1D_CDEF_DIRECTIONS[dir + 2][k] as isize;
                        let p0 = i32::from(trow[base.wrapping_add_signed(off1)]);
                        let p1 = i32::from(trow[base.wrapping_add_signed(-off1)]);
                        sum += pri_tap_k * cdef_constrain(p0 - px, pri_strength, pri_shift);
                        sum += pri_tap_k * cdef_constrain(p1 - px, pri_strength, pri_shift);
                        pri_tap_k = pri_tap_k & 3 | 2;
                        min = cmp::min(p0 as u32, min as u32) as i32;
                        max = cmp::max(p0, max);
                        min = cmp::min(p1 as u32, min as u32) as i32;
                        max = cmp::max(p1, max);
                        let off2 = DAV1D_CDEF_DIRECTIONS[dir + 4][k] as isize;
                        let off3 = DAV1D_CDEF_DIRECTIONS[dir][k] as isize;
                        let s0 = i32::from(trow[base.wrapping_add_signed(off2)]);
                        let s1 = i32::from(trow[base.wrapping_add_signed(-off2)]);
                        let s2 = i32::from(trow[base.wrapping_add_signed(off3)]);
                        let s3 = i32::from(trow[base.wrapping_add_signed(-off3)]);
                        let sec_tap = 2 - k as i32;
                        sum += sec_tap * cdef_constrain(s0 - px, sec_strength, sec_shift);
                        sum += sec_tap * cdef_constrain(s1 - px, sec_strength, sec_shift);
                        sum += sec_tap * cdef_constrain(s2 - px, sec_strength, sec_shift);
                        sum += sec_tap * cdef_constrain(s3 - px, sec_strength, sec_shift);
                        min = cmp::min(s0 as u32, min as u32) as i32;
                        max = cmp::max(s0, max);
                        min = cmp::min(s1 as u32, min as u32) as i32;
                        max = cmp::max(s1, max);
                        min = cmp::min(s2 as u32, min as u32) as i32;
                        max = cmp::max(s2, max);
                        min = cmp::min(s3 as u32, min as u32) as i32;
                        max = cmp::max(s3, max);
                    }
                    drow[x] = (px + ((sum - i32::from(sum < 0) + 8) >> 4)).clamp(min, max) as u8;
                }
                row_off = row_off.wrapping_add_signed(dst_stride);
            }
        } else {
            for y in 0..h {
                let trow = &tmp[y * CDEF_TMP_STRIDE..];
                let drow = &mut dst[row_off..row_off + w];
                for x in 0..w {
                    let px = i32::from(drow[x]);
                    let mut sum = 0;
                    let mut pri_tap_k = pri_tap;
                    let base = x + tmp_offset;
                    for k in 0..2 {
                        let off = DAV1D_CDEF_DIRECTIONS[dir + 2][k] as isize;
                        let p0 = i32::from(trow[base.wrapping_add_signed(off)]);
                        let p1 = i32::from(trow[base.wrapping_add_signed(-off)]);
                        sum += pri_tap_k * cdef_constrain(p0 - px, pri_strength, pri_shift);
                        sum += pri_tap_k * cdef_constrain(p1 - px, pri_strength, pri_shift);
                        pri_tap_k = pri_tap_k & 3 | 2;
                    }
                    drow[x] = (px + ((sum - i32::from(sum < 0) + 8) >> 4)) as u8;
                }
                row_off = row_off.wrapping_add_signed(dst_stride);
            }
        }
    } else {
        let sec_shift = damping - sec_strength.ilog2() as i32;
        for y in 0..h {
            let trow = &tmp[y * CDEF_TMP_STRIDE..];
            let drow = &mut dst[row_off..row_off + w];
            for x in 0..w {
                let px = i32::from(drow[x]);
                let mut sum = 0;
                let base = x + tmp_offset;
                for k in 0..2 {
                    let off1 = DAV1D_CDEF_DIRECTIONS[dir + 4][k] as isize;
                    let off2 = DAV1D_CDEF_DIRECTIONS[dir][k] as isize;
                    let s0 = i32::from(trow[base.wrapping_add_signed(off1)]);
                    let s1 = i32::from(trow[base.wrapping_add_signed(-off1)]);
                    let s2 = i32::from(trow[base.wrapping_add_signed(off2)]);
                    let s3 = i32::from(trow[base.wrapping_add_signed(-off2)]);
                    let sec_tap = 2 - k as i32;
                    sum += sec_tap * cdef_constrain(s0 - px, sec_strength, sec_shift);
                    sum += sec_tap * cdef_constrain(s1 - px, sec_strength, sec_shift);
                    sum += sec_tap * cdef_constrain(s2 - px, sec_strength, sec_shift);
                    sum += sec_tap * cdef_constrain(s3 - px, sec_strength, sec_shift);
                }
                drow[x] = (px + ((sum - i32::from(sum < 0) + 8) >> 4)) as u8;
            }
            row_off = row_off.wrapping_add_signed(dst_stride);
        }
    }
}

#[inline]
pub(crate) fn cdef_find_dir_8bit(
    img: &[u8],
    img_off: usize,
    img_stride: isize,
    variance: &mut u32,
) -> i32 {
    assert!(check_rect_bounds(img.len(), img_off, img_stride, 8, 8));
    let mut partial_sum_hv = [[0i32; 8]; 2];
    let mut partial_sum_diag = [[0i32; 15]; 2];
    let mut partial_sum_alt = [[0i32; 11]; 4];

    let mut off = img_off;
    for y in 0..8 {
        let row = &img[off..off + 8];
        for (x, &byte) in row.iter().enumerate() {
            let px = i32::from(byte) - 128;
            partial_sum_diag[0][y + x] += px;
            partial_sum_alt[0][y + (x >> 1)] += px;
            partial_sum_hv[0][y] += px;
            partial_sum_alt[1][3 + y - (x >> 1)] += px;
            partial_sum_diag[1][7 + y - x] += px;
            partial_sum_alt[2][3 - (y >> 1) + x] += px;
            partial_sum_hv[1][x] += px;
            partial_sum_alt[3][(y >> 1) + x] += px;
        }
        off = off.wrapping_add_signed(img_stride);
    }

    let mut cost = [0u32; 8];
    for n in 0..8 {
        cost[2] += (partial_sum_hv[0][n] * partial_sum_hv[0][n]) as u32;
        cost[6] += (partial_sum_hv[1][n] * partial_sum_hv[1][n]) as u32;
    }
    cost[2] *= 105;
    cost[6] *= 105;

    static DIV_TABLE: [i32; 7] = [840, 420, 280, 210, 168, 140, 120];
    for n in 0..7 {
        let d = DIV_TABLE[n];
        cost[0] += ((partial_sum_diag[0][n] * partial_sum_diag[0][n]
            + partial_sum_diag[0][14 - n] * partial_sum_diag[0][14 - n])
            * d) as u32;
        cost[4] += ((partial_sum_diag[1][n] * partial_sum_diag[1][n]
            + partial_sum_diag[1][14 - n] * partial_sum_diag[1][14 - n])
            * d) as u32;
    }
    cost[0] += (partial_sum_diag[0][7] * partial_sum_diag[0][7] * 105) as u32;
    cost[4] += (partial_sum_diag[1][7] * partial_sum_diag[1][7] * 105) as u32;

    for n in 0..4 {
        let cost_ptr = &mut cost[n * 2 + 1];
        for m in 0..5 {
            *cost_ptr += (partial_sum_alt[n][3 + m] * partial_sum_alt[n][3 + m]) as u32;
        }
        *cost_ptr *= 105;
        for m in 0..3 {
            let d = DIV_TABLE[2 * m + 1];
            *cost_ptr += ((partial_sum_alt[n][m] * partial_sum_alt[n][m]
                + partial_sum_alt[n][10 - m] * partial_sum_alt[n][10 - m])
                * d) as u32;
        }
    }

    let mut best_dir = 0;
    let mut best_cost = cost[0];
    for (n, &c) in cost.iter().enumerate() {
        if c > best_cost {
            best_cost = c;
            best_dir = n;
        }
    }

    *variance = (best_cost - cost[best_dir ^ 4]) >> 10;
    best_dir as i32
}

// ============================================================================
// Motion compensation 8-tap & compound blending (SSSE3/AVX2 + fast scalar)
// ============================================================================

#[inline]
pub(crate) fn put_8tap_8bit(
    dst: &mut [u8],
    dst_off: usize,
    dst_stride: isize,
    src: &[u8],
    src_off: usize,
    src_stride: isize,
    w: usize,
    h: usize,
    fh: Option<&[i8; 8]>,
    fv: Option<&[i8; 8]>,
) {
    assert!(w <= 128 && h <= 128);
    assert!(check_rect_bounds(dst.len(), dst_off, dst_stride, w, h));
    let src_x0 = if fh.is_some() {
        src_off.checked_sub(3).expect("mc src h underflow")
    } else {
        src_off
    };
    let src_w = if fh.is_some() { w + 7 } else { w };
    let src_y0 = if fv.is_some() {
        src_x0
            .checked_add_signed(-3 * src_stride)
            .expect("mc src v underflow")
    } else {
        src_x0
    };
    let src_h = if fv.is_some() { h + 7 } else { h };
    assert!(check_rect_bounds(
        src.len(),
        src_y0,
        src_stride,
        src_w,
        src_h
    ));

    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("ssse3") {
            // SAFETY: SSSE3 verified at runtime; all dst and src bounds
            // (including 3-pixel left/top and 4-pixel right/bottom tap margins)
            // were verified above.
            unsafe {
                x86::put_8tap_ssse3(
                    dst, dst_off, dst_stride, src, src_off, src_stride, w, h, fh, fv,
                );
            }
            return;
        }
    }

    put_8tap_scalar(
        dst, dst_off, dst_stride, src, src_off, src_stride, w, h, fh, fv,
    );
}

#[inline]
pub(crate) fn prep_8tap_8bit(
    tmp: &mut [i16],
    src: &[u8],
    src_off: usize,
    src_stride: isize,
    w: usize,
    h: usize,
    fh: Option<&[i8; 8]>,
    fv: Option<&[i8; 8]>,
) {
    assert!(w <= 128 && h <= 128 && tmp.len() >= w * h);
    let src_x0 = if fh.is_some() {
        src_off.checked_sub(3).expect("mc src h underflow")
    } else {
        src_off
    };
    let src_w = if fh.is_some() { w + 7 } else { w };
    let src_y0 = if fv.is_some() {
        src_x0
            .checked_add_signed(-3 * src_stride)
            .expect("mc src v underflow")
    } else {
        src_x0
    };
    let src_h = if fv.is_some() { h + 7 } else { h };
    assert!(check_rect_bounds(
        src.len(),
        src_y0,
        src_stride,
        src_w,
        src_h
    ));

    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("ssse3") {
            // SAFETY: SSSE3 verified at runtime; `tmp.len() >= w * h` and all
            // src bounds (including tap margins) were verified above.
            unsafe {
                x86::prep_8tap_ssse3(tmp, src, src_off, src_stride, w, h, fh, fv);
            }
            return;
        }
    }

    prep_8tap_scalar(tmp, src, src_off, src_stride, w, h, fh, fv);
}

#[inline(always)]
fn dot8_u8_h(row: &[u8], f: &[i8; 8]) -> i32 {
    i32::from(row[0]) * i32::from(f[0])
        + i32::from(row[1]) * i32::from(f[1])
        + i32::from(row[2]) * i32::from(f[2])
        + i32::from(row[3]) * i32::from(f[3])
        + i32::from(row[4]) * i32::from(f[4])
        + i32::from(row[5]) * i32::from(f[5])
        + i32::from(row[6]) * i32::from(f[6])
        + i32::from(row[7]) * i32::from(f[7])
}

#[inline(always)]
fn dot8_i16_v(mid: &[[i16; 128]], x: usize, f: &[i8; 8]) -> i32 {
    i32::from(mid[0][x]) * i32::from(f[0])
        + i32::from(mid[1][x]) * i32::from(f[1])
        + i32::from(mid[2][x]) * i32::from(f[2])
        + i32::from(mid[3][x]) * i32::from(f[3])
        + i32::from(mid[4][x]) * i32::from(f[4])
        + i32::from(mid[5][x]) * i32::from(f[5])
        + i32::from(mid[6][x]) * i32::from(f[6])
        + i32::from(mid[7][x]) * i32::from(f[7])
}

pub(crate) fn put_8tap_scalar(
    dst: &mut [u8],
    dst_off: usize,
    dst_stride: isize,
    src: &[u8],
    src_off: usize,
    src_stride: isize,
    w: usize,
    h: usize,
    fh: Option<&[i8; 8]>,
    fv: Option<&[i8; 8]>,
) {
    match (fh, fv) {
        (Some(fh), Some(fv)) => {
            let tmp_h = h + 7;
            let mut mid = [[0i16; 128]; 135];
            let mut soff = src_off.wrapping_add_signed(-3 * src_stride) - 3;
            for row in &mut mid[..tmp_h] {
                let srow = &src[soff..soff + w + 7];
                for x in 0..w {
                    row[x] = ((dot8_u8_h(&srow[x..x + 8], fh) + 2) >> 2) as i16;
                }
                soff = soff.wrapping_add_signed(src_stride);
            }
            let mut doff = dst_off;
            for y in 0..h {
                let drow = &mut dst[doff..doff + w];
                for x in 0..w {
                    drow[x] = ((dot8_i16_v(&mid[y..], x, fv) + 512) >> 10).clamp(0, 255) as u8;
                }
                doff = doff.wrapping_add_signed(dst_stride);
            }
        }
        (Some(fh), None) => {
            let mut soff = src_off - 3;
            let mut doff = dst_off;
            for _ in 0..h {
                let srow = &src[soff..soff + w + 7];
                let drow = &mut dst[doff..doff + w];
                for x in 0..w {
                    drow[x] = ((dot8_u8_h(&srow[x..x + 8], fh) + 34) >> 6).clamp(0, 255) as u8;
                }
                soff = soff.wrapping_add_signed(src_stride);
                doff = doff.wrapping_add_signed(dst_stride);
            }
        }
        (None, Some(fv)) => {
            let mut soff = src_off.wrapping_add_signed(-3 * src_stride);
            let mut doff = dst_off;
            for _ in 0..h {
                let r0 = &src[soff..soff + w];
                let r1 = &src[soff.wrapping_add_signed(src_stride)..][..w];
                let r2 = &src[soff.wrapping_add_signed(2 * src_stride)..][..w];
                let r3 = &src[soff.wrapping_add_signed(3 * src_stride)..][..w];
                let r4 = &src[soff.wrapping_add_signed(4 * src_stride)..][..w];
                let r5 = &src[soff.wrapping_add_signed(5 * src_stride)..][..w];
                let r6 = &src[soff.wrapping_add_signed(6 * src_stride)..][..w];
                let r7 = &src[soff.wrapping_add_signed(7 * src_stride)..][..w];
                let drow = &mut dst[doff..doff + w];
                for x in 0..w {
                    let sum = i32::from(r0[x]) * i32::from(fv[0])
                        + i32::from(r1[x]) * i32::from(fv[1])
                        + i32::from(r2[x]) * i32::from(fv[2])
                        + i32::from(r3[x]) * i32::from(fv[3])
                        + i32::from(r4[x]) * i32::from(fv[4])
                        + i32::from(r5[x]) * i32::from(fv[5])
                        + i32::from(r6[x]) * i32::from(fv[6])
                        + i32::from(r7[x]) * i32::from(fv[7]);
                    drow[x] = ((sum + 32) >> 6).clamp(0, 255) as u8;
                }
                soff = soff.wrapping_add_signed(src_stride);
                doff = doff.wrapping_add_signed(dst_stride);
            }
        }
        (None, None) => {
            let mut soff = src_off;
            let mut doff = dst_off;
            for _ in 0..h {
                dst[doff..doff + w].copy_from_slice(&src[soff..soff + w]);
                soff = soff.wrapping_add_signed(src_stride);
                doff = doff.wrapping_add_signed(dst_stride);
            }
        }
    }
}

pub(crate) fn prep_8tap_scalar(
    tmp: &mut [i16],
    src: &[u8],
    src_off: usize,
    src_stride: isize,
    w: usize,
    h: usize,
    fh: Option<&[i8; 8]>,
    fv: Option<&[i8; 8]>,
) {
    match (fh, fv) {
        (Some(fh), Some(fv)) => {
            let tmp_h = h + 7;
            let mut mid = [[0i16; 128]; 135];
            let mut soff = src_off.wrapping_add_signed(-3 * src_stride) - 3;
            for row in &mut mid[..tmp_h] {
                let srow = &src[soff..soff + w + 7];
                for x in 0..w {
                    row[x] = ((dot8_u8_h(&srow[x..x + 8], fh) + 2) >> 2) as i16;
                }
                soff = soff.wrapping_add_signed(src_stride);
            }
            for y in 0..h {
                let trow = &mut tmp[y * w..y * w + w];
                for x in 0..w {
                    trow[x] = ((dot8_i16_v(&mid[y..], x, fv) + 32) >> 6) as i16;
                }
            }
        }
        (Some(fh), None) => {
            let mut soff = src_off - 3;
            for y in 0..h {
                let srow = &src[soff..soff + w + 7];
                let trow = &mut tmp[y * w..y * w + w];
                for x in 0..w {
                    trow[x] = ((dot8_u8_h(&srow[x..x + 8], fh) + 2) >> 2) as i16;
                }
                soff = soff.wrapping_add_signed(src_stride);
            }
        }
        (None, Some(fv)) => {
            let mut soff = src_off.wrapping_add_signed(-3 * src_stride);
            for y in 0..h {
                let r0 = &src[soff..soff + w];
                let r1 = &src[soff.wrapping_add_signed(src_stride)..][..w];
                let r2 = &src[soff.wrapping_add_signed(2 * src_stride)..][..w];
                let r3 = &src[soff.wrapping_add_signed(3 * src_stride)..][..w];
                let r4 = &src[soff.wrapping_add_signed(4 * src_stride)..][..w];
                let r5 = &src[soff.wrapping_add_signed(5 * src_stride)..][..w];
                let r6 = &src[soff.wrapping_add_signed(6 * src_stride)..][..w];
                let r7 = &src[soff.wrapping_add_signed(7 * src_stride)..][..w];
                let trow = &mut tmp[y * w..y * w + w];
                for x in 0..w {
                    let sum = i32::from(r0[x]) * i32::from(fv[0])
                        + i32::from(r1[x]) * i32::from(fv[1])
                        + i32::from(r2[x]) * i32::from(fv[2])
                        + i32::from(r3[x]) * i32::from(fv[3])
                        + i32::from(r4[x]) * i32::from(fv[4])
                        + i32::from(r5[x]) * i32::from(fv[5])
                        + i32::from(r6[x]) * i32::from(fv[6])
                        + i32::from(r7[x]) * i32::from(fv[7]);
                    trow[x] = ((sum + 2) >> 2) as i16;
                }
                soff = soff.wrapping_add_signed(src_stride);
            }
        }
        (None, None) => {
            let mut soff = src_off;
            for y in 0..h {
                let srow = &src[soff..soff + w];
                let trow = &mut tmp[y * w..y * w + w];
                for x in 0..w {
                    trow[x] = i16::from(srow[x]) << 4;
                }
                soff = soff.wrapping_add_signed(src_stride);
            }
        }
    }
}

#[inline]
pub(crate) fn avg_8bit(
    dst: &mut [u8],
    dst_off: usize,
    dst_stride: isize,
    tmp1: &[i16],
    tmp2: &[i16],
    w: usize,
    h: usize,
) {
    assert!(tmp1.len() >= w * h && tmp2.len() >= w * h);
    assert!(check_rect_bounds(dst.len(), dst_off, dst_stride, w, h));

    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: x86-64 guarantees SSE2; `tmp1`/`tmp2` and `dst` bounds verified above.
        unsafe {
            x86::avg_sse2(dst, dst_off, dst_stride, tmp1, tmp2, w, h);
        }
        return;
    }

    #[allow(unreachable_code)]
    {
        let mut doff = dst_off;
        for y in 0..h {
            let drow = &mut dst[doff..doff + w];
            let t1 = &tmp1[y * w..y * w + w];
            let t2 = &tmp2[y * w..y * w + w];
            for x in 0..w {
                drow[x] = ((i32::from(t1[x]) + i32::from(t2[x]) + 16) >> 5).clamp(0, 255) as u8;
            }
            doff = doff.wrapping_add_signed(dst_stride);
        }
    }
}

#[inline]
pub(crate) fn w_avg_8bit(
    dst: &mut [u8],
    dst_off: usize,
    dst_stride: isize,
    tmp1: &[i16],
    tmp2: &[i16],
    w: usize,
    h: usize,
    weight: i32,
) {
    assert!(tmp1.len() >= w * h && tmp2.len() >= w * h);
    assert!(check_rect_bounds(dst.len(), dst_off, dst_stride, w, h));

    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: x86-64 guarantees SSE2; `tmp1`/`tmp2` and `dst` bounds verified above.
        unsafe {
            x86::w_avg_sse2(dst, dst_off, dst_stride, tmp1, tmp2, w, h, weight);
        }
        return;
    }

    #[allow(unreachable_code)]
    {
        let mut doff = dst_off;
        let w2 = 16 - weight;
        for y in 0..h {
            let drow = &mut dst[doff..doff + w];
            let t1 = &tmp1[y * w..y * w + w];
            let t2 = &tmp2[y * w..y * w + w];
            for x in 0..w {
                drow[x] = ((i32::from(t1[x]) * weight + i32::from(t2[x]) * w2 + 128) >> 8)
                    .clamp(0, 255) as u8;
            }
            doff = doff.wrapping_add_signed(dst_stride);
        }
    }
}

// ============================================================================
// x86-64 SIMD implementations (SSE2 / SSSE3 / SSE4.1)
// ============================================================================

#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::*;
    use std::arch::x86_64::*;

    /// Precomputed `EC_MIN_PROB * (n_symbols - i)` for `n_symbols in 0..16`.
    static MIN_PROB_LO: [[i16; 8]; 16] = {
        let mut t = [[0i16; 8]; 16];
        let mut n = 0;
        while n < 16 {
            let mut i = 0;
            while i < 8 {
                t[n][i] = if i < n { ((n - i) * 4) as i16 } else { 0 };
                i += 1;
            }
            n += 1;
        }
        t
    };

    static MIN_PROB_HI: [[i16; 8]; 16] = {
        let mut t = [[0i16; 8]; 16];
        let mut n = 0;
        while n < 16 {
            let mut i = 0;
            while i < 8 {
                let idx = i + 8;
                t[n][i] = if idx < n { ((n - idx) * 4) as i16 } else { 0 };
                i += 1;
            }
            n += 1;
        }
        t
    };

    /// Active-lane mask (`-1` for `i < n_symbols`, `0` for `i >= n_symbols`).
    static ACTIVE_LO: [[i16; 8]; 16] = {
        let mut t = [[0i16; 8]; 16];
        let mut n = 0;
        while n < 16 {
            let mut i = 0;
            while i < 8 {
                t[n][i] = if i < n { -1 } else { 0 };
                i += 1;
            }
            n += 1;
        }
        t
    };

    static ACTIVE_HI: [[i16; 8]; 16] = {
        let mut t = [[0i16; 8]; 16];
        let mut n = 0;
        while n < 16 {
            let mut i = 0;
            while i < 8 {
                t[n][i] = if i + 8 < n { -1 } else { 0 };
                i += 1;
            }
            n += 1;
        }
        t
    };

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn msac_decode_symbol_adapt4_sse2(
        s: &mut MsacContext,
        cdf: &mut [u16],
        n_symbols: u8,
    ) -> u8 {
        let ns = n_symbols as usize;
        // SAFETY: caller verified `cdf.len() >= 4` and `ns < 4`.
        let cdf_v = unsafe { _mm_loadl_epi64(cdf.as_ptr().cast()) };
        let c = (s.dif >> (EC_WIN_SIZE - 16)) as u16;
        let c_v = _mm_set1_epi16(c as i16);
        let r_v = _mm_set1_epi16((s.rng & 0xff00) as i16);
        let mask6 = _mm_set1_epi16(0xffc0u16 as i16);
        let zero = _mm_setzero_si128();

        let cdf_hi = _mm_slli_epi16(_mm_and_si128(cdf_v, mask6), 1);
        let prod = _mm_mulhi_epu16(cdf_hi, r_v);
        // SAFETY: `ns < 4 < 16`, `MIN_PROB_LO[ns]` is 16 bytes.
        let minp = unsafe { _mm_loadu_si128(MIN_PROB_LO[ns].as_ptr().cast()) };
        let v_v = _mm_add_epi16(prod, minp);

        // `v <= c` (unsigned): `subs_epu16(v, c) == 0`.
        let le_mask = _mm_cmpeq_epi16(_mm_subs_epu16(v_v, c_v), zero);
        let bitmask = _mm_movemask_epi8(le_mask) as u32;
        let val = (bitmask.trailing_zeros() >> 1) as usize;

        let mut v_arr = [0u16; 8];
        // SAFETY: `v_arr` is 16 bytes on stack.
        unsafe { _mm_storeu_si128(v_arr.as_mut_ptr().cast(), v_v) };
        let v = u32::from(v_arr[val]);
        let u = if val == 0 {
            s.rng
        } else {
            u32::from(v_arr[val - 1])
        };

        ctx_norm(
            s,
            s.dif.wrapping_sub((v as usize) << (EC_WIN_SIZE - 16)),
            u - v,
        );

        if s.allow_update_cdf {
            let count = cdf[ns];
            let rate = 4 + (count >> 4) + u16::from(n_symbols > 2);
            let rate_v = _mm_cvtsi32_si128(i32::from(rate));
            // SAFETY: `ns < 4 < 16`, `ACTIVE_LO[ns]` is 16 bytes.
            let active = unsafe { _mm_loadu_si128(ACTIVE_LO[ns].as_ptr().cast()) };
            let lt_mask = _mm_andnot_si128(le_mask, active);
            let ge_mask = _mm_and_si128(le_mask, active);
            let c32768 = _mm_set1_epi16(i16::MIN);
            let inc = _mm_and_si128(_mm_srl_epi16(_mm_sub_epi16(c32768, cdf_v), rate_v), lt_mask);
            let dec = _mm_and_si128(_mm_srl_epi16(cdf_v, rate_v), ge_mask);
            let updated = _mm_sub_epi16(_mm_add_epi16(cdf_v, inc), dec);
            // SAFETY: caller verified `cdf.len() >= 4`, 8-byte store is in bounds.
            unsafe { _mm_storel_epi64(cdf.as_mut_ptr().cast(), updated) };
            cdf[ns] = count + u16::from(count < 32);
        }
        val as u8
    }

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn msac_decode_symbol_adapt8_sse2(
        s: &mut MsacContext,
        cdf: &mut [u16],
        n_symbols: u8,
    ) -> u8 {
        let ns = n_symbols as usize;
        // SAFETY: caller verified `cdf.len() >= 8` and `ns < 8`.
        let cdf_v = unsafe { _mm_loadu_si128(cdf.as_ptr().cast()) };
        let c = (s.dif >> (EC_WIN_SIZE - 16)) as u16;
        let c_v = _mm_set1_epi16(c as i16);
        let r_v = _mm_set1_epi16((s.rng & 0xff00) as i16);
        let mask6 = _mm_set1_epi16(0xffc0u16 as i16);
        let zero = _mm_setzero_si128();

        let cdf_hi = _mm_slli_epi16(_mm_and_si128(cdf_v, mask6), 1);
        let prod = _mm_mulhi_epu16(cdf_hi, r_v);
        // SAFETY: `ns < 8 < 16`.
        let minp = unsafe { _mm_loadu_si128(MIN_PROB_LO[ns].as_ptr().cast()) };
        let v_v = _mm_add_epi16(prod, minp);

        let le_mask = _mm_cmpeq_epi16(_mm_subs_epu16(v_v, c_v), zero);
        let bitmask = _mm_movemask_epi8(le_mask) as u32;
        let val = (bitmask.trailing_zeros() >> 1) as usize;

        let mut v_arr = [0u16; 8];
        // SAFETY: `v_arr` is 16 bytes on stack.
        unsafe { _mm_storeu_si128(v_arr.as_mut_ptr().cast(), v_v) };
        let v = u32::from(v_arr[val]);
        let u = if val == 0 {
            s.rng
        } else {
            u32::from(v_arr[val - 1])
        };

        ctx_norm(
            s,
            s.dif.wrapping_sub((v as usize) << (EC_WIN_SIZE - 16)),
            u - v,
        );

        if s.allow_update_cdf {
            let count = cdf[ns];
            let rate = 4 + (count >> 4) + u16::from(n_symbols > 2);
            let rate_v = _mm_cvtsi32_si128(i32::from(rate));
            // SAFETY: `ns < 8 < 16`.
            let active = unsafe { _mm_loadu_si128(ACTIVE_LO[ns].as_ptr().cast()) };
            let lt_mask = _mm_andnot_si128(le_mask, active);
            let ge_mask = _mm_and_si128(le_mask, active);
            let c32768 = _mm_set1_epi16(i16::MIN);
            let inc = _mm_and_si128(_mm_srl_epi16(_mm_sub_epi16(c32768, cdf_v), rate_v), lt_mask);
            let dec = _mm_and_si128(_mm_srl_epi16(cdf_v, rate_v), ge_mask);
            let updated = _mm_sub_epi16(_mm_add_epi16(cdf_v, inc), dec);
            // SAFETY: caller verified `cdf.len() >= 8`.
            unsafe { _mm_storeu_si128(cdf.as_mut_ptr().cast(), updated) };
            cdf[ns] = count + u16::from(count < 32);
        }
        val as u8
    }

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn msac_decode_symbol_adapt16_sse2(
        s: &mut MsacContext,
        cdf: &mut [u16],
        n_symbols: u8,
    ) -> u8 {
        let ns = n_symbols as usize;
        // SAFETY: caller verified `cdf.len() >= 16` and `ns < 16`.
        let (cdf_lo, cdf_hi) = unsafe {
            (
                _mm_loadu_si128(cdf.as_ptr().cast()),
                _mm_loadu_si128(cdf.as_ptr().add(8).cast()),
            )
        };
        let c = (s.dif >> (EC_WIN_SIZE - 16)) as u16;
        let c_v = _mm_set1_epi16(c as i16);
        let r_v = _mm_set1_epi16((s.rng & 0xff00) as i16);
        let mask6 = _mm_set1_epi16(0xffc0u16 as i16);
        let zero = _mm_setzero_si128();

        let p_lo = _mm_mulhi_epu16(_mm_slli_epi16(_mm_and_si128(cdf_lo, mask6), 1), r_v);
        let p_hi = _mm_mulhi_epu16(_mm_slli_epi16(_mm_and_si128(cdf_hi, mask6), 1), r_v);
        // SAFETY: `ns < 16`.
        let (mp_lo, mp_hi) = unsafe {
            (
                _mm_loadu_si128(MIN_PROB_LO[ns].as_ptr().cast()),
                _mm_loadu_si128(MIN_PROB_HI[ns].as_ptr().cast()),
            )
        };
        let v_lo = _mm_add_epi16(p_lo, mp_lo);
        let v_hi = _mm_add_epi16(p_hi, mp_hi);

        let le_lo = _mm_cmpeq_epi16(_mm_subs_epu16(v_lo, c_v), zero);
        let le_hi = _mm_cmpeq_epi16(_mm_subs_epu16(v_hi, c_v), zero);
        let bitmask = (_mm_movemask_epi8(le_lo) as u32) | ((_mm_movemask_epi8(le_hi) as u32) << 16);
        let val = (bitmask.trailing_zeros() >> 1) as usize;

        let mut v_arr = [0u16; 16];
        // SAFETY: `v_arr` is 32 bytes on stack.
        unsafe {
            _mm_storeu_si128(v_arr.as_mut_ptr().cast(), v_lo);
            _mm_storeu_si128(v_arr.as_mut_ptr().add(8).cast(), v_hi);
        }
        let v = u32::from(v_arr[val]);
        let u = if val == 0 {
            s.rng
        } else {
            u32::from(v_arr[val - 1])
        };

        ctx_norm(
            s,
            s.dif.wrapping_sub((v as usize) << (EC_WIN_SIZE - 16)),
            u - v,
        );

        if s.allow_update_cdf {
            let count = cdf[ns];
            let rate = 4 + (count >> 4) + u16::from(n_symbols > 2);
            let rate_v = _mm_cvtsi32_si128(i32::from(rate));
            // SAFETY: `ns < 16`.
            let (act_lo, act_hi) = unsafe {
                (
                    _mm_loadu_si128(ACTIVE_LO[ns].as_ptr().cast()),
                    _mm_loadu_si128(ACTIVE_HI[ns].as_ptr().cast()),
                )
            };
            let c32768 = _mm_set1_epi16(i16::MIN);

            let lt_lo = _mm_andnot_si128(le_lo, act_lo);
            let ge_lo = _mm_and_si128(le_lo, act_lo);
            let up_lo = _mm_sub_epi16(
                _mm_add_epi16(
                    cdf_lo,
                    _mm_and_si128(_mm_srl_epi16(_mm_sub_epi16(c32768, cdf_lo), rate_v), lt_lo),
                ),
                _mm_and_si128(_mm_srl_epi16(cdf_lo, rate_v), ge_lo),
            );

            let lt_hi = _mm_andnot_si128(le_hi, act_hi);
            let ge_hi = _mm_and_si128(le_hi, act_hi);
            let up_hi = _mm_sub_epi16(
                _mm_add_epi16(
                    cdf_hi,
                    _mm_and_si128(_mm_srl_epi16(_mm_sub_epi16(c32768, cdf_hi), rate_v), lt_hi),
                ),
                _mm_and_si128(_mm_srl_epi16(cdf_hi, rate_v), ge_hi),
            );

            // SAFETY: caller verified `cdf.len() >= 16`.
            unsafe {
                _mm_storeu_si128(cdf.as_mut_ptr().cast(), up_lo);
                _mm_storeu_si128(cdf.as_mut_ptr().add(8).cast(), up_hi);
            }
            cdf[ns] = count + u16::from(count < 32);
        }
        val as u8
    }

    // ------------------------------------------------------------------------
    // CDEF SSE4.1
    // ------------------------------------------------------------------------

    #[inline]
    #[target_feature(enable = "ssse3")]
    fn constrain_sse41(diff: __m128i, strength: __m128i, shift_v: __m128i) -> __m128i {
        let adiff = _mm_abs_epi16(diff);
        let shifted = _mm_srl_epi16(adiff, shift_v);
        let t = _mm_subs_epu16(strength, shifted);
        let c = _mm_min_epi16(adiff, t);
        _mm_sign_epi16(c, diff)
    }

    #[target_feature(enable = "sse4.1")]
    pub(super) unsafe fn cdef_filter_block_sse41(
        dst: &mut [u8],
        dst_off: usize,
        dst_stride: isize,
        tmp: &[i16; CDEF_TMP_STRIDE * CDEF_TMP_STRIDE],
        pri_strength: i32,
        sec_strength: i32,
        dir: usize,
        damping: i32,
        w: usize,
        h: usize,
    ) {
        let tmp_ptr = tmp.as_ptr();
        let dst_ptr = dst.as_mut_ptr();
        let min_i16 = _mm_set1_epi16(i16::MIN);
        let eight = _mm_set1_epi16(8);
        let zero = _mm_setzero_si128();
        let mut row_off = dst_off;

        if pri_strength != 0 {
            let pri_tap = 4 - (pri_strength & 1);
            let pri_shift = cmp::max(0, damping - pri_strength.ilog2() as i32);
            let pri_str_v = _mm_set1_epi16(pri_strength as i16);
            let pri_sh_v = _mm_cvtsi32_si128(pri_shift);
            let pri_tap0 = _mm_set1_epi16(pri_tap as i16);
            let pri_tap1 = _mm_set1_epi16((pri_tap & 3 | 2) as i16);

            let off1_0 = DAV1D_CDEF_DIRECTIONS[dir + 2][0] as isize;
            let off1_1 = DAV1D_CDEF_DIRECTIONS[dir + 2][1] as isize;

            if sec_strength != 0 {
                let sec_shift = damping - sec_strength.ilog2() as i32;
                let sec_str_v = _mm_set1_epi16(sec_strength as i16);
                let sec_sh_v = _mm_cvtsi32_si128(sec_shift);
                let off2_0 = DAV1D_CDEF_DIRECTIONS[dir + 4][0] as isize;
                let off2_1 = DAV1D_CDEF_DIRECTIONS[dir + 4][1] as isize;
                let off3_0 = DAV1D_CDEF_DIRECTIONS[dir][0] as isize;
                let off3_1 = DAV1D_CDEF_DIRECTIONS[dir][1] as isize;

                for y in 0..h {
                    let base = (y + 2) * CDEF_TMP_STRIDE + 2;
                    // SAFETY: `base` is in `26..=110`; offsets are in `-26..=26`,
                    // so `base + off` is in `0..=136`, leaving >= 8 `i16`s in `tmp[144]`.
                    let px = unsafe { _mm_loadu_si128(tmp_ptr.add(base).cast()) };
                    let mut sum = zero;
                    let mut vmin = px;
                    let mut vmax = px;

                    macro_rules! tap {
                        ($off:expr, $str:expr, $sh:expr, $tap_mul:expr) => {{
                            // SAFETY: `base ± off` in `0..=136`, valid in `tmp[144]`.
                            let (p0, p1) = unsafe {
                                (
                                    _mm_loadu_si128(
                                        tmp_ptr.add(base.wrapping_add_signed($off)).cast(),
                                    ),
                                    _mm_loadu_si128(
                                        tmp_ptr.add(base.wrapping_add_signed(-$off)).cast(),
                                    ),
                                )
                            };
                            let p0v = _mm_blendv_epi8(p0, px, _mm_cmpeq_epi16(p0, min_i16));
                            let p1v = _mm_blendv_epi8(p1, px, _mm_cmpeq_epi16(p1, min_i16));
                            vmin = _mm_min_epi16(vmin, _mm_min_epi16(p0v, p1v));
                            vmax = _mm_max_epi16(vmax, _mm_max_epi16(p0v, p1v));
                            let c0 = constrain_sse41(_mm_sub_epi16(p0v, px), $str, $sh);
                            let c1 = constrain_sse41(_mm_sub_epi16(p1v, px), $str, $sh);
                            let c = _mm_add_epi16(c0, c1);
                            sum = _mm_add_epi16(sum, $tap_mul(c));
                        }};
                    }

                    tap!(off1_0, pri_str_v, pri_sh_v, |c| _mm_mullo_epi16(
                        c, pri_tap0
                    ));
                    tap!(off1_1, pri_str_v, pri_sh_v, |c| _mm_mullo_epi16(
                        c, pri_tap1
                    ));
                    tap!(off2_0, sec_str_v, sec_sh_v, |c| _mm_slli_epi16(c, 1));
                    tap!(off3_0, sec_str_v, sec_sh_v, |c| _mm_slli_epi16(c, 1));
                    tap!(off2_1, sec_str_v, sec_sh_v, |c| c);
                    tap!(off3_1, sec_str_v, sec_sh_v, |c| c);

                    let neg = _mm_srai_epi16(sum, 15);
                    let delta = _mm_srai_epi16(_mm_add_epi16(_mm_add_epi16(sum, neg), eight), 4);
                    let res = _mm_max_epi16(_mm_min_epi16(_mm_add_epi16(px, delta), vmax), vmin);
                    let packed = _mm_packus_epi16(res, res);
                    // SAFETY: `row_off..row_off + w` verified in bounds of `dst`.
                    unsafe {
                        if w == 8 {
                            _mm_storel_epi64(dst_ptr.add(row_off).cast(), packed);
                        } else {
                            _mm_storeu_si32(dst_ptr.add(row_off).cast(), packed);
                        }
                    }
                    row_off = row_off.wrapping_add_signed(dst_stride);
                }
            } else {
                for y in 0..h {
                    let base = (y + 2) * CDEF_TMP_STRIDE + 2;
                    // SAFETY: `base` in `26..=110`, valid in `tmp[144]`.
                    let px = unsafe { _mm_loadu_si128(tmp_ptr.add(base).cast()) };
                    let mut sum = zero;
                    for &(off, tap_v) in &[(off1_0, pri_tap0), (off1_1, pri_tap1)] {
                        // SAFETY: `base ± off` in `0..=136`, valid in `tmp[144]`.
                        let (p0, p1) = unsafe {
                            (
                                _mm_loadu_si128(tmp_ptr.add(base.wrapping_add_signed(off)).cast()),
                                _mm_loadu_si128(tmp_ptr.add(base.wrapping_add_signed(-off)).cast()),
                            )
                        };
                        let p0v = _mm_blendv_epi8(p0, px, _mm_cmpeq_epi16(p0, min_i16));
                        let p1v = _mm_blendv_epi8(p1, px, _mm_cmpeq_epi16(p1, min_i16));
                        let c0 = constrain_sse41(_mm_sub_epi16(p0v, px), pri_str_v, pri_sh_v);
                        let c1 = constrain_sse41(_mm_sub_epi16(p1v, px), pri_str_v, pri_sh_v);
                        sum = _mm_add_epi16(sum, _mm_mullo_epi16(_mm_add_epi16(c0, c1), tap_v));
                    }
                    let neg = _mm_srai_epi16(sum, 15);
                    let delta = _mm_srai_epi16(_mm_add_epi16(_mm_add_epi16(sum, neg), eight), 4);
                    let res = _mm_add_epi16(px, delta);
                    let packed = _mm_packus_epi16(res, res);
                    // SAFETY: `row_off..row_off + w` verified in bounds of `dst`.
                    unsafe {
                        if w == 8 {
                            _mm_storel_epi64(dst_ptr.add(row_off).cast(), packed);
                        } else {
                            _mm_storeu_si32(dst_ptr.add(row_off).cast(), packed);
                        }
                    }
                    row_off = row_off.wrapping_add_signed(dst_stride);
                }
            }
        } else {
            let sec_shift = damping - sec_strength.ilog2() as i32;
            let sec_str_v = _mm_set1_epi16(sec_strength as i16);
            let sec_sh_v = _mm_cvtsi32_si128(sec_shift);
            let off2_0 = DAV1D_CDEF_DIRECTIONS[dir + 4][0] as isize;
            let off2_1 = DAV1D_CDEF_DIRECTIONS[dir + 4][1] as isize;
            let off3_0 = DAV1D_CDEF_DIRECTIONS[dir][0] as isize;
            let off3_1 = DAV1D_CDEF_DIRECTIONS[dir][1] as isize;

            for y in 0..h {
                let base = (y + 2) * CDEF_TMP_STRIDE + 2;
                // SAFETY: `base` in `26..=110`, valid in `tmp[144]`.
                let px = unsafe { _mm_loadu_si128(tmp_ptr.add(base).cast()) };
                let mut sum = zero;
                for &(off, double) in &[
                    (off2_0, true),
                    (off3_0, true),
                    (off2_1, false),
                    (off3_1, false),
                ] {
                    // SAFETY: `base ± off` in `0..=136`, valid in `tmp[144]`.
                    let (p0, p1) = unsafe {
                        (
                            _mm_loadu_si128(tmp_ptr.add(base.wrapping_add_signed(off)).cast()),
                            _mm_loadu_si128(tmp_ptr.add(base.wrapping_add_signed(-off)).cast()),
                        )
                    };
                    let p0v = _mm_blendv_epi8(p0, px, _mm_cmpeq_epi16(p0, min_i16));
                    let p1v = _mm_blendv_epi8(p1, px, _mm_cmpeq_epi16(p1, min_i16));
                    let c0 = constrain_sse41(_mm_sub_epi16(p0v, px), sec_str_v, sec_sh_v);
                    let c1 = constrain_sse41(_mm_sub_epi16(p1v, px), sec_str_v, sec_sh_v);
                    let c = _mm_add_epi16(c0, c1);
                    sum = _mm_add_epi16(sum, if double { _mm_slli_epi16(c, 1) } else { c });
                }
                let neg = _mm_srai_epi16(sum, 15);
                let delta = _mm_srai_epi16(_mm_add_epi16(_mm_add_epi16(sum, neg), eight), 4);
                let res = _mm_add_epi16(px, delta);
                let packed = _mm_packus_epi16(res, res);
                // SAFETY: `row_off..row_off + w` verified in bounds of `dst`.
                unsafe {
                    if w == 8 {
                        _mm_storel_epi64(dst_ptr.add(row_off).cast(), packed);
                    } else {
                        _mm_storeu_si32(dst_ptr.add(row_off).cast(), packed);
                    }
                }
                row_off = row_off.wrapping_add_signed(dst_stride);
            }
        }
    }

    // ------------------------------------------------------------------------
    // MC 8-tap SSSE3 + avg/w_avg SSE2
    // ------------------------------------------------------------------------

    #[inline]
    #[target_feature(enable = "sse2")]
    unsafe fn load_h_15(ptr: *const u8, avail: usize) -> __m128i {
        if avail >= 16 {
            // SAFETY: caller verified `avail >= 16` bytes readable at `ptr`.
            unsafe { _mm_loadu_si128(ptr.cast()) }
        } else {
            // `avail >= 15`: combine `ptr[0..8]` and `ptr[7..15]` without reading byte 15.
            // SAFETY: caller verified `avail >= 15` bytes readable at `ptr`.
            let (lo, hi) = unsafe {
                (
                    _mm_loadl_epi64(ptr.cast()),
                    _mm_loadl_epi64(ptr.add(7).cast()),
                )
            };
            _mm_unpacklo_epi64(lo, _mm_srli_si128::<1>(hi))
        }
    }

    #[inline]
    #[target_feature(enable = "sse2")]
    unsafe fn load_h_11(ptr: *const u8, avail: usize) -> __m128i {
        if avail >= 16 {
            // SAFETY: caller verified `avail >= 16` bytes readable at `ptr`.
            unsafe { _mm_loadu_si128(ptr.cast()) }
        } else {
            // `avail >= 11`: combine `ptr[0..8]` and `ptr[3..11]` shifted into bytes 8..11.
            // SAFETY: caller verified `avail >= 11` bytes readable at `ptr`.
            let (lo, hi) = unsafe {
                (
                    _mm_loadl_epi64(ptr.cast()),
                    _mm_loadl_epi64(ptr.add(3).cast()),
                )
            };
            _mm_unpacklo_epi64(lo, _mm_srli_si128::<5>(hi))
        }
    }

    #[inline]
    #[target_feature(enable = "sse2")]
    fn filter_pairs_8(f: &[i8; 8]) -> [__m128i; 4] {
        let p = |a: i8, b: i8| {
            let pair = (a as u8 as u16) | ((b as u8 as u16) << 8);
            _mm_set1_epi16(pair as i16)
        };
        [p(f[0], f[1]), p(f[2], f[3]), p(f[4], f[5]), p(f[6], f[7])]
    }

    #[inline]
    #[target_feature(enable = "ssse3")]
    fn h8_dot(s: __m128i, k: &[__m128i; 4]) -> __m128i {
        let s01 = _mm_setr_epi8(0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8);
        let s23 = _mm_setr_epi8(2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10);
        let s45 = _mm_setr_epi8(4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12);
        let s67 = _mm_setr_epi8(6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14);
        let p01 = _mm_maddubs_epi16(_mm_shuffle_epi8(s, s01), k[0]);
        let p23 = _mm_maddubs_epi16(_mm_shuffle_epi8(s, s23), k[1]);
        let p45 = _mm_maddubs_epi16(_mm_shuffle_epi8(s, s45), k[2]);
        let p67 = _mm_maddubs_epi16(_mm_shuffle_epi8(s, s67), k[3]);
        _mm_add_epi16(_mm_add_epi16(p01, p23), _mm_add_epi16(p45, p67))
    }

    #[inline]
    #[target_feature(enable = "ssse3")]
    unsafe fn v8_u8_dot(sptr: *const u8, stride: isize, k: &[__m128i; 4], wide8: bool) -> __m128i {
        // SAFETY: caller verified 8 rows of `wide8 ? 8 : 4` bytes are readable at `sptr`.
        let load = |r: isize| unsafe {
            let p = sptr.offset(r * stride);
            if wide8 {
                _mm_loadl_epi64(p.cast())
            } else {
                _mm_cvtsi32_si128((p as *const i32).read_unaligned())
            }
        };
        let p01 = _mm_maddubs_epi16(_mm_unpacklo_epi8(load(0), load(1)), k[0]);
        let p23 = _mm_maddubs_epi16(_mm_unpacklo_epi8(load(2), load(3)), k[1]);
        let p45 = _mm_maddubs_epi16(_mm_unpacklo_epi8(load(4), load(5)), k[2]);
        let p67 = _mm_maddubs_epi16(_mm_unpacklo_epi8(load(6), load(7)), k[3]);
        _mm_add_epi16(_mm_add_epi16(p01, p23), _mm_add_epi16(p45, p67))
    }

    #[inline]
    #[target_feature(enable = "sse2")]
    unsafe fn v8_i16_dot(mid: &[[i16; 128]], x: usize, f: &[i8; 8]) -> (__m128i, __m128i) {
        let p = |a: i8, b: i8| {
            _mm_set1_epi32(((a as i16 as u16) as u32 | (((b as i16 as u16) as u32) << 16)) as i32)
        };
        let f01 = p(f[0], f[1]);
        let f23 = p(f[2], f[3]);
        let f45 = p(f[4], f[5]);
        let f67 = p(f[6], f[7]);
        // SAFETY: `x + 8 <= 128` and `mid.len() >= 8`.
        let ld = |r: usize| unsafe { _mm_loadu_si128(mid[r].as_ptr().add(x).cast()) };
        let (r0, r1, r2, r3, r4, r5, r6, r7) =
            (ld(0), ld(1), ld(2), ld(3), ld(4), ld(5), ld(6), ld(7));

        let lo01 = _mm_madd_epi16(_mm_unpacklo_epi16(r0, r1), f01);
        let lo23 = _mm_madd_epi16(_mm_unpacklo_epi16(r2, r3), f23);
        let lo45 = _mm_madd_epi16(_mm_unpacklo_epi16(r4, r5), f45);
        let lo67 = _mm_madd_epi16(_mm_unpacklo_epi16(r6, r7), f67);
        let sum_lo = _mm_add_epi32(_mm_add_epi32(lo01, lo23), _mm_add_epi32(lo45, lo67));

        let hi01 = _mm_madd_epi16(_mm_unpackhi_epi16(r0, r1), f01);
        let hi23 = _mm_madd_epi16(_mm_unpackhi_epi16(r2, r3), f23);
        let hi45 = _mm_madd_epi16(_mm_unpackhi_epi16(r4, r5), f45);
        let hi67 = _mm_madd_epi16(_mm_unpackhi_epi16(r6, r7), f67);
        let sum_hi = _mm_add_epi32(_mm_add_epi32(hi01, hi23), _mm_add_epi32(hi45, hi67));
        (sum_lo, sum_hi)
    }

    #[target_feature(enable = "ssse3")]
    pub(super) unsafe fn put_8tap_ssse3(
        dst: &mut [u8],
        dst_off: usize,
        dst_stride: isize,
        src: &[u8],
        src_off: usize,
        src_stride: isize,
        w: usize,
        h: usize,
        fh: Option<&[i8; 8]>,
        fv: Option<&[i8; 8]>,
    ) {
        if w < 4 {
            put_8tap_scalar(
                dst, dst_off, dst_stride, src, src_off, src_stride, w, h, fh, fv,
            );
            return;
        }
        let sptr_base = src.as_ptr();
        let dptr_base = dst.as_mut_ptr();
        let slen = src.len();

        match (fh, fv) {
            (Some(fh), Some(fv)) => {
                let kh = filter_pairs_8(fh);
                let tmp_h = h + 7;
                let mut mid = [[0i16; 128]; 135];
                let rnd_h = _mm_set1_epi16(2);
                let mut soff = src_off.wrapping_add_signed(-3 * src_stride) - 3;
                for row in &mut mid[..tmp_h] {
                    let mut x = 0;
                    while x + 8 <= w {
                        let avail = slen - (soff + x);
                        // SAFETY: `soff + x` has at least `8 + 7 = 15` bytes in `src`.
                        let s = unsafe { load_h_15(sptr_base.add(soff + x), avail) };
                        let sum = h8_dot(s, &kh);
                        let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd_h), 2);
                        // SAFETY: `x + 8 <= w <= 128`.
                        unsafe { _mm_storeu_si128(row.as_mut_ptr().add(x).cast(), out) };
                        x += 8;
                    }
                    if x + 4 <= w {
                        let avail = slen - (soff + x);
                        // SAFETY: `soff + x` has at least `4 + 7 = 11` bytes in `src`.
                        let s = unsafe { load_h_11(sptr_base.add(soff + x), avail) };
                        let sum = h8_dot(s, &kh);
                        let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd_h), 2);
                        // SAFETY: `x + 4 <= w <= 128`.
                        unsafe { _mm_storel_epi64(row.as_mut_ptr().add(x).cast(), out) };
                        x += 4;
                    }
                    while x < w {
                        row[x] = ((dot8_u8_h(&src[soff + x..soff + x + 8], fh) + 2) >> 2) as i16;
                        x += 1;
                    }
                    soff = soff.wrapping_add_signed(src_stride);
                }
                let rnd_v = _mm_set1_epi32(512);
                let mut doff = dst_off;
                for y in 0..h {
                    let mut x = 0;
                    while x + 8 <= w {
                        // SAFETY: `x + 8 <= w <= 128`, `mid[y..]` has >= 8 rows.
                        let (lo, hi) = unsafe { v8_i16_dot(&mid[y..], x, fv) };
                        let lo = _mm_srai_epi32(_mm_add_epi32(lo, rnd_v), 10);
                        let hi = _mm_srai_epi32(_mm_add_epi32(hi, rnd_v), 10);
                        let packed = _mm_packus_epi16(_mm_packs_epi32(lo, hi), _mm_setzero_si128());
                        // SAFETY: `doff + x + 8 <= dst.len()`.
                        unsafe { _mm_storel_epi64(dptr_base.add(doff + x).cast(), packed) };
                        x += 8;
                    }
                    if x + 4 <= w {
                        // SAFETY: `x + 4 <= w <= 128` (`mid` has stride 128, so `x + 8 <= 128` for `x <= 120`).
                        let (lo, _) = unsafe { v8_i16_dot(&mid[y..], x, fv) };
                        let lo = _mm_srai_epi32(_mm_add_epi32(lo, rnd_v), 10);
                        let packed = _mm_packus_epi16(_mm_packs_epi32(lo, lo), _mm_setzero_si128());
                        // SAFETY: `doff + x + 4 <= dst.len()`.
                        unsafe {
                            (dptr_base.add(doff + x) as *mut i32)
                                .write_unaligned(_mm_cvtsi128_si32(packed));
                        }
                        x += 4;
                    }
                    while x < w {
                        dst[doff + x] =
                            ((dot8_i16_v(&mid[y..], x, fv) + 512) >> 10).clamp(0, 255) as u8;
                        x += 1;
                    }
                    doff = doff.wrapping_add_signed(dst_stride);
                }
            }
            (Some(fh), None) => {
                let kh = filter_pairs_8(fh);
                let rnd = _mm_set1_epi16(34);
                let mut soff = src_off - 3;
                let mut doff = dst_off;
                for _ in 0..h {
                    let mut x = 0;
                    while x + 8 <= w {
                        let avail = slen - (soff + x);
                        // SAFETY: `soff + x` has at least 15 bytes in `src`.
                        let s = unsafe { load_h_15(sptr_base.add(soff + x), avail) };
                        let sum = h8_dot(s, &kh);
                        let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd), 6);
                        let packed = _mm_packus_epi16(out, out);
                        // SAFETY: `doff + x + 8 <= dst.len()`.
                        unsafe { _mm_storel_epi64(dptr_base.add(doff + x).cast(), packed) };
                        x += 8;
                    }
                    if x + 4 <= w {
                        let avail = slen - (soff + x);
                        // SAFETY: `soff + x` has at least 11 bytes in `src`.
                        let s = unsafe { load_h_11(sptr_base.add(soff + x), avail) };
                        let sum = h8_dot(s, &kh);
                        let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd), 6);
                        let packed = _mm_packus_epi16(out, out);
                        // SAFETY: `doff + x + 4 <= dst.len()`.
                        unsafe {
                            (dptr_base.add(doff + x) as *mut i32)
                                .write_unaligned(_mm_cvtsi128_si32(packed));
                        }
                        x += 4;
                    }
                    while x < w {
                        dst[doff + x] = ((dot8_u8_h(&src[soff + x..soff + x + 8], fh) + 34) >> 6)
                            .clamp(0, 255) as u8;
                        x += 1;
                    }
                    soff = soff.wrapping_add_signed(src_stride);
                    doff = doff.wrapping_add_signed(dst_stride);
                }
            }
            (None, Some(fv)) => {
                let kv = filter_pairs_8(fv);
                let rnd = _mm_set1_epi16(32);
                let mut soff = src_off.wrapping_add_signed(-3 * src_stride);
                let mut doff = dst_off;
                for _ in 0..h {
                    let mut x = 0;
                    while x + 8 <= w {
                        // SAFETY: 8 rows of 8 bytes at `soff + x` verified in bounds.
                        let sum =
                            unsafe { v8_u8_dot(sptr_base.add(soff + x), src_stride, &kv, true) };
                        let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd), 6);
                        let packed = _mm_packus_epi16(out, out);
                        // SAFETY: `doff + x + 8 <= dst.len()`.
                        unsafe { _mm_storel_epi64(dptr_base.add(doff + x).cast(), packed) };
                        x += 8;
                    }
                    if x + 4 <= w {
                        // SAFETY: 8 rows of 4 bytes at `soff + x` verified in bounds.
                        let sum =
                            unsafe { v8_u8_dot(sptr_base.add(soff + x), src_stride, &kv, false) };
                        let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd), 6);
                        let packed = _mm_packus_epi16(out, out);
                        // SAFETY: `doff + x + 4 <= dst.len()`.
                        unsafe {
                            (dptr_base.add(doff + x) as *mut i32)
                                .write_unaligned(_mm_cvtsi128_si32(packed));
                        }
                        x += 4;
                    }
                    while x < w {
                        let mut sum = 0i32;
                        for r in 0..8 {
                            sum += i32::from(
                                src[soff.wrapping_add_signed(r as isize * src_stride) + x],
                            ) * i32::from(fv[r]);
                        }
                        dst[doff + x] = ((sum + 32) >> 6).clamp(0, 255) as u8;
                        x += 1;
                    }
                    soff = soff.wrapping_add_signed(src_stride);
                    doff = doff.wrapping_add_signed(dst_stride);
                }
            }
            (None, None) => {
                put_8tap_scalar(
                    dst, dst_off, dst_stride, src, src_off, src_stride, w, h, None, None,
                );
            }
        }
    }

    #[target_feature(enable = "ssse3")]
    pub(super) unsafe fn prep_8tap_ssse3(
        tmp: &mut [i16],
        src: &[u8],
        src_off: usize,
        src_stride: isize,
        w: usize,
        h: usize,
        fh: Option<&[i8; 8]>,
        fv: Option<&[i8; 8]>,
    ) {
        if w < 4 {
            prep_8tap_scalar(tmp, src, src_off, src_stride, w, h, fh, fv);
            return;
        }
        let sptr_base = src.as_ptr();
        let tptr_base = tmp.as_mut_ptr();
        let slen = src.len();

        match (fh, fv) {
            (Some(fh), Some(fv)) => {
                let kh = filter_pairs_8(fh);
                let tmp_h = h + 7;
                let mut mid = [[0i16; 128]; 135];
                let rnd_h = _mm_set1_epi16(2);
                let mut soff = src_off.wrapping_add_signed(-3 * src_stride) - 3;
                for row in &mut mid[..tmp_h] {
                    let mut x = 0;
                    while x + 8 <= w {
                        let avail = slen - (soff + x);
                        // SAFETY: `soff + x` has >= 15 bytes in `src`.
                        let s = unsafe { load_h_15(sptr_base.add(soff + x), avail) };
                        let sum = h8_dot(s, &kh);
                        let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd_h), 2);
                        // SAFETY: `x + 8 <= w <= 128`.
                        unsafe { _mm_storeu_si128(row.as_mut_ptr().add(x).cast(), out) };
                        x += 8;
                    }
                    if x + 4 <= w {
                        let avail = slen - (soff + x);
                        // SAFETY: `soff + x` has >= 11 bytes in `src`.
                        let s = unsafe { load_h_11(sptr_base.add(soff + x), avail) };
                        let sum = h8_dot(s, &kh);
                        let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd_h), 2);
                        // SAFETY: `x + 4 <= w <= 128`.
                        unsafe { _mm_storel_epi64(row.as_mut_ptr().add(x).cast(), out) };
                        x += 4;
                    }
                    while x < w {
                        row[x] = ((dot8_u8_h(&src[soff + x..soff + x + 8], fh) + 2) >> 2) as i16;
                        x += 1;
                    }
                    soff = soff.wrapping_add_signed(src_stride);
                }
                let rnd_v = _mm_set1_epi32(32);
                for y in 0..h {
                    let toff = y * w;
                    let mut x = 0;
                    while x + 8 <= w {
                        // SAFETY: `x + 8 <= w <= 128`, `mid[y..]` has >= 8 rows.
                        let (lo, hi) = unsafe { v8_i16_dot(&mid[y..], x, fv) };
                        let lo = _mm_srai_epi32(_mm_add_epi32(lo, rnd_v), 6);
                        let hi = _mm_srai_epi32(_mm_add_epi32(hi, rnd_v), 6);
                        let out = _mm_packs_epi32(lo, hi);
                        // SAFETY: `toff + x + 8 <= w * h <= tmp.len()`.
                        unsafe { _mm_storeu_si128(tptr_base.add(toff + x).cast(), out) };
                        x += 8;
                    }
                    if x + 4 <= w {
                        // SAFETY: `x + 4 <= w <= 128`.
                        let (lo, _) = unsafe { v8_i16_dot(&mid[y..], x, fv) };
                        let lo = _mm_srai_epi32(_mm_add_epi32(lo, rnd_v), 6);
                        let out = _mm_packs_epi32(lo, lo);
                        // SAFETY: `toff + x + 4 <= w * h <= tmp.len()`.
                        unsafe { _mm_storel_epi64(tptr_base.add(toff + x).cast(), out) };
                        x += 4;
                    }
                    while x < w {
                        tmp[toff + x] = ((dot8_i16_v(&mid[y..], x, fv) + 32) >> 6) as i16;
                        x += 1;
                    }
                }
            }
            (Some(fh), None) => {
                let kh = filter_pairs_8(fh);
                let rnd = _mm_set1_epi16(2);
                let mut soff = src_off - 3;
                for y in 0..h {
                    let toff = y * w;
                    let mut x = 0;
                    while x + 8 <= w {
                        let avail = slen - (soff + x);
                        // SAFETY: `soff + x` has >= 15 bytes in `src`.
                        let s = unsafe { load_h_15(sptr_base.add(soff + x), avail) };
                        let sum = h8_dot(s, &kh);
                        let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd), 2);
                        // SAFETY: `toff + x + 8 <= tmp.len()`.
                        unsafe { _mm_storeu_si128(tptr_base.add(toff + x).cast(), out) };
                        x += 8;
                    }
                    if x + 4 <= w {
                        let avail = slen - (soff + x);
                        // SAFETY: `soff + x` has >= 11 bytes in `src`.
                        let s = unsafe { load_h_11(sptr_base.add(soff + x), avail) };
                        let sum = h8_dot(s, &kh);
                        let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd), 2);
                        // SAFETY: `toff + x + 4 <= tmp.len()`.
                        unsafe { _mm_storel_epi64(tptr_base.add(toff + x).cast(), out) };
                        x += 4;
                    }
                    while x < w {
                        tmp[toff + x] =
                            ((dot8_u8_h(&src[soff + x..soff + x + 8], fh) + 2) >> 2) as i16;
                        x += 1;
                    }
                    soff = soff.wrapping_add_signed(src_stride);
                }
            }
            (None, Some(fv)) => {
                let kv = filter_pairs_8(fv);
                let rnd = _mm_set1_epi16(2);
                let mut soff = src_off.wrapping_add_signed(-3 * src_stride);
                for y in 0..h {
                    let toff = y * w;
                    let mut x = 0;
                    while x + 8 <= w {
                        // SAFETY: 8 rows of 8 bytes verified in bounds.
                        let sum =
                            unsafe { v8_u8_dot(sptr_base.add(soff + x), src_stride, &kv, true) };
                        let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd), 2);
                        // SAFETY: `toff + x + 8 <= tmp.len()`.
                        unsafe { _mm_storeu_si128(tptr_base.add(toff + x).cast(), out) };
                        x += 8;
                    }
                    if x + 4 <= w {
                        // SAFETY: 8 rows of 4 bytes verified in bounds.
                        let sum =
                            unsafe { v8_u8_dot(sptr_base.add(soff + x), src_stride, &kv, false) };
                        let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd), 2);
                        // SAFETY: `toff + x + 4 <= tmp.len()`.
                        unsafe { _mm_storel_epi64(tptr_base.add(toff + x).cast(), out) };
                        x += 4;
                    }
                    while x < w {
                        let mut sum = 0i32;
                        for r in 0..8 {
                            sum += i32::from(
                                src[soff.wrapping_add_signed(r as isize * src_stride) + x],
                            ) * i32::from(fv[r]);
                        }
                        tmp[toff + x] = ((sum + 2) >> 2) as i16;
                        x += 1;
                    }
                    soff = soff.wrapping_add_signed(src_stride);
                }
            }
            (None, None) => {
                prep_8tap_scalar(tmp, src, src_off, src_stride, w, h, None, None);
            }
        }
    }

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn avg_sse2(
        dst: &mut [u8],
        dst_off: usize,
        dst_stride: isize,
        tmp1: &[i16],
        tmp2: &[i16],
        w: usize,
        h: usize,
    ) {
        let rnd = _mm_set1_epi16(16);
        let dptr = dst.as_mut_ptr();
        let t1ptr = tmp1.as_ptr();
        let t2ptr = tmp2.as_ptr();
        let mut doff = dst_off;
        for y in 0..h {
            let toff = y * w;
            let mut x = 0;
            while x + 8 <= w {
                // SAFETY: `toff + x + 8 <= w * h <= tmp1/2.len()` and `doff + x + 8 <= dst.len()`.
                unsafe {
                    let a = _mm_loadu_si128(t1ptr.add(toff + x).cast());
                    let b = _mm_loadu_si128(t2ptr.add(toff + x).cast());
                    let s = _mm_srai_epi16(_mm_add_epi16(_mm_add_epi16(a, b), rnd), 5);
                    let p = _mm_packus_epi16(s, s);
                    _mm_storel_epi64(dptr.add(doff + x).cast(), p);
                }
                x += 8;
            }
            while x < w {
                dst[doff + x] = ((i32::from(tmp1[toff + x]) + i32::from(tmp2[toff + x]) + 16) >> 5)
                    .clamp(0, 255) as u8;
                x += 1;
            }
            doff = doff.wrapping_add_signed(dst_stride);
        }
    }

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn w_avg_sse2(
        dst: &mut [u8],
        dst_off: usize,
        dst_stride: isize,
        tmp1: &[i16],
        tmp2: &[i16],
        w: usize,
        h: usize,
        weight: i32,
    ) {
        let w2 = 16 - weight;
        let wpair = _mm_set1_epi32(
            ((weight as i16 as u16) as u32 | (((w2 as i16 as u16) as u32) << 16)) as i32,
        );
        let rnd = _mm_set1_epi32(128);
        let dptr = dst.as_mut_ptr();
        let t1ptr = tmp1.as_ptr();
        let t2ptr = tmp2.as_ptr();
        let mut doff = dst_off;
        for y in 0..h {
            let toff = y * w;
            let mut x = 0;
            while x + 8 <= w {
                // SAFETY: `toff + x + 8 <= w * h <= tmp1/2.len()` and `doff + x + 8 <= dst.len()`.
                unsafe {
                    let a = _mm_loadu_si128(t1ptr.add(toff + x).cast());
                    let b = _mm_loadu_si128(t2ptr.add(toff + x).cast());
                    let lo = _mm_srai_epi32(
                        _mm_add_epi32(_mm_madd_epi16(_mm_unpacklo_epi16(a, b), wpair), rnd),
                        8,
                    );
                    let hi = _mm_srai_epi32(
                        _mm_add_epi32(_mm_madd_epi16(_mm_unpackhi_epi16(a, b), wpair), rnd),
                        8,
                    );
                    let p = _mm_packus_epi16(_mm_packs_epi32(lo, hi), _mm_setzero_si128());
                    _mm_storel_epi64(dptr.add(doff + x).cast(), p);
                }
                x += 8;
            }
            while x < w {
                dst[doff + x] =
                    ((i32::from(tmp1[toff + x]) * weight + i32::from(tmp2[toff + x]) * w2 + 128)
                        >> 8)
                        .clamp(0, 255) as u8;
                x += 1;
            }
            doff = doff.wrapping_add_signed(dst_stride);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::msac::rav1d_msac_init;
    use crate::tables::dav1d_mc_subpel_filters;
    use std::sync::Arc;

    #[test]
    fn msac_simd_matches_scalar() {
        let mut seed = 0x1234_5678_9abc_def0u64;
        let mut next_u32 = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 32) as u32
        };
        let bytes: Arc<[u8]> = (0..4096)
            .map(|_| (next_u32() & 0xff) as u8)
            .collect::<Vec<_>>()
            .into();
        let mut s_simd = MsacContext::default();
        let mut s_ref = MsacContext::default();
        rav1d_msac_init(&mut s_simd, bytes.clone(), 0..bytes.len(), false);
        rav1d_msac_init(&mut s_ref, bytes, 0..4096, false);

        for ns in 1u8..16 {
            let mut cdf_a = [0u16; 16];
            for i in 0..ns as usize {
                cdf_a[i] = 32768 - ((i as u16 + 1) * (32768 / (ns as u16 + 1)));
            }
            cdf_a[ns as usize] = (next_u32() % 33) as u16;
            let mut cdf_b = cdf_a;

            for _ in 0..40 {
                let got = if ns < 4 {
                    msac_decode_symbol_adapt4(&mut s_simd, &mut cdf_a[..4], ns)
                } else if ns < 8 {
                    msac_decode_symbol_adapt8(&mut s_simd, &mut cdf_a[..8], ns)
                } else {
                    msac_decode_symbol_adapt16(&mut s_simd, &mut cdf_a, ns)
                };
                let want = msac_decode_symbol_adapt_scalar(&mut s_ref, &mut cdf_b, ns);
                assert_eq!(got, want, "symbol mismatch for ns={ns}");
                assert_eq!(cdf_a, cdf_b, "cdf mismatch for ns={ns}");
                assert_eq!(
                    (s_simd.dif, s_simd.rng, s_simd.cnt),
                    (s_ref.dif, s_ref.rng, s_ref.cnt)
                );
            }
        }
    }

    #[test]
    fn cdef_simd_matches_scalar() {
        let mut seed = 0xfeed_face_cafe_babeu64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 33) as u32
        };
        for &(w, h) in &[(8, 8), (4, 8), (4, 4)] {
            for dir in 0..8 {
                for &(pri, sec) in &[(15, 4), (60, 0), (0, 4), (9, 2)] {
                    let mut tmp = [i16::MIN; CDEF_TMP_STRIDE * CDEF_TMP_STRIDE];
                    let mut dst_a = vec![0u8; 32 * 16];
                    for y in 0..12 {
                        for x in 0..12 {
                            if (x >= 2 && x < 2 + w && y >= 2 && y < 2 + h) || next() % 4 != 0 {
                                let v = (next() & 0xff) as i16;
                                tmp[y * CDEF_TMP_STRIDE + x] = v;
                                if x >= 2 && x < 2 + w && y >= 2 && y < 2 + h {
                                    dst_a[(y - 2) * 32 + (x - 2)] = v as u8;
                                }
                            }
                        }
                    }
                    let mut dst_b = dst_a.clone();
                    cdef_filter_block_8bit(&mut dst_a, 0, 32, &tmp, pri, sec, dir, 5, w, h);
                    cdef_filter_block_scalar(&mut dst_b, 0, 32, &tmp, pri, sec, dir, 5, w, h);
                    assert_eq!(
                        dst_a, dst_b,
                        "cdef mismatch w={w} h={h} dir={dir} pri={pri} sec={sec}"
                    );
                }
            }
        }
    }

    #[test]
    fn mc_8tap_simd_matches_scalar() {
        let mut seed = 0xdead_beef_0123_4567u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 33) as u32
        };
        let stride = 64isize;
        let src: Vec<u8> = (0..64 * 48).map(|_| (next() & 0xff) as u8).collect();
        let src_off = (6 * stride + 6) as usize;
        for &(w, h) in &[(4, 4), (4, 8), (8, 4), (8, 8), (16, 16), (32, 16)] {
            for ftype in 0..4 {
                for m in [0, 1, 7, 14] {
                    let fh = Some(&dav1d_mc_subpel_filters[ftype][m]);
                    let fv = Some(&dav1d_mc_subpel_filters[ftype][14 - m]);
                    for &(fh_opt, fv_opt) in &[(fh, None), (None, fv), (fh, fv)] {
                        let mut dst_a = vec![0u8; 64 * 48];
                        let mut dst_b = vec![0u8; 64 * 48];
                        put_8tap_8bit(
                            &mut dst_a, 0, stride, &src, src_off, stride, w, h, fh_opt, fv_opt,
                        );
                        put_8tap_scalar(
                            &mut dst_b, 0, stride, &src, src_off, stride, w, h, fh_opt, fv_opt,
                        );
                        assert_eq!(
                            dst_a, dst_b,
                            "put_8tap mismatch w={w} h={h} ftype={ftype} m={m}"
                        );

                        let mut tmp_a = vec![0i16; w * h];
                        let mut tmp_b = vec![0i16; w * h];
                        prep_8tap_8bit(&mut tmp_a, &src, src_off, stride, w, h, fh_opt, fv_opt);
                        prep_8tap_scalar(&mut tmp_b, &src, src_off, stride, w, h, fh_opt, fv_opt);
                        assert_eq!(
                            tmp_a, tmp_b,
                            "prep_8tap mismatch w={w} h={h} ftype={ftype} m={m}"
                        );
                    }
                }
            }
        }
    }
}
