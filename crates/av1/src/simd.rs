//! Checked SIMD entry points for hot 8-bit AV1 kernels (AVX2 / SSE4.1 / SSSE3 /
//! SSE2 on x86-64, with fast portable scalar fallbacks everywhere).
//!
//! This is the only module in `av1` that permits `unsafe` code. Every public
//! function validates slice bounds and preconditions in safe Rust before
//! dispatching to `std::arch` intrinsics, and every `unsafe` block documents
//! why its invariants hold.
use std::cmp;
#[cfg(target_arch = "x86_64")]
use std::sync::atomic::{AtomicU8, Ordering};

use super::msac::{MsacContext, ctx_norm, msac_decode_symbol_adapt_scalar};
use super::tables::DAV1D_CDEF_DIRECTIONS;

const EC_WIN_SIZE: usize = std::mem::size_of::<usize>() << 3;
const CDEF_TMP_STRIDE: usize = 12;

#[cfg(target_arch = "x86_64")]
const CAP_INIT: u8 = 1 << 0;
#[cfg(target_arch = "x86_64")]
const CAP_SSSE3: u8 = 1 << 1;
#[cfg(target_arch = "x86_64")]
const CAP_SSE41: u8 = 1 << 2;
#[cfg(target_arch = "x86_64")]
const CAP_AVX2_BMI2: u8 = 1 << 3;

#[cfg(target_arch = "x86_64")]
static CPU_CAPS: AtomicU8 = AtomicU8::new(0);

#[cfg(target_arch = "x86_64")]
#[cold]
#[inline(never)]
fn init_cpu_caps() -> u8 {
    let mut caps = CAP_INIT;
    if is_x86_feature_detected!("ssse3") {
        caps |= CAP_SSSE3;
    }
    if is_x86_feature_detected!("sse4.1") {
        caps |= CAP_SSE41;
    }
    if is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("bmi1")
        && is_x86_feature_detected!("bmi2")
        && is_x86_feature_detected!("lzcnt")
    {
        caps |= CAP_AVX2_BMI2;
    }
    CPU_CAPS.store(caps, Ordering::Relaxed);
    caps
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn cpu_caps() -> u8 {
    let caps = CPU_CAPS.load(Ordering::Relaxed);
    if caps != 0 { caps } else { init_cpu_caps() }
}

// ============================================================================
// MSAC symbol decode (SSE2 / AVX2+BMI2+LZCNT on x86-64)
// ============================================================================

#[inline(always)]
pub(crate) fn msac_decode_symbol_adapt4(s: &mut MsacContext, cdf: &mut [u16], n_symbols: u8) -> u8 {
    #[cfg(target_arch = "x86_64")]
    {
        if cdf.len() >= 4 && n_symbols < 4 {
            if (cpu_caps() & CAP_AVX2_BMI2) != 0 {
                // SAFETY: AVX2+BMI1+BMI2+LZCNT verified; `cdf.len() >= 4` and `n_symbols < 4`.
                return unsafe { x86::msac_decode_symbol_adapt4_bmi2(s, cdf, n_symbols) };
            }
            // SAFETY: x86-64 guarantees SSE2; `cdf.len() >= 4` and `n_symbols < 4`.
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
            if (cpu_caps() & CAP_AVX2_BMI2) != 0 {
                // SAFETY: AVX2+BMI1+BMI2+LZCNT verified; `cdf.len() >= 8` and `n_symbols < 8`.
                return unsafe { x86::msac_decode_symbol_adapt8_bmi2(s, cdf, n_symbols) };
            }
            // SAFETY: x86-64 guarantees SSE2; `cdf.len() >= 8` and `n_symbols < 8`.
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
            if (cpu_caps() & CAP_AVX2_BMI2) != 0 {
                // SAFETY: AVX2+BMI1+BMI2+LZCNT verified; `cdf.len() >= 16` and `n_symbols < 16`.
                return unsafe { x86::msac_decode_symbol_adapt16_bmi2(s, cdf, n_symbols) };
            }
            // SAFETY: x86-64 guarantees SSE2; `cdf.len() >= 16` and `n_symbols < 16`.
            return unsafe { x86::msac_decode_symbol_adapt16_sse2(s, cdf, n_symbols) };
        }
    }
    msac_decode_symbol_adapt_scalar(s, cdf, n_symbols)
}

#[inline(always)]
pub(crate) fn msac_decode_hi_tok(s: &mut MsacContext, cdf: &mut [u16; 4]) -> u8 {
    #[cfg(target_arch = "x86_64")]
    {
        if (cpu_caps() & CAP_AVX2_BMI2) != 0 {
            // SAFETY: AVX2+BMI1+BMI2+LZCNT verified; `cdf` is `[u16; 4]` (8 bytes).
            return unsafe { x86::msac_decode_hi_tok_bmi2(s, cdf) };
        }
        // SAFETY: x86-64 guarantees SSE2; `cdf` is `[u16; 4]` (8 bytes).
        return unsafe { x86::msac_decode_hi_tok_sse2(s, cdf) };
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let mut tok = 3u8;
        for _ in 0..4 {
            let tok_br = msac_decode_symbol_adapt_scalar(s, cdf, 3);
            tok += tok_br;
            if tok_br < 3 {
                break;
            }
        }
        tok
    }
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
    if (cpu_caps() & CAP_SSE41) != 0 {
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
    #[cfg(target_arch = "x86_64")]
    if (cpu_caps() & CAP_SSE41) != 0 {
        // SAFETY: SSE4.1 checked at runtime; `check_rect_bounds` verified all 8x8 reads.
        return unsafe { x86::cdef_find_dir_sse41(img, img_off, img_stride, variance) };
    }
    cdef_find_dir_scalar(img, img_off, img_stride, variance)
}

pub(crate) fn cdef_find_dir_scalar(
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
// Deblocking loop filter (SSE4.1 on x86-64 + portable scalar fallback)
// ============================================================================

fn check_lf_bounds_n(
    len: usize,
    base_off: usize,
    stridea: isize,
    strideb: isize,
    min_b: isize,
    max_b: isize,
    n_lines: isize,
) -> bool {
    for idx in [0isize, n_lines - 1] {
        let Some(row_off) = base_off.checked_add_signed(idx * stridea) else {
            return false;
        };
        for b in [min_b, max_b] {
            let Some(pos) = row_off.checked_add_signed(b * strideb) else {
                return false;
            };
            if pos >= len {
                return false;
            }
        }
    }
    true
}

#[inline]
pub(crate) fn loop_filter_8bit_n(
    plane: &mut [u8],
    base_off: usize,
    e: u8,
    i: u8,
    h: u8,
    stridea: isize,
    strideb: isize,
    wd: i32,
    wide8: bool,
) {
    let (min_b, max_b): (isize, isize) = if wd >= 16 {
        (-7, 6)
    } else if wd > 6 {
        (-4, 3)
    } else if wd > 4 {
        (-3, 2)
    } else {
        (-2, 1)
    };
    let n_lines = if wide8 { 8 } else { 4 };
    assert!(check_lf_bounds_n(
        plane.len(),
        base_off,
        stridea,
        strideb,
        min_b,
        max_b,
        n_lines
    ));
    #[cfg(target_arch = "x86_64")]
    if (stridea == 1 || strideb == 1) && (cpu_caps() & CAP_SSE41) != 0 {
        if wide8 {
            // SAFETY: SSE4.1 checked at runtime; `check_lf_bounds_n` verified all 8 lines
            // across `[min_b..=max_b]` are strictly within `plane`.
            unsafe {
                x86::loop_filter_sse41_8(plane, base_off, e, i, h, stridea, strideb, wd);
            }
        } else {
            // SAFETY: SSE4.1 checked at runtime; `check_lf_bounds_n` verified all 4 lines
            // across `[min_b..=max_b]` are strictly within `plane`.
            unsafe {
                x86::loop_filter_sse41(plane, base_off, e, i, h, stridea, strideb, wd);
            }
        }
        return;
    }
    loop_filter_scalar(plane, base_off, e, i, h, stridea, strideb, wd);
    if wide8 {
        loop_filter_scalar(
            plane,
            base_off.wrapping_add_signed(4 * stridea),
            e,
            i,
            h,
            stridea,
            strideb,
            wd,
        );
    }
}

#[inline]
pub(crate) fn loop_filter_8bit(
    plane: &mut [u8],
    base_off: usize,
    e: u8,
    i: u8,
    h: u8,
    stridea: isize,
    strideb: isize,
    wd: i32,
) {
    loop_filter_8bit_n(plane, base_off, e, i, h, stridea, strideb, wd, false);
}

pub(crate) fn loop_filter_scalar(
    plane: &mut [u8],
    base_off: usize,
    e: u8,
    i: u8,
    h: u8,
    stridea: isize,
    strideb: isize,
    wd: i32,
) {
    let [f, e, i, h] = [1i32, i32::from(e), i32::from(i), i32::from(h)];
    for idx in 0..4isize {
        let row_off = base_off.wrapping_add_signed(idx * stridea);
        let get = |plane: &[u8], b: isize| -> i32 {
            plane[row_off.wrapping_add_signed(strideb * b)] as i32
        };
        let set = |plane: &mut [u8], b: isize, px: i32| {
            plane[row_off.wrapping_add_signed(strideb * b)] = px as u8;
        };
        let set_clip = |plane: &mut [u8], b: isize, px: i32| {
            plane[row_off.wrapping_add_signed(strideb * b)] = px.clamp(0, 255) as u8;
        };

        let (mut p6, mut p5, mut p4, mut p3, mut p2) = (0, 0, 0, 0, 0);
        let p1 = get(plane, -2);
        let p0 = get(plane, -1);
        let q0 = get(plane, 0);
        let q1 = get(plane, 1);
        let (mut q2, mut q3, mut q4, mut q5, mut q6) = (0, 0, 0, 0, 0);
        let mut flat8out = false;
        let mut flat8in = false;

        let mut fm = (p1 - p0).abs() <= i
            && (q1 - q0).abs() <= i
            && (p0 - q0).abs() * 2 + ((p1 - q1).abs() >> 1) <= e;
        if wd > 4 {
            p2 = get(plane, -3);
            q2 = get(plane, 2);
            fm &= (p2 - p1).abs() <= i && (q2 - q1).abs() <= i;
            if wd > 6 {
                p3 = get(plane, -4);
                q3 = get(plane, 3);
                fm &= (p3 - p2).abs() <= i && (q3 - q2).abs() <= i;
            }
        }
        if !fm {
            continue;
        }
        if wd >= 16 {
            p6 = get(plane, -7);
            p5 = get(plane, -6);
            p4 = get(plane, -5);
            q4 = get(plane, 4);
            q5 = get(plane, 5);
            q6 = get(plane, 6);
            flat8out = (p6 - p0).abs() <= f
                && (p5 - p0).abs() <= f
                && (p4 - p0).abs() <= f
                && (q4 - q0).abs() <= f
                && (q5 - q0).abs() <= f
                && (q6 - q0).abs() <= f;
        }
        if wd >= 6 {
            flat8in = (p2 - p0).abs() <= f
                && (p1 - p0).abs() <= f
                && (q1 - q0).abs() <= f
                && (q2 - q0).abs() <= f;
        }
        if wd >= 8 {
            flat8in &= (p3 - p0).abs() <= f && (q3 - q0).abs() <= f;
        }
        if wd >= 16 && flat8out && flat8in {
            set(
                plane,
                -6,
                (p6 * 7 + p5 * 2 + p4 * 2 + p3 + p2 + p1 + p0 + q0 + 8) >> 4,
            );
            set(
                plane,
                -5,
                (p6 * 5 + p5 * 2 + p4 * 2 + p3 * 2 + p2 + p1 + p0 + q0 + q1 + 8) >> 4,
            );
            set(
                plane,
                -4,
                (p6 * 4 + p5 + p4 * 2 + p3 * 2 + p2 * 2 + p1 + p0 + q0 + q1 + q2 + 8) >> 4,
            );
            set(
                plane,
                -3,
                (p6 * 3 + p5 + p4 + p3 * 2 + p2 * 2 + p1 * 2 + p0 + q0 + q1 + q2 + q3 + 8) >> 4,
            );
            set(
                plane,
                -2,
                (p6 * 2 + p5 + p4 + p3 + p2 * 2 + p1 * 2 + p0 * 2 + q0 + q1 + q2 + q3 + q4 + 8)
                    >> 4,
            );
            set(
                plane,
                -1,
                (p6 + p5 + p4 + p3 + p2 + p1 * 2 + p0 * 2 + q0 * 2 + q1 + q2 + q3 + q4 + q5 + 8)
                    >> 4,
            );
            set(
                plane,
                0,
                (p5 + p4 + p3 + p2 + p1 + p0 * 2 + q0 * 2 + q1 * 2 + q2 + q3 + q4 + q5 + q6 + 8)
                    >> 4,
            );
            set(
                plane,
                1,
                (p4 + p3 + p2 + p1 + p0 + q0 * 2 + q1 * 2 + q2 * 2 + q3 + q4 + q5 + q6 * 2 + 8)
                    >> 4,
            );
            set(
                plane,
                2,
                (p3 + p2 + p1 + p0 + q0 + q1 * 2 + q2 * 2 + q3 * 2 + q4 + q5 + q6 * 3 + 8) >> 4,
            );
            set(
                plane,
                3,
                (p2 + p1 + p0 + q0 + q1 + q2 * 2 + q3 * 2 + q4 * 2 + q5 + q6 * 4 + 8) >> 4,
            );
            set(
                plane,
                4,
                (p1 + p0 + q0 + q1 + q2 + q3 * 2 + q4 * 2 + q5 * 2 + q6 * 5 + 8) >> 4,
            );
            set(
                plane,
                5,
                (p0 + q0 + q1 + q2 + q3 + q4 * 2 + q5 * 2 + q6 * 7 + 8) >> 4,
            );
        } else if wd >= 8 && flat8in {
            set(plane, -3, (p3 * 3 + 2 * p2 + p1 + p0 + q0 + 4) >> 3);
            set(plane, -2, (p3 * 2 + p2 + 2 * p1 + p0 + q0 + q1 + 4) >> 3);
            set(plane, -1, (p3 + p2 + p1 + 2 * p0 + q0 + q1 + q2 + 4) >> 3);
            set(plane, 0, (p2 + p1 + p0 + 2 * q0 + q1 + q2 + q3 + 4) >> 3);
            set(plane, 1, (p1 + p0 + q0 + 2 * q1 + q2 + q3 * 2 + 4) >> 3);
            set(plane, 2, (p0 + q0 + q1 + 2 * q2 + q3 * 3 + 4) >> 3);
        } else if wd == 6 && flat8in {
            set(plane, -2, (p2 * 3 + 2 * p1 + 2 * p0 + q0 + 4) >> 3);
            set(plane, -1, (p2 + 2 * p1 + 2 * p0 + 2 * q0 + q1 + 4) >> 3);
            set(plane, 0, (p1 + 2 * p0 + 2 * q0 + 2 * q1 + q2 + 4) >> 3);
            set(plane, 1, (p0 + 2 * q0 + 2 * q1 + q2 * 3 + 4) >> 3);
        } else {
            let hev = (p1 - p0).abs() > h || (q1 - q0).abs() > h;
            if hev {
                let f = (p1 - q1).clamp(-128, 127);
                let f = (3 * (q0 - p0) + f).clamp(-128, 127);
                let f1 = cmp::min(f + 4, 127) >> 3;
                let f2 = cmp::min(f + 3, 127) >> 3;
                set_clip(plane, -1, p0 + f2);
                set_clip(plane, 0, q0 - f1);
            } else {
                let f = (3 * (q0 - p0)).clamp(-128, 127);
                let f1 = cmp::min(f + 4, 127) >> 3;
                let f2 = cmp::min(f + 3, 127) >> 3;
                set_clip(plane, -1, p0 + f2);
                set_clip(plane, 0, q0 - f1);
                let f = (f1 + 1) >> 1;
                set_clip(plane, -2, p1 + f);
                set_clip(plane, 1, q1 - f);
            }
        }
    }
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
        if (cpu_caps() & CAP_SSSE3) != 0 {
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
        if (cpu_caps() & CAP_SSSE3) != 0 {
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
fn dot8_i16_v_strided(mid: &[i16], mid_stride: usize, y: usize, x: usize, f: &[i8; 8]) -> i32 {
    let base = y * mid_stride + x;
    i32::from(mid[base]) * i32::from(f[0])
        + i32::from(mid[base + mid_stride]) * i32::from(f[1])
        + i32::from(mid[base + 2 * mid_stride]) * i32::from(f[2])
        + i32::from(mid[base + 3 * mid_stride]) * i32::from(f[3])
        + i32::from(mid[base + 4 * mid_stride]) * i32::from(f[4])
        + i32::from(mid[base + 5 * mid_stride]) * i32::from(f[5])
        + i32::from(mid[base + 6 * mid_stride]) * i32::from(f[6])
        + i32::from(mid[base + 7 * mid_stride]) * i32::from(f[7])
}

#[inline(always)]
fn with_mc_mid<R>(w: usize, h: usize, f: impl FnOnce(&mut [i16], usize) -> R) -> R {
    if w <= 16 && h <= 16 {
        let mut buf = [0i16; 16 * 23];
        f(&mut buf, 16)
    } else if w <= 64 && h <= 64 {
        let mut buf = [0i16; 64 * 71];
        f(&mut buf, 64)
    } else {
        let mut buf = [0i16; 128 * 135];
        f(&mut buf, 128)
    }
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
            with_mc_mid(w, h, |mid, mid_stride| {
                let mut soff = src_off.wrapping_add_signed(-3 * src_stride) - 3;
                for y in 0..tmp_h {
                    let row = &mut mid[y * mid_stride..y * mid_stride + w];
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
                        drow[x] = ((dot8_i16_v_strided(mid, mid_stride, y, x, fv) + 512) >> 10)
                            .clamp(0, 255) as u8;
                    }
                    doff = doff.wrapping_add_signed(dst_stride);
                }
            });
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
            with_mc_mid(w, h, |mid, mid_stride| {
                let mut soff = src_off.wrapping_add_signed(-3 * src_stride) - 3;
                for y in 0..tmp_h {
                    let row = &mut mid[y * mid_stride..y * mid_stride + w];
                    let srow = &src[soff..soff + w + 7];
                    for x in 0..w {
                        row[x] = ((dot8_u8_h(&srow[x..x + 8], fh) + 2) >> 2) as i16;
                    }
                    soff = soff.wrapping_add_signed(src_stride);
                }
                for y in 0..h {
                    let trow = &mut tmp[y * w..y * w + w];
                    for x in 0..w {
                        trow[x] =
                            ((dot8_i16_v_strided(mid, mid_stride, y, x, fv) + 32) >> 6) as i16;
                    }
                }
            });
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

    /// Precomputed `EC_MIN_PROB * (n_symbols - i) ^ 0x8000` for signed `pcmpgtw`.
    static MIN_PROB_LO_BIASED: [[i16; 8]; 16] = {
        let mut t = [[0i16; 8]; 16];
        let mut n = 0;
        while n < 16 {
            let mut i = 0;
            while i < 8 {
                let p = if i < n { ((n - i) * 4) as i16 } else { 0 };
                t[n][i] = p ^ i16::MIN;
                i += 1;
            }
            n += 1;
        }
        t
    };

    static MIN_PROB_HI_BIASED: [[i16; 8]; 16] = {
        let mut t = [[0i16; 8]; 16];
        let mut n = 0;
        while n < 16 {
            let mut i = 0;
            while i < 8 {
                let idx = i + 8;
                let p = if idx < n { ((n - idx) * 4) as i16 } else { 0 };
                t[n][i] = p ^ i16::MIN;
                i += 1;
            }
            n += 1;
        }
        t
    };

    static CDF_BIAS: [[i16; 8]; 8] = {
        let mut t = [[0i16; 8]; 8];
        let mut r = 0;
        while r < 8 {
            let b = (0x8000u16 | ((1u16 << r) - 1)) as i16;
            let mut i = 0;
            while i < 8 {
                t[r][i] = b;
                i += 1;
            }
            r += 1;
        }
        t
    };

    #[inline(always)]
    #[target_feature(enable = "avx2")]
    fn update_cdf_vec(cdf_v: __m128i, gt_mask: __m128i, active: __m128i, rate: u16) -> __m128i {
        let rate_v = _mm_cvtsi32_si128(i32::from(rate));
        // SAFETY: `rate` is in `4..=7 < 8`.
        let bias_v = unsafe { _mm_loadu_si128(CDF_BIAS[(rate & 7) as usize].as_ptr().cast()) };
        let bias = _mm_and_si128(gt_mask, bias_v);
        let delta = _mm_and_si128(_mm_sra_epi16(_mm_add_epi16(cdf_v, bias), rate_v), active);
        _mm_sub_epi16(cdf_v, delta)
    }

    #[target_feature(enable = "avx2,bmi1,bmi2,lzcnt")]
    pub(super) unsafe fn msac_decode_symbol_adapt4_bmi2(
        s: &mut MsacContext,
        cdf: &mut [u16],
        n_symbols: u8,
    ) -> u8 {
        let ns = n_symbols as usize;
        // SAFETY: caller verified `cdf.len() >= 4` and `ns < 4`.
        let cdf_v = unsafe { _mm_loadl_epi64(cdf.as_ptr().cast()) };
        let rng = s.rng;
        let dif = s.dif;
        let c = ((dif >> (EC_WIN_SIZE - 16)) as u16) ^ 0x8000;
        let c_v = _mm_set1_epi16(c as i16);
        let r_v = _mm_set1_epi16((rng & 0xff00) as i16);
        let mask6 = _mm_set1_epi16(0xffc0u16 as i16);

        let cdf_hi = _mm_slli_epi16(_mm_and_si128(cdf_v, mask6), 1);
        let prod = _mm_mulhi_epu16(cdf_hi, r_v);
        // SAFETY: `ns < 4 < 16`.
        let minp = unsafe { _mm_loadu_si128(MIN_PROB_LO_BIASED[ns].as_ptr().cast()) };
        let v_b = _mm_add_epi16(prod, minp);

        let gt_mask = _mm_cmpgt_epi16(v_b, c_v);
        let v64 = (_mm_cvtsi128_si64(v_b) as u64) ^ 0x8000_8000_8000_8000u64;
        let uv = (v64 << 16) | u64::from(rng as u16);

        let inv_mask = (!_mm_movemask_epi8(gt_mask)) as u32;
        let tz = inv_mask.trailing_zeros();
        let pair = (uv >> ((tz & !1) << 3)) as u32;
        let u = pair & 0xffff;
        let v = pair >> 16;

        let new_rng = u - v;
        let d = (new_rng.leading_zeros() as i32) - 16;
        let new_dif = dif.wrapping_sub((v as usize) << (EC_WIN_SIZE - 16));
        let cnt = s.cnt;
        s.dif = new_dif << d;
        s.rng = new_rng << d;
        s.cnt = cnt - d;
        if (cnt as u32) < (d as u32) {
            crate::msac::ctx_refill(s);
        }

        if s.allow_update_cdf {
            // SAFETY: caller verified `ns < 4 <= cdf.len()`.
            let count = unsafe { *cdf.get_unchecked(ns) };
            let rate = 4 + (count >> 4) + u16::from(n_symbols > 2);
            // SAFETY: `ns < 4 < 16`.
            let active = unsafe { _mm_loadu_si128(ACTIVE_LO[ns].as_ptr().cast()) };
            let updated = update_cdf_vec(cdf_v, gt_mask, active, rate);
            // SAFETY: caller verified `cdf.len() >= 4`.
            unsafe {
                _mm_storel_epi64(cdf.as_mut_ptr().cast(), updated);
                *cdf.get_unchecked_mut(ns) = count + u16::from(count < 32);
            }
        }
        (tz >> 1) as u8
    }

    #[target_feature(enable = "avx2,bmi1,bmi2,lzcnt")]
    pub(super) unsafe fn msac_decode_symbol_adapt8_bmi2(
        s: &mut MsacContext,
        cdf: &mut [u16],
        n_symbols: u8,
    ) -> u8 {
        let ns = n_symbols as usize;
        // SAFETY: caller verified `cdf.len() >= 8` and `ns < 8`.
        let cdf_v = unsafe { _mm_loadu_si128(cdf.as_ptr().cast()) };
        let rng = s.rng;
        let dif = s.dif;
        let c = ((dif >> (EC_WIN_SIZE - 16)) as u16) ^ 0x8000;
        let c_v = _mm_set1_epi16(c as i16);
        let r_v = _mm_set1_epi16((rng & 0xff00) as i16);
        let mask6 = _mm_set1_epi16(0xffc0u16 as i16);

        let cdf_hi = _mm_slli_epi16(_mm_and_si128(cdf_v, mask6), 1);
        let prod = _mm_mulhi_epu16(cdf_hi, r_v);
        // SAFETY: `ns < 8 < 16`.
        let minp = unsafe { _mm_loadu_si128(MIN_PROB_LO_BIASED[ns].as_ptr().cast()) };
        let v_b = _mm_add_epi16(prod, minp);

        let gt_mask = _mm_cmpgt_epi16(v_b, c_v);
        let v_lo = (_mm_cvtsi128_si64(v_b) as u64) ^ 0x8000_8000_8000_8000u64;
        let v_hi = (_mm_cvtsi128_si64(_mm_srli_si128::<8>(v_b)) as u64) ^ 0x8000_8000_8000_8000u64;
        let v128 = (u128::from(v_hi) << 64) | u128::from(v_lo);
        let uv128 = (v128 << 16) | u128::from(rng as u16);

        let inv_mask = (!_mm_movemask_epi8(gt_mask)) as u32;
        let tz = inv_mask.trailing_zeros();
        let pair = (uv128 >> ((tz & !1) << 3)) as u32;
        let u = pair & 0xffff;
        let v = pair >> 16;

        let new_rng = u - v;
        let d = (new_rng.leading_zeros() as i32) - 16;
        let new_dif = dif.wrapping_sub((v as usize) << (EC_WIN_SIZE - 16));
        let cnt = s.cnt;
        s.dif = new_dif << d;
        s.rng = new_rng << d;
        s.cnt = cnt - d;
        if (cnt as u32) < (d as u32) {
            crate::msac::ctx_refill(s);
        }

        if s.allow_update_cdf {
            // SAFETY: caller verified `ns < 8 <= cdf.len()`.
            let count = unsafe { *cdf.get_unchecked(ns) };
            let rate = 4 + (count >> 4) + u16::from(n_symbols > 2);
            // SAFETY: `ns < 8 < 16`.
            let active = unsafe { _mm_loadu_si128(ACTIVE_LO[ns].as_ptr().cast()) };
            let updated = update_cdf_vec(cdf_v, gt_mask, active, rate);
            // SAFETY: caller verified `cdf.len() >= 8`.
            unsafe {
                _mm_storeu_si128(cdf.as_mut_ptr().cast(), updated);
                *cdf.get_unchecked_mut(ns) = count + u16::from(count < 32);
            }
        }
        (tz >> 1) as u8
    }

    #[target_feature(enable = "avx2,bmi1,bmi2,lzcnt")]
    pub(super) unsafe fn msac_decode_symbol_adapt16_bmi2(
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
        let rng = s.rng;
        let dif = s.dif;
        let c = ((dif >> (EC_WIN_SIZE - 16)) as u16) ^ 0x8000;
        let c_v = _mm_set1_epi16(c as i16);
        let r_v = _mm_set1_epi16((rng & 0xff00) as i16);
        let mask6 = _mm_set1_epi16(0xffc0u16 as i16);

        let p_lo = _mm_mulhi_epu16(_mm_slli_epi16(_mm_and_si128(cdf_lo, mask6), 1), r_v);
        let p_hi = _mm_mulhi_epu16(_mm_slli_epi16(_mm_and_si128(cdf_hi, mask6), 1), r_v);
        // SAFETY: `ns < 16`.
        let (mp_lo, mp_hi) = unsafe {
            (
                _mm_loadu_si128(MIN_PROB_LO_BIASED[ns].as_ptr().cast()),
                _mm_loadu_si128(MIN_PROB_HI_BIASED[ns].as_ptr().cast()),
            )
        };
        let v_lo_b = _mm_add_epi16(p_lo, mp_lo);
        let v_hi_b = _mm_add_epi16(p_hi, mp_hi);

        let gt_lo = _mm_cmpgt_epi16(v_lo_b, c_v);
        let gt_hi = _mm_cmpgt_epi16(v_hi_b, c_v);
        let gt_bits = (_mm_movemask_epi8(gt_lo) as u32) | ((_mm_movemask_epi8(gt_hi) as u32) << 16);
        let val = ((!gt_bits).trailing_zeros() >> 1) as usize;

        let lo128 = (u128::from(
            (_mm_cvtsi128_si64(_mm_srli_si128::<8>(v_lo_b)) as u64) ^ 0x8000_8000_8000_8000u64,
        ) << 64)
            | u128::from((_mm_cvtsi128_si64(v_lo_b) as u64) ^ 0x8000_8000_8000_8000u64);
        let hi128 = (u128::from(
            (_mm_cvtsi128_si64(_mm_srli_si128::<8>(v_hi_b)) as u64) ^ 0x8000_8000_8000_8000u64,
        ) << 64)
            | u128::from((_mm_cvtsi128_si64(v_hi_b) as u64) ^ 0x8000_8000_8000_8000u64);
        let get_lane = |idx: usize| -> u32 {
            if idx < 8 {
                ((lo128 >> (idx << 4)) & 0xffff) as u32
            } else {
                ((hi128 >> ((idx - 8) << 4)) & 0xffff) as u32
            }
        };
        let v = get_lane(val);
        let u = if val == 0 { rng } else { get_lane(val - 1) };

        let new_rng = u - v;
        let d = (new_rng.leading_zeros() as i32) - 16;
        let new_dif = dif.wrapping_sub((v as usize) << (EC_WIN_SIZE - 16));
        let cnt = s.cnt;
        s.dif = new_dif << d;
        s.rng = new_rng << d;
        s.cnt = cnt - d;
        if (cnt as u32) < (d as u32) {
            crate::msac::ctx_refill(s);
        }

        if s.allow_update_cdf {
            // SAFETY: caller verified `ns < 16 <= cdf.len()`.
            let count = unsafe { *cdf.get_unchecked(ns) };
            let rate = 4 + (count >> 4) + u16::from(n_symbols > 2);
            // SAFETY: `ns < 16`.
            let (act_lo, act_hi) = unsafe {
                (
                    _mm_loadu_si128(ACTIVE_LO[ns].as_ptr().cast()),
                    _mm_loadu_si128(ACTIVE_HI[ns].as_ptr().cast()),
                )
            };
            let up_lo = update_cdf_vec(cdf_lo, gt_lo, act_lo, rate);
            let up_hi = update_cdf_vec(cdf_hi, gt_hi, act_hi, rate);
            // SAFETY: caller verified `cdf.len() >= 16`.
            unsafe {
                _mm_storeu_si128(cdf.as_mut_ptr().cast(), up_lo);
                _mm_storeu_si128(cdf.as_mut_ptr().add(8).cast(), up_hi);
                *cdf.get_unchecked_mut(ns) = count + u16::from(count < 32);
            }
        }
        val as u8
    }

    #[target_feature(enable = "avx2,bmi1,bmi2,lzcnt")]
    pub(super) unsafe fn msac_decode_hi_tok_bmi2(s: &mut MsacContext, cdf: &mut [u16; 4]) -> u8 {
        // SAFETY: `cdf` is `[u16; 4]` (8 bytes).
        let mut cdf_v = unsafe { _mm_loadl_epi64(cdf.as_ptr().cast()) };
        let mut count = cdf[3];
        let mask6 = _mm_set1_epi16(0xffc0u16 as i16);
        // SAFETY: `MIN_PROB_LO_BIASED[3]` and `ACTIVE_LO[3]` are 16 bytes.
        let (minp, active) = unsafe {
            (
                _mm_loadu_si128(MIN_PROB_LO_BIASED[3].as_ptr().cast()),
                _mm_loadu_si128(ACTIVE_LO[3].as_ptr().cast()),
            )
        };
        let mut tok = 3u8;

        for _ in 0..4 {
            let rng = s.rng;
            let dif = s.dif;
            let c = ((dif >> (EC_WIN_SIZE - 16)) as u16) ^ 0x8000;
            let c_v = _mm_set1_epi16(c as i16);
            let r_v = _mm_set1_epi16((rng & 0xff00) as i16);
            let cdf_hi = _mm_slli_epi16(_mm_and_si128(cdf_v, mask6), 1);
            let v_b = _mm_add_epi16(_mm_mulhi_epu16(cdf_hi, r_v), minp);

            let gt_mask = _mm_cmpgt_epi16(v_b, c_v);
            let v64 = (_mm_cvtsi128_si64(v_b) as u64) ^ 0x8000_8000_8000_8000u64;
            let uv = (v64 << 16) | u64::from(rng as u16);

            let inv_mask = (!_mm_movemask_epi8(gt_mask)) as u32;
            let tz = inv_mask.trailing_zeros();
            let pair = (uv >> ((tz & !1) << 3)) as u32;
            let u = pair & 0xffff;
            let v = pair >> 16;

            let new_rng = u - v;
            let d = (new_rng.leading_zeros() as i32) - 16;
            let new_dif = dif.wrapping_sub((v as usize) << (EC_WIN_SIZE - 16));
            let cnt = s.cnt;
            s.dif = new_dif << d;
            s.rng = new_rng << d;
            s.cnt = cnt - d;
            if (cnt as u32) < (d as u32) {
                crate::msac::ctx_refill(s);
            }

            if s.allow_update_cdf {
                let rate = 5 + (count >> 4);
                cdf_v = update_cdf_vec(cdf_v, gt_mask, active, rate);
                count += u16::from(count < 32);
            }

            let val = (tz >> 1) as u8;
            tok += val;
            if val < 3 {
                break;
            }
        }

        if s.allow_update_cdf {
            // SAFETY: `cdf` is 8 bytes.
            unsafe { _mm_storel_epi64(cdf.as_mut_ptr().cast(), cdf_v) };
            cdf[3] = count;
        }
        tok
    }

    #[inline(never)]
    pub(super) unsafe fn msac_decode_symbol_adapt4_sse2(
        s: &mut MsacContext,
        cdf: &mut [u16],
        n_symbols: u8,
    ) -> u8 {
        let ns = n_symbols as usize;
        // SAFETY: x86-64 guarantees SSE2; caller verified `cdf.len() >= 4` and `ns < 4`.
        unsafe {
            let cdf_v = _mm_loadl_epi64(cdf.as_ptr().cast());
            let c = (s.dif >> (EC_WIN_SIZE - 16)) as u16;
            let c_v = _mm_set1_epi16(c as i16);
            let r_v = _mm_set1_epi16((s.rng & 0xff00) as i16);
            let mask6 = _mm_set1_epi16(0xffc0u16 as i16);
            let zero = _mm_setzero_si128();

            let cdf_hi = _mm_slli_epi16(_mm_and_si128(cdf_v, mask6), 1);
            let prod = _mm_mulhi_epu16(cdf_hi, r_v);
            let minp = _mm_loadu_si128(MIN_PROB_LO[ns].as_ptr().cast());
            let v_v = _mm_add_epi16(prod, minp);

            let le_mask = _mm_cmpeq_epi16(_mm_subs_epu16(v_v, c_v), zero);
            let bitmask = (_mm_movemask_epi8(le_mask) as u32) | 0x8000_0000;
            let val = (bitmask.trailing_zeros() >> 1) as usize;

            let v64 = _mm_cvtsi128_si64(v_v) as u64;
            let v = ((v64 >> (val << 4)) & 0xffff) as u32;
            let u = if val == 0 {
                s.rng
            } else {
                ((v64 >> ((val - 1) << 4)) & 0xffff) as u32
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
                let active = _mm_loadu_si128(ACTIVE_LO[ns].as_ptr().cast());
                let lt_mask = _mm_andnot_si128(le_mask, active);
                let ge_mask = _mm_and_si128(le_mask, active);
                let c32768 = _mm_set1_epi16(i16::MIN);
                let inc =
                    _mm_and_si128(_mm_srl_epi16(_mm_sub_epi16(c32768, cdf_v), rate_v), lt_mask);
                let dec = _mm_and_si128(_mm_srl_epi16(cdf_v, rate_v), ge_mask);
                let updated = _mm_sub_epi16(_mm_add_epi16(cdf_v, inc), dec);
                _mm_storel_epi64(cdf.as_mut_ptr().cast(), updated);
                cdf[ns] = count + u16::from(count < 32);
            }
            val as u8
        }
    }

    #[inline(never)]
    pub(super) unsafe fn msac_decode_hi_tok_sse2(s: &mut MsacContext, cdf: &mut [u16; 4]) -> u8 {
        // SAFETY: x86-64 guarantees SSE2; `cdf` is 8 bytes.
        unsafe {
            let mut cdf_v = _mm_loadl_epi64(cdf.as_ptr().cast());
            let mut count = cdf[3];
            let mask6 = _mm_set1_epi16(0xffc0u16 as i16);
            let zero = _mm_setzero_si128();
            let minp = _mm_loadu_si128(MIN_PROB_LO[3].as_ptr().cast());
            let active = _mm_loadu_si128(ACTIVE_LO[3].as_ptr().cast());
            let c32768 = _mm_set1_epi16(i16::MIN);
            let mut tok = 3u8;

            for _ in 0..4 {
                let c = (s.dif >> (EC_WIN_SIZE - 16)) as u16;
                let c_v = _mm_set1_epi16(c as i16);
                let r_v = _mm_set1_epi16((s.rng & 0xff00) as i16);
                let cdf_hi = _mm_slli_epi16(_mm_and_si128(cdf_v, mask6), 1);
                let v_v = _mm_add_epi16(_mm_mulhi_epu16(cdf_hi, r_v), minp);

                let le_mask = _mm_cmpeq_epi16(_mm_subs_epu16(v_v, c_v), zero);
                let bitmask = (_mm_movemask_epi8(le_mask) as u32) | 0x8000_0000;
                let val = (bitmask.trailing_zeros() >> 1) as usize;

                let v64 = _mm_cvtsi128_si64(v_v) as u64;
                let v = ((v64 >> (val << 4)) & 0xffff) as u32;
                let u = if val == 0 {
                    s.rng
                } else {
                    ((v64 >> ((val - 1) << 4)) & 0xffff) as u32
                };

                ctx_norm(
                    s,
                    s.dif.wrapping_sub((v as usize) << (EC_WIN_SIZE - 16)),
                    u - v,
                );

                if s.allow_update_cdf {
                    let rate = 5 + (count >> 4);
                    let rate_v = _mm_cvtsi32_si128(i32::from(rate));
                    let lt_mask = _mm_andnot_si128(le_mask, active);
                    let ge_mask = _mm_and_si128(le_mask, active);
                    let inc =
                        _mm_and_si128(_mm_srl_epi16(_mm_sub_epi16(c32768, cdf_v), rate_v), lt_mask);
                    let dec = _mm_and_si128(_mm_srl_epi16(cdf_v, rate_v), ge_mask);
                    cdf_v = _mm_sub_epi16(_mm_add_epi16(cdf_v, inc), dec);
                    count += u16::from(count < 32);
                }

                tok += val as u8;
                if val < 3 {
                    break;
                }
            }

            if s.allow_update_cdf {
                _mm_storel_epi64(cdf.as_mut_ptr().cast(), cdf_v);
                cdf[3] = count;
            }
            tok
        }
    }

    #[inline(never)]
    pub(super) unsafe fn msac_decode_symbol_adapt8_sse2(
        s: &mut MsacContext,
        cdf: &mut [u16],
        n_symbols: u8,
    ) -> u8 {
        let ns = n_symbols as usize;
        // SAFETY: x86-64 guarantees SSE2; caller verified `cdf.len() >= 8` and `ns < 8`.
        unsafe {
            let cdf_v = _mm_loadu_si128(cdf.as_ptr().cast());
            let c = (s.dif >> (EC_WIN_SIZE - 16)) as u16;
            let c_v = _mm_set1_epi16(c as i16);
            let r_v = _mm_set1_epi16((s.rng & 0xff00) as i16);
            let mask6 = _mm_set1_epi16(0xffc0u16 as i16);
            let zero = _mm_setzero_si128();

            let cdf_hi = _mm_slli_epi16(_mm_and_si128(cdf_v, mask6), 1);
            let prod = _mm_mulhi_epu16(cdf_hi, r_v);
            let minp = _mm_loadu_si128(MIN_PROB_LO[ns].as_ptr().cast());
            let v_v = _mm_add_epi16(prod, minp);

            let le_mask = _mm_cmpeq_epi16(_mm_subs_epu16(v_v, c_v), zero);
            let bitmask = (_mm_movemask_epi8(le_mask) as u32) | 0x8000_0000;
            let val = (bitmask.trailing_zeros() >> 1) as usize;

            let v_lo = _mm_cvtsi128_si64(v_v) as u64;
            let v_hi = _mm_cvtsi128_si64(_mm_srli_si128::<8>(v_v)) as u64;
            let v128 = (u128::from(v_hi) << 64) | u128::from(v_lo);
            let v = ((v128 >> (val << 4)) & 0xffff) as u32;
            let u = if val == 0 {
                s.rng
            } else {
                ((v128 >> ((val - 1) << 4)) & 0xffff) as u32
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
                let active = _mm_loadu_si128(ACTIVE_LO[ns].as_ptr().cast());
                let lt_mask = _mm_andnot_si128(le_mask, active);
                let ge_mask = _mm_and_si128(le_mask, active);
                let c32768 = _mm_set1_epi16(i16::MIN);
                let inc =
                    _mm_and_si128(_mm_srl_epi16(_mm_sub_epi16(c32768, cdf_v), rate_v), lt_mask);
                let dec = _mm_and_si128(_mm_srl_epi16(cdf_v, rate_v), ge_mask);
                let updated = _mm_sub_epi16(_mm_add_epi16(cdf_v, inc), dec);
                _mm_storeu_si128(cdf.as_mut_ptr().cast(), updated);
                cdf[ns] = count + u16::from(count < 32);
            }
            val as u8
        }
    }

    #[inline(never)]
    pub(super) unsafe fn msac_decode_symbol_adapt16_sse2(
        s: &mut MsacContext,
        cdf: &mut [u16],
        n_symbols: u8,
    ) -> u8 {
        let ns = n_symbols as usize;
        // SAFETY: x86-64 guarantees SSE2; caller verified `cdf.len() >= 16` and `ns < 16`.
        unsafe {
            let cdf_lo = _mm_loadu_si128(cdf.as_ptr().cast());
            let cdf_hi = _mm_loadu_si128(cdf.as_ptr().add(8).cast());
            let c = (s.dif >> (EC_WIN_SIZE - 16)) as u16;
            let c_v = _mm_set1_epi16(c as i16);
            let r_v = _mm_set1_epi16((s.rng & 0xff00) as i16);
            let mask6 = _mm_set1_epi16(0xffc0u16 as i16);
            let zero = _mm_setzero_si128();

            let p_lo = _mm_mulhi_epu16(_mm_slli_epi16(_mm_and_si128(cdf_lo, mask6), 1), r_v);
            let p_hi = _mm_mulhi_epu16(_mm_slli_epi16(_mm_and_si128(cdf_hi, mask6), 1), r_v);
            let mp_lo = _mm_loadu_si128(MIN_PROB_LO[ns].as_ptr().cast());
            let mp_hi = _mm_loadu_si128(MIN_PROB_HI[ns].as_ptr().cast());
            let v_lo = _mm_add_epi16(p_lo, mp_lo);
            let v_hi = _mm_add_epi16(p_hi, mp_hi);

            let le_lo = _mm_cmpeq_epi16(_mm_subs_epu16(v_lo, c_v), zero);
            let le_hi = _mm_cmpeq_epi16(_mm_subs_epu16(v_hi, c_v), zero);
            let bitmask =
                (_mm_movemask_epi8(le_lo) as u32) | ((_mm_movemask_epi8(le_hi) as u32) << 16);
            let val = (bitmask.trailing_zeros() >> 1) as usize;

            let lo128 = (u128::from(_mm_cvtsi128_si64(_mm_srli_si128::<8>(v_lo)) as u64) << 64)
                | u128::from(_mm_cvtsi128_si64(v_lo) as u64);
            let hi128 = (u128::from(_mm_cvtsi128_si64(_mm_srli_si128::<8>(v_hi)) as u64) << 64)
                | u128::from(_mm_cvtsi128_si64(v_hi) as u64);
            let get_lane = |idx: usize| -> u32 {
                if idx < 8 {
                    ((lo128 >> (idx << 4)) & 0xffff) as u32
                } else {
                    ((hi128 >> ((idx - 8) << 4)) & 0xffff) as u32
                }
            };
            let v = get_lane(val);
            let u = if val == 0 { s.rng } else { get_lane(val - 1) };

            ctx_norm(
                s,
                s.dif.wrapping_sub((v as usize) << (EC_WIN_SIZE - 16)),
                u - v,
            );

            if s.allow_update_cdf {
                let count = cdf[ns];
                let rate = 4 + (count >> 4) + u16::from(n_symbols > 2);
                let rate_v = _mm_cvtsi32_si128(i32::from(rate));
                let act_lo = _mm_loadu_si128(ACTIVE_LO[ns].as_ptr().cast());
                let act_hi = _mm_loadu_si128(ACTIVE_HI[ns].as_ptr().cast());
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

                _mm_storeu_si128(cdf.as_mut_ptr().cast(), up_lo);
                _mm_storeu_si128(cdf.as_mut_ptr().add(8).cast(), up_hi);
                cdf[ns] = count + u16::from(count < 32);
            }
            val as u8
        }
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
    unsafe fn v8_i16_dot(
        mid: &[i16],
        mid_stride: usize,
        y: usize,
        x: usize,
        f: &[i8; 8],
    ) -> (__m128i, __m128i) {
        let p = |a: i8, b: i8| {
            _mm_set1_epi32(((a as i16 as u16) as u32 | (((b as i16 as u16) as u32) << 16)) as i32)
        };
        let f01 = p(f[0], f[1]);
        let f23 = p(f[2], f[3]);
        let f45 = p(f[4], f[5]);
        let f67 = p(f[6], f[7]);
        // SAFETY: `x + 8 <= mid_stride` and `(y + 8) * mid_stride <= mid.len()`.
        let base_ptr = unsafe { mid.as_ptr().add(y * mid_stride + x) };
        let ld = |r: usize| {
            // SAFETY: `r < 8`, so `(y + r) * mid_stride + x + 8 <= mid.len()`.
            unsafe { _mm_loadu_si128(base_ptr.add(r * mid_stride).cast()) }
        };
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
                with_mc_mid(w, h, |mid, mid_stride| {
                    let rnd_h = _mm_set1_epi16(2);
                    let mut soff = src_off.wrapping_add_signed(-3 * src_stride) - 3;
                    for y in 0..tmp_h {
                        let row = &mut mid[y * mid_stride..y * mid_stride + mid_stride];
                        let mut x = 0;
                        while x + 8 <= w {
                            let avail = slen - (soff + x);
                            // SAFETY: `soff + x` has at least `8 + 7 = 15` bytes in `src`.
                            let s = unsafe { load_h_15(sptr_base.add(soff + x), avail) };
                            let sum = h8_dot(s, &kh);
                            let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd_h), 2);
                            // SAFETY: `x + 8 <= w <= mid_stride`.
                            unsafe { _mm_storeu_si128(row.as_mut_ptr().add(x).cast(), out) };
                            x += 8;
                        }
                        if x + 4 <= w {
                            let avail = slen - (soff + x);
                            // SAFETY: `soff + x` has at least `4 + 7 = 11` bytes in `src`.
                            let s = unsafe { load_h_11(sptr_base.add(soff + x), avail) };
                            let sum = h8_dot(s, &kh);
                            let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd_h), 2);
                            // SAFETY: `x + 4 <= w <= mid_stride`.
                            unsafe { _mm_storel_epi64(row.as_mut_ptr().add(x).cast(), out) };
                            x += 4;
                        }
                        while x < w {
                            row[x] =
                                ((dot8_u8_h(&src[soff + x..soff + x + 8], fh) + 2) >> 2) as i16;
                            x += 1;
                        }
                        soff = soff.wrapping_add_signed(src_stride);
                    }
                    let rnd_v = _mm_set1_epi32(512);
                    let mut doff = dst_off;
                    for y in 0..h {
                        let mut x = 0;
                        while x + 8 <= w {
                            // SAFETY: `x + 8 <= w <= mid_stride`, `y + 8 <= tmp_h`.
                            let (lo, hi) = unsafe { v8_i16_dot(mid, mid_stride, y, x, fv) };
                            let lo = _mm_srai_epi32(_mm_add_epi32(lo, rnd_v), 10);
                            let hi = _mm_srai_epi32(_mm_add_epi32(hi, rnd_v), 10);
                            let packed =
                                _mm_packus_epi16(_mm_packs_epi32(lo, hi), _mm_setzero_si128());
                            // SAFETY: `doff + x + 8 <= dst.len()`.
                            unsafe { _mm_storel_epi64(dptr_base.add(doff + x).cast(), packed) };
                            x += 8;
                        }
                        if x + 4 <= w {
                            // SAFETY: `x` is a multiple of 8, `mid_stride` is a multiple of 16,
                            // so `x + 8 <= mid_stride` always holds.
                            let (lo, _) = unsafe { v8_i16_dot(mid, mid_stride, y, x, fv) };
                            let lo = _mm_srai_epi32(_mm_add_epi32(lo, rnd_v), 10);
                            let packed =
                                _mm_packus_epi16(_mm_packs_epi32(lo, lo), _mm_setzero_si128());
                            // SAFETY: `doff + x + 4 <= dst.len()`.
                            unsafe {
                                (dptr_base.add(doff + x) as *mut i32)
                                    .write_unaligned(_mm_cvtsi128_si32(packed));
                            }
                            x += 4;
                        }
                        while x < w {
                            dst[doff + x] = ((dot8_i16_v_strided(mid, mid_stride, y, x, fv) + 512)
                                >> 10)
                                .clamp(0, 255) as u8;
                            x += 1;
                        }
                        doff = doff.wrapping_add_signed(dst_stride);
                    }
                });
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
                with_mc_mid(w, h, |mid, mid_stride| {
                    let rnd_h = _mm_set1_epi16(2);
                    let mut soff = src_off.wrapping_add_signed(-3 * src_stride) - 3;
                    for y in 0..tmp_h {
                        let row = &mut mid[y * mid_stride..y * mid_stride + mid_stride];
                        let mut x = 0;
                        while x + 8 <= w {
                            let avail = slen - (soff + x);
                            // SAFETY: `soff + x` has >= 15 bytes in `src`.
                            let s = unsafe { load_h_15(sptr_base.add(soff + x), avail) };
                            let sum = h8_dot(s, &kh);
                            let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd_h), 2);
                            // SAFETY: `x + 8 <= w <= mid_stride`.
                            unsafe { _mm_storeu_si128(row.as_mut_ptr().add(x).cast(), out) };
                            x += 8;
                        }
                        if x + 4 <= w {
                            let avail = slen - (soff + x);
                            // SAFETY: `soff + x` has >= 11 bytes in `src`.
                            let s = unsafe { load_h_11(sptr_base.add(soff + x), avail) };
                            let sum = h8_dot(s, &kh);
                            let out = _mm_srai_epi16(_mm_add_epi16(sum, rnd_h), 2);
                            // SAFETY: `x + 4 <= w <= mid_stride`.
                            unsafe { _mm_storel_epi64(row.as_mut_ptr().add(x).cast(), out) };
                            x += 4;
                        }
                        while x < w {
                            row[x] =
                                ((dot8_u8_h(&src[soff + x..soff + x + 8], fh) + 2) >> 2) as i16;
                            x += 1;
                        }
                        soff = soff.wrapping_add_signed(src_stride);
                    }
                    let rnd_v = _mm_set1_epi32(32);
                    for y in 0..h {
                        let toff = y * w;
                        let mut x = 0;
                        while x + 8 <= w {
                            // SAFETY: `x + 8 <= w <= mid_stride`, `y + 8 <= tmp_h`.
                            let (lo, hi) = unsafe { v8_i16_dot(mid, mid_stride, y, x, fv) };
                            let lo = _mm_srai_epi32(_mm_add_epi32(lo, rnd_v), 6);
                            let hi = _mm_srai_epi32(_mm_add_epi32(hi, rnd_v), 6);
                            let out = _mm_packs_epi32(lo, hi);
                            // SAFETY: `toff + x + 8 <= w * h <= tmp.len()`.
                            unsafe { _mm_storeu_si128(tptr_base.add(toff + x).cast(), out) };
                            x += 8;
                        }
                        if x + 4 <= w {
                            // SAFETY: `x` is a multiple of 8, `mid_stride` is a multiple of 16.
                            let (lo, _) = unsafe { v8_i16_dot(mid, mid_stride, y, x, fv) };
                            let lo = _mm_srai_epi32(_mm_add_epi32(lo, rnd_v), 6);
                            let out = _mm_packs_epi32(lo, lo);
                            // SAFETY: `toff + x + 4 <= w * h <= tmp.len()`.
                            unsafe { _mm_storel_epi64(tptr_base.add(toff + x).cast(), out) };
                            x += 4;
                        }
                        while x < w {
                            tmp[toff + x] =
                                ((dot8_i16_v_strided(mid, mid_stride, y, x, fv) + 32) >> 6) as i16;
                            x += 1;
                        }
                    }
                });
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

    // ------------------------------------------------------------------------
    // CDEF direction finding SSE4.1
    // ------------------------------------------------------------------------

    #[inline]
    #[target_feature(enable = "sse4.1")]
    fn hsum_epi32(v: __m128i) -> u32 {
        let hi = _mm_unpackhi_epi64(v, v);
        let s = _mm_add_epi32(v, hi);
        let s = _mm_add_epi32(s, _mm_shuffle_epi32::<0x01>(s));
        _mm_cvtsi128_si32(s) as u32
    }

    #[inline]
    #[target_feature(enable = "sse4.1")]
    fn sq_sum_8_i16(v: __m128i) -> u32 {
        let sq = _mm_madd_epi16(v, v);
        hsum_epi32(sq)
    }

    #[target_feature(enable = "sse4.1")]
    pub(super) unsafe fn cdef_find_dir_sse41(
        img: &[u8],
        img_off: usize,
        img_stride: isize,
        variance: &mut u32,
    ) -> i32 {
        let bias = _mm_set1_epi16(128);
        let zero = _mm_setzero_si128();
        let rev_i16 = _mm_setr_epi8(14, 15, 12, 13, 10, 11, 8, 9, 6, 7, 4, 5, 2, 3, 0, 1);

        let ptr = img.as_ptr();
        let mut r = [zero; 8];
        let mut off = img_off;
        for row in &mut r {
            // SAFETY: caller verified 8x8 rect is within `img`.
            let raw = unsafe { _mm_loadl_epi64(ptr.add(off).cast()) };
            *row = _mm_sub_epi16(_mm_cvtepu8_epi16(raw), bias);
            off = off.wrapping_add_signed(img_stride);
        }

        let v0 = _mm_add_epi16(r[0], r[1]);
        let v1 = _mm_add_epi16(r[2], r[3]);
        let v2 = _mm_add_epi16(r[4], r[5]);
        let v3 = _mm_add_epi16(r[6], r[7]);
        let col_sum = _mm_add_epi16(_mm_add_epi16(v0, v1), _mm_add_epi16(v2, v3));

        let h01 = _mm_hadd_epi16(r[0], r[1]);
        let h23 = _mm_hadd_epi16(r[2], r[3]);
        let h45 = _mm_hadd_epi16(r[4], r[5]);
        let h67 = _mm_hadd_epi16(r[6], r[7]);
        let row_sum = _mm_hadd_epi16(_mm_hadd_epi16(h01, h23), _mm_hadd_epi16(h45, h67));

        let mut cost = [0u32; 8];
        cost[2] = sq_sum_8_i16(row_sum).wrapping_mul(105);
        cost[6] = sq_sum_8_i16(col_sum).wrapping_mul(105);

        let diag_cost = |rows: &[__m128i; 8]| -> u32 {
            let mut lo = rows[0];
            let mut hi = zero;
            lo = _mm_add_epi16(lo, _mm_slli_si128::<2>(rows[1]));
            hi = _mm_add_epi16(hi, _mm_srli_si128::<14>(rows[1]));
            lo = _mm_add_epi16(lo, _mm_slli_si128::<4>(rows[2]));
            hi = _mm_add_epi16(hi, _mm_srli_si128::<12>(rows[2]));
            lo = _mm_add_epi16(lo, _mm_slli_si128::<6>(rows[3]));
            hi = _mm_add_epi16(hi, _mm_srli_si128::<10>(rows[3]));
            lo = _mm_add_epi16(lo, _mm_slli_si128::<8>(rows[4]));
            hi = _mm_add_epi16(hi, _mm_srli_si128::<8>(rows[4]));
            lo = _mm_add_epi16(lo, _mm_slli_si128::<10>(rows[5]));
            hi = _mm_add_epi16(hi, _mm_srli_si128::<6>(rows[5]));
            lo = _mm_add_epi16(lo, _mm_slli_si128::<12>(rows[6]));
            hi = _mm_add_epi16(hi, _mm_srli_si128::<4>(rows[6]));
            lo = _mm_add_epi16(lo, _mm_slli_si128::<14>(rows[7]));
            hi = _mm_add_epi16(hi, _mm_srli_si128::<2>(rows[7]));

            let hi_rev = _mm_srli_si128::<2>(_mm_shuffle_epi8(hi, rev_i16));
            let lo_lo = _mm_unpacklo_epi16(lo, hi_rev);
            let lo_hi = _mm_unpackhi_epi16(lo, hi_rev);
            let sq_lo = _mm_madd_epi16(lo_lo, lo_lo);
            let sq_hi = _mm_madd_epi16(lo_hi, lo_hi);
            let w_lo = _mm_setr_epi32(840, 420, 280, 210);
            let w_hi = _mm_setr_epi32(168, 140, 120, 105);
            let prod = _mm_add_epi32(_mm_mullo_epi32(sq_lo, w_lo), _mm_mullo_epi32(sq_hi, w_hi));
            hsum_epi32(prod)
        };

        cost[0] = diag_cost(&r);
        let r_rev = [
            _mm_shuffle_epi8(r[0], rev_i16),
            _mm_shuffle_epi8(r[1], rev_i16),
            _mm_shuffle_epi8(r[2], rev_i16),
            _mm_shuffle_epi8(r[3], rev_i16),
            _mm_shuffle_epi8(r[4], rev_i16),
            _mm_shuffle_epi8(r[5], rev_i16),
            _mm_shuffle_epi8(r[6], rev_i16),
            _mm_shuffle_epi8(r[7], rev_i16),
        ];
        cost[4] = diag_cost(&r_rev);

        let alt_cost = |a0: __m128i, a1: __m128i, a2: __m128i, a3: __m128i| -> u32 {
            let mut lo = a0;
            let mut hi = zero;
            lo = _mm_add_epi16(lo, _mm_slli_si128::<2>(a1));
            hi = _mm_add_epi16(hi, _mm_srli_si128::<14>(a1));
            lo = _mm_add_epi16(lo, _mm_slli_si128::<4>(a2));
            hi = _mm_add_epi16(hi, _mm_srli_si128::<12>(a2));
            lo = _mm_add_epi16(lo, _mm_slli_si128::<6>(a3));
            hi = _mm_add_epi16(hi, _mm_srli_si128::<10>(a3));
            let mid = _mm_srli_si128::<6>(lo);
            let mid_cost = sq_sum_8_i16(mid).wrapping_mul(105);
            let hi_rev = _mm_shuffle_epi8(
                hi,
                _mm_setr_epi8(4, 5, 2, 3, 0, 1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1),
            );
            let pairs = _mm_unpacklo_epi16(lo, hi_rev);
            let sq = _mm_madd_epi16(pairs, pairs);
            let w = _mm_setr_epi32(420, 210, 140, 0);
            mid_cost.wrapping_add(hsum_epi32(_mm_mullo_epi32(sq, w)))
        };

        cost[7] = alt_cost(v0, v1, v2, v3);
        cost[5] = alt_cost(v3, v2, v1, v0);

        let t0 = _mm_unpacklo_epi16(h01, h23);
        let t1 = _mm_unpackhi_epi16(h01, h23);
        let t2 = _mm_unpacklo_epi16(h45, h67);
        let t3 = _mm_unpackhi_epi16(h45, h67);

        let u0 = _mm_unpacklo_epi16(t0, t1);
        let u1 = _mm_unpackhi_epi16(t0, t1);
        let u2 = _mm_unpacklo_epi16(t2, t3);
        let u3 = _mm_unpackhi_epi16(t2, t3);

        let p0 = _mm_unpacklo_epi64(u0, u2);
        let p1 = _mm_unpackhi_epi64(u0, u2);
        let p2 = _mm_unpacklo_epi64(u1, u3);
        let p3 = _mm_unpackhi_epi64(u1, u3);

        cost[1] = alt_cost(p0, p1, p2, p3);
        cost[3] = alt_cost(p3, p2, p1, p0);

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

    // ------------------------------------------------------------------------
    // Deblocking loop filter SSE4.1 (4 lines in parallel, H & V)
    // ------------------------------------------------------------------------

    #[inline]
    #[target_feature(enable = "sse4.1")]
    fn lf_abs_diff(a: __m128i, b: __m128i) -> __m128i {
        _mm_abs_epi16(_mm_sub_epi16(a, b))
    }

    #[inline]
    #[target_feature(enable = "sse4.1")]
    fn lf_le(a: __m128i, b: __m128i) -> __m128i {
        _mm_cmpeq_epi16(_mm_max_epi16(a, b), b)
    }

    #[inline]
    #[target_feature(enable = "sse4.1")]
    fn lf_clip_diff(v: __m128i) -> __m128i {
        _mm_min_epi16(_mm_max_epi16(v, _mm_set1_epi16(-128)), _mm_set1_epi16(127))
    }

    #[inline]
    #[target_feature(enable = "sse4.1")]
    fn lf_clip_u8(v: __m128i) -> __m128i {
        _mm_min_epi16(_mm_max_epi16(v, _mm_setzero_si128()), _mm_set1_epi16(255))
    }

    #[inline(always)]
    #[target_feature(enable = "sse4.1")]
    fn lf_core<const WIDE8: bool, F: FnMut(&mut [__m128i; 14])>(
        px: &mut [__m128i; 14],
        e: u8,
        i: u8,
        h: u8,
        wd: i32,
        mut load_outer: F,
    ) -> (usize, usize) {
        let lane_mask = if WIDE8 { !0i32 } else { 0xff };
        let ev = _mm_set1_epi16(i16::from(e));
        let iv = _mm_set1_epi16(i16::from(i));
        let hv = _mm_set1_epi16(i16::from(h));
        let one = _mm_set1_epi16(1);

        let p1 = px[5];
        let p0 = px[6];
        let q0 = px[7];
        let q1 = px[8];

        let d_p1p0 = lf_abs_diff(p1, p0);
        let d_q1q0 = lf_abs_diff(q1, q0);
        let d_p0q0 = lf_abs_diff(p0, q0);
        let d_p1q1 = lf_abs_diff(p1, q1);

        let mut fm = _mm_and_si128(
            _mm_and_si128(lf_le(d_p1p0, iv), lf_le(d_q1q0, iv)),
            lf_le(
                _mm_add_epi16(_mm_slli_epi16(d_p0q0, 1), _mm_srli_epi16(d_p1q1, 1)),
                ev,
            ),
        );

        if wd > 4 {
            let p2 = px[4];
            let q2 = px[9];
            fm = _mm_and_si128(
                fm,
                _mm_and_si128(
                    lf_le(lf_abs_diff(p2, p1), iv),
                    lf_le(lf_abs_diff(q2, q1), iv),
                ),
            );
            if wd > 6 {
                let p3 = px[3];
                let q3 = px[10];
                fm = _mm_and_si128(
                    fm,
                    _mm_and_si128(
                        lf_le(lf_abs_diff(p3, p2), iv),
                        lf_le(lf_abs_diff(q3, q2), iv),
                    ),
                );
            }
        }

        if (_mm_movemask_epi8(fm) & lane_mask) == 0 {
            return (0, 0);
        }

        let mut flat8in = _mm_setzero_si128();
        let mut flat8out = _mm_setzero_si128();
        if wd >= 6 {
            let p2 = px[4];
            let q2 = px[9];
            flat8in = _mm_and_si128(
                _mm_and_si128(lf_le(lf_abs_diff(p2, p0), one), lf_le(d_p1p0, one)),
                _mm_and_si128(lf_le(d_q1q0, one), lf_le(lf_abs_diff(q2, q0), one)),
            );
            if wd >= 8 {
                let p3 = px[3];
                let q3 = px[10];
                flat8in = _mm_and_si128(
                    flat8in,
                    _mm_and_si128(
                        lf_le(lf_abs_diff(p3, p0), one),
                        lf_le(lf_abs_diff(q3, q0), one),
                    ),
                );
            }
            if wd >= 16 && (_mm_movemask_epi8(_mm_and_si128(fm, flat8in)) & lane_mask) != 0 {
                load_outer(px);
                let (p6, p5, p4) = (px[0], px[1], px[2]);
                let (q4, q5, q6) = (px[11], px[12], px[13]);
                flat8out = _mm_and_si128(
                    _mm_and_si128(
                        _mm_and_si128(
                            lf_le(lf_abs_diff(p6, p0), one),
                            lf_le(lf_abs_diff(p5, p0), one),
                        ),
                        lf_le(lf_abs_diff(p4, p0), one),
                    ),
                    _mm_and_si128(
                        _mm_and_si128(
                            lf_le(lf_abs_diff(q4, q0), one),
                            lf_le(lf_abs_diff(q5, q0), one),
                        ),
                        lf_le(lf_abs_diff(q6, q0), one),
                    ),
                );
            }
        }

        let wide16 = if wd >= 16 {
            _mm_and_si128(fm, _mm_and_si128(flat8in, flat8out))
        } else {
            _mm_setzero_si128()
        };
        let wide8 = if wd >= 8 {
            _mm_and_si128(_mm_andnot_si128(wide16, fm), flat8in)
        } else {
            _mm_setzero_si128()
        };
        let wide6 = if wd == 6 {
            _mm_and_si128(fm, flat8in)
        } else {
            _mm_setzero_si128()
        };
        let narrow = _mm_andnot_si128(_mm_or_si128(_mm_or_si128(wide16, wide8), wide6), fm);

        let mut out = *px;
        let (mut lo_idx, mut hi_idx) = (5usize, 9usize);

        if (_mm_movemask_epi8(narrow) & lane_mask) != 0 {
            let hev = _mm_or_si128(_mm_cmpgt_epi16(d_p1p0, hv), _mm_cmpgt_epi16(d_q1q0, hv));
            let f_hev = _mm_and_si128(hev, lf_clip_diff(_mm_sub_epi16(p1, q1)));
            let q0_m_p0 = _mm_sub_epi16(q0, p0);
            let f = lf_clip_diff(_mm_add_epi16(
                _mm_add_epi16(_mm_slli_epi16(q0_m_p0, 1), q0_m_p0),
                f_hev,
            ));
            let c127 = _mm_set1_epi16(127);
            let f1 = _mm_srai_epi16(_mm_min_epi16(_mm_add_epi16(f, _mm_set1_epi16(4)), c127), 3);
            let f2 = _mm_srai_epi16(_mm_min_epi16(_mm_add_epi16(f, _mm_set1_epi16(3)), c127), 3);
            let fo = _mm_srai_epi16(_mm_add_epi16(f1, one), 1);

            out[6] = _mm_blendv_epi8(out[6], lf_clip_u8(_mm_add_epi16(p0, f2)), narrow);
            out[7] = _mm_blendv_epi8(out[7], lf_clip_u8(_mm_sub_epi16(q0, f1)), narrow);
            let no_hev = _mm_andnot_si128(hev, narrow);
            out[5] = _mm_blendv_epi8(out[5], lf_clip_u8(_mm_add_epi16(p1, fo)), no_hev);
            out[8] = _mm_blendv_epi8(out[8], lf_clip_u8(_mm_sub_epi16(q1, fo)), no_hev);
        }

        if (_mm_movemask_epi8(wide6) & lane_mask) != 0 {
            let (p2, q2) = (px[4], px[9]);
            let rnd = _mm_set1_epi16(4);
            let s_base = _mm_add_epi16(
                _mm_add_epi16(_mm_add_epi16(p2, p1), _mm_add_epi16(p0, q0)),
                rnd,
            );
            let mut s = _mm_add_epi16(
                _mm_add_epi16(s_base, _mm_slli_epi16(p2, 1)),
                _mm_add_epi16(p1, p0),
            );
            out[5] = _mm_blendv_epi8(out[5], _mm_srai_epi16(s, 3), wide6);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_slli_epi16(p2, 1)),
                _mm_add_epi16(q0, q1),
            );
            out[6] = _mm_blendv_epi8(out[6], _mm_srai_epi16(s, 3), wide6);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p2, p1)),
                _mm_add_epi16(q1, q2),
            );
            out[7] = _mm_blendv_epi8(out[7], _mm_srai_epi16(s, 3), wide6);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p1, p0)),
                _mm_slli_epi16(q2, 1),
            );
            out[8] = _mm_blendv_epi8(out[8], _mm_srai_epi16(s, 3), wide6);
        }

        if (_mm_movemask_epi8(wide8) & lane_mask) != 0 {
            let (p3, p2, q2, q3) = (px[3], px[4], px[9], px[10]);
            let rnd = _mm_set1_epi16(4);
            let mut s = _mm_add_epi16(
                _mm_add_epi16(
                    _mm_add_epi16(
                        _mm_add_epi16(_mm_slli_epi16(p3, 1), p3),
                        _mm_slli_epi16(p2, 1),
                    ),
                    _mm_add_epi16(p1, p0),
                ),
                _mm_add_epi16(q0, rnd),
            );
            out[4] = _mm_blendv_epi8(out[4], _mm_srai_epi16(s, 3), wide8);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p3, p2)),
                _mm_add_epi16(p1, q1),
            );
            out[5] = _mm_blendv_epi8(out[5], _mm_srai_epi16(s, 3), wide8);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p3, p1)),
                _mm_add_epi16(p0, q2),
            );
            out[6] = _mm_blendv_epi8(out[6], _mm_srai_epi16(s, 3), wide8);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p3, p0)),
                _mm_add_epi16(q0, q3),
            );
            out[7] = _mm_blendv_epi8(out[7], _mm_srai_epi16(s, 3), wide8);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p2, q0)),
                _mm_add_epi16(q1, q3),
            );
            out[8] = _mm_blendv_epi8(out[8], _mm_srai_epi16(s, 3), wide8);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p1, q1)),
                _mm_add_epi16(q2, q3),
            );
            out[9] = _mm_blendv_epi8(out[9], _mm_srai_epi16(s, 3), wide8);
            lo_idx = lo_idx.min(4);
            hi_idx = hi_idx.max(10);
        }

        if (_mm_movemask_epi8(wide16) & lane_mask) != 0 {
            let (p6, p5, p4, p3, p2) = (px[0], px[1], px[2], px[3], px[4]);
            let (q2, q3, q4, q5, q6) = (px[9], px[10], px[11], px[12], px[13]);
            let rnd = _mm_set1_epi16(8);
            let mut s = _mm_add_epi16(
                _mm_add_epi16(
                    _mm_sub_epi16(_mm_slli_epi16(p6, 3), p6),
                    _mm_slli_epi16(_mm_add_epi16(p5, p4), 1),
                ),
                _mm_add_epi16(
                    _mm_add_epi16(_mm_add_epi16(p3, p2), _mm_add_epi16(p1, p0)),
                    _mm_add_epi16(q0, rnd),
                ),
            );
            out[1] = _mm_blendv_epi8(out[1], _mm_srai_epi16(s, 4), wide16);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_slli_epi16(p6, 1)),
                _mm_add_epi16(p3, q1),
            );
            out[2] = _mm_blendv_epi8(out[2], _mm_srai_epi16(s, 4), wide16);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p6, p5)),
                _mm_add_epi16(p2, q2),
            );
            out[3] = _mm_blendv_epi8(out[3], _mm_srai_epi16(s, 4), wide16);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p6, p4)),
                _mm_add_epi16(p1, q3),
            );
            out[4] = _mm_blendv_epi8(out[4], _mm_srai_epi16(s, 4), wide16);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p6, p3)),
                _mm_add_epi16(p0, q4),
            );
            out[5] = _mm_blendv_epi8(out[5], _mm_srai_epi16(s, 4), wide16);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p6, p2)),
                _mm_add_epi16(q0, q5),
            );
            out[6] = _mm_blendv_epi8(out[6], _mm_srai_epi16(s, 4), wide16);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p6, p1)),
                _mm_add_epi16(q1, q6),
            );
            out[7] = _mm_blendv_epi8(out[7], _mm_srai_epi16(s, 4), wide16);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p5, p0)),
                _mm_add_epi16(q2, q6),
            );
            out[8] = _mm_blendv_epi8(out[8], _mm_srai_epi16(s, 4), wide16);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p4, q0)),
                _mm_add_epi16(q3, q6),
            );
            out[9] = _mm_blendv_epi8(out[9], _mm_srai_epi16(s, 4), wide16);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p3, q1)),
                _mm_add_epi16(q4, q6),
            );
            out[10] = _mm_blendv_epi8(out[10], _mm_srai_epi16(s, 4), wide16);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p2, q2)),
                _mm_add_epi16(q5, q6),
            );
            out[11] = _mm_blendv_epi8(out[11], _mm_srai_epi16(s, 4), wide16);
            s = _mm_add_epi16(
                _mm_sub_epi16(s, _mm_add_epi16(p1, q3)),
                _mm_slli_epi16(q6, 1),
            );
            out[12] = _mm_blendv_epi8(out[12], _mm_srai_epi16(s, 4), wide16);
            lo_idx = 1;
            hi_idx = 13;
        }

        *px = out;
        (lo_idx, hi_idx)
    }

    #[target_feature(enable = "sse4.1")]
    pub(super) unsafe fn loop_filter_sse41_8(
        plane: &mut [u8],
        base_off: usize,
        e: u8,
        i: u8,
        h: u8,
        stridea: isize,
        strideb: isize,
        wd: i32,
    ) {
        if stridea != 1 {
            // SAFETY: caller verified 8 rows in bounds; split into two 4-row passes.
            unsafe {
                loop_filter_sse41(plane, base_off, e, i, h, stridea, strideb, wd);
                loop_filter_sse41(
                    plane,
                    base_off.wrapping_add_signed(4 * stridea),
                    e,
                    i,
                    h,
                    stridea,
                    strideb,
                    wd,
                );
            }
            return;
        }
        let zero = _mm_setzero_si128();
        let mut px = [zero; 14];
        let base_ptr = plane.as_mut_ptr();
        // SAFETY: caller verified `[min_b..=max_b]` x 8 contiguous bytes are within `plane`.
        let load8 = |b: isize| unsafe {
            let p = base_ptr.add(base_off.wrapping_add_signed(b * strideb));
            _mm_cvtepu8_epi16(_mm_loadl_epi64(p.cast()))
        };
        px[5] = load8(-2);
        px[6] = load8(-1);
        px[7] = load8(0);
        px[8] = load8(1);
        if wd > 4 {
            px[4] = load8(-3);
            px[9] = load8(2);
            if wd > 6 {
                px[3] = load8(-4);
                px[10] = load8(3);
            }
        }
        let (lo, hi) = lf_core::<true, _>(&mut px, e, i, h, wd, |px| {
            px[0] = load8(-7);
            px[1] = load8(-6);
            px[2] = load8(-5);
            px[11] = load8(4);
            px[12] = load8(5);
            px[13] = load8(6);
        });
        if lo < hi {
            for k in lo..hi {
                let b = k as isize - 7;
                let packed = _mm_packus_epi16(px[k], px[k]);
                // SAFETY: `b` is within `[min_b..=max_b]`, verified in bounds for 8 bytes.
                unsafe {
                    let p = base_ptr.add(base_off.wrapping_add_signed(b * strideb));
                    _mm_storel_epi64(p.cast(), packed);
                }
            }
        }
    }

    #[target_feature(enable = "sse4.1")]
    pub(super) unsafe fn loop_filter_sse41(
        plane: &mut [u8],
        base_off: usize,
        e: u8,
        i: u8,
        h: u8,
        stridea: isize,
        strideb: isize,
        wd: i32,
    ) {
        let zero = _mm_setzero_si128();
        let mut px = [zero; 14];
        let base_ptr = plane.as_mut_ptr();

        if stridea == 1 {
            // SAFETY: caller verified `[min_b..=max_b]` x 4 contiguous bytes are within `plane`.
            let load4 = |b: isize| unsafe {
                let p = base_ptr.add(base_off.wrapping_add_signed(b * strideb));
                _mm_cvtepu8_epi16(_mm_cvtsi32_si128((p as *const i32).read_unaligned()))
            };
            px[5] = load4(-2);
            px[6] = load4(-1);
            px[7] = load4(0);
            px[8] = load4(1);
            if wd > 4 {
                px[4] = load4(-3);
                px[9] = load4(2);
                if wd > 6 {
                    px[3] = load4(-4);
                    px[10] = load4(3);
                }
            }

            let (lo, hi) = lf_core::<false, _>(&mut px, e, i, h, wd, |px| {
                px[0] = load4(-7);
                px[1] = load4(-6);
                px[2] = load4(-5);
                px[11] = load4(4);
                px[12] = load4(5);
                px[13] = load4(6);
            });
            if lo < hi {
                for k in lo..hi {
                    let b = k as isize - 7;
                    let packed = _mm_packus_epi16(px[k], px[k]);
                    let val = _mm_cvtsi128_si32(packed);
                    // SAFETY: `b` is within `[min_b..=max_b]`, verified in bounds.
                    unsafe {
                        let p = base_ptr.add(base_off.wrapping_add_signed(b * strideb));
                        (p as *mut i32).write_unaligned(val);
                    }
                }
            }
        } else {
            let r_off = [
                base_off,
                base_off.wrapping_add_signed(stridea),
                base_off.wrapping_add_signed(2 * stridea),
                base_off.wrapping_add_signed(3 * stridea),
            ];

            if wd == 4 {
                // SAFETY: caller verified `[-2..=1]` on all 4 rows are within `plane`.
                let load_row = |r: usize| unsafe {
                    let p = base_ptr.add(r_off[r] - 2);
                    _mm_cvtsi32_si128((p as *const i32).read_unaligned())
                };
                let (r0, r1, r2, r3) = (load_row(0), load_row(1), load_row(2), load_row(3));
                let t01 = _mm_unpacklo_epi8(r0, r1);
                let t23 = _mm_unpacklo_epi8(r2, r3);
                let c = _mm_unpacklo_epi16(t01, t23);
                px[5] = _mm_cvtepu8_epi16(c);
                px[6] = _mm_cvtepu8_epi16(_mm_srli_si128::<4>(c));
                px[7] = _mm_cvtepu8_epi16(_mm_srli_si128::<8>(c));
                px[8] = _mm_cvtepu8_epi16(_mm_srli_si128::<12>(c));

                let (lo, hi) = lf_core::<false, _>(&mut px, e, i, h, wd, |_| {});
                if lo < hi {
                    let p56 = _mm_packus_epi16(px[5], px[6]);
                    let p78 = _mm_packus_epi16(px[7], px[8]);
                    let a = _mm_unpacklo_epi8(p56, _mm_srli_si128::<8>(p56));
                    let b = _mm_unpacklo_epi8(p78, _mm_srli_si128::<8>(p78));
                    let out = _mm_unpacklo_epi16(a, b);
                    // SAFETY: `[-2..=1]` verified in bounds on all 4 rows.
                    unsafe {
                        (base_ptr.add(r_off[0] - 2) as *mut i32)
                            .write_unaligned(_mm_cvtsi128_si32(out));
                        (base_ptr.add(r_off[1] - 2) as *mut i32)
                            .write_unaligned(_mm_extract_epi32::<1>(out));
                        (base_ptr.add(r_off[2] - 2) as *mut i32)
                            .write_unaligned(_mm_extract_epi32::<2>(out));
                        (base_ptr.add(r_off[3] - 2) as *mut i32)
                            .write_unaligned(_mm_extract_epi32::<3>(out));
                    }
                }
            } else if wd <= 8 {
                let (r0, r1, r2, r3) = if wd == 8 {
                    // SAFETY: caller verified `[-4..=3]` (8 bytes) on all 4 rows.
                    let ld =
                        |r: usize| unsafe { _mm_loadl_epi64(base_ptr.add(r_off[r] - 4).cast()) };
                    (ld(0), ld(1), ld(2), ld(3))
                } else {
                    // SAFETY: caller verified `[-3..=2]` (6 bytes) on all 4 rows.
                    let ld = |r: usize| unsafe {
                        let p = base_ptr.add(r_off[r] - 3);
                        let w0 = (p as *const u32).read_unaligned() as u64;
                        let w1 = (p.add(4) as *const u16).read_unaligned() as u64;
                        _mm_cvtsi64_si128(((w0 | (w1 << 32)) << 8) as i64)
                    };
                    (ld(0), ld(1), ld(2), ld(3))
                };
                let t01 = _mm_unpacklo_epi8(r0, r1);
                let t23 = _mm_unpacklo_epi8(r2, r3);
                let c03 = _mm_unpacklo_epi16(t01, t23);
                let c47 = _mm_unpackhi_epi16(t01, t23);
                px[3] = _mm_cvtepu8_epi16(c03);
                px[4] = _mm_cvtepu8_epi16(_mm_srli_si128::<4>(c03));
                px[5] = _mm_cvtepu8_epi16(_mm_srli_si128::<8>(c03));
                px[6] = _mm_cvtepu8_epi16(_mm_srli_si128::<12>(c03));
                px[7] = _mm_cvtepu8_epi16(c47);
                px[8] = _mm_cvtepu8_epi16(_mm_srli_si128::<4>(c47));
                px[9] = _mm_cvtepu8_epi16(_mm_srli_si128::<8>(c47));
                px[10] = _mm_cvtepu8_epi16(_mm_srli_si128::<12>(c47));

                let (lo, hi) = lf_core::<false, _>(&mut px, e, i, h, wd, |_| {});
                if lo < hi {
                    if lo == 5 && hi == 9 {
                        let p56 = _mm_packus_epi16(px[5], px[6]);
                        let p78 = _mm_packus_epi16(px[7], px[8]);
                        let a = _mm_unpacklo_epi8(p56, _mm_srli_si128::<8>(p56));
                        let b = _mm_unpacklo_epi8(p78, _mm_srli_si128::<8>(p78));
                        let out = _mm_unpacklo_epi16(a, b);
                        // SAFETY: `[-2..=1]` verified in bounds on all 4 rows.
                        unsafe {
                            (base_ptr.add(r_off[0] - 2) as *mut i32)
                                .write_unaligned(_mm_cvtsi128_si32(out));
                            (base_ptr.add(r_off[1] - 2) as *mut i32)
                                .write_unaligned(_mm_extract_epi32::<1>(out));
                            (base_ptr.add(r_off[2] - 2) as *mut i32)
                                .write_unaligned(_mm_extract_epi32::<2>(out));
                            (base_ptr.add(r_off[3] - 2) as *mut i32)
                                .write_unaligned(_mm_extract_epi32::<3>(out));
                        }
                    } else {
                        let p45 = _mm_packus_epi16(px[4], px[5]);
                        let p67 = _mm_packus_epi16(px[6], px[7]);
                        let p89 = _mm_packus_epi16(px[8], px[9]);
                        let a = _mm_unpacklo_epi8(p45, _mm_srli_si128::<8>(p45));
                        let b = _mm_unpacklo_epi8(p67, _mm_srli_si128::<8>(p67));
                        let c = _mm_unpacklo_epi8(p89, _mm_srli_si128::<8>(p89));
                        let lo4 = _mm_unpacklo_epi16(a, b);
                        // SAFETY: `[-3..=2]` verified in bounds on all 4 rows.
                        unsafe {
                            let s0 = _mm_cvtsi128_si32(lo4);
                            let s1 = _mm_extract_epi32::<1>(lo4);
                            let s2 = _mm_extract_epi32::<2>(lo4);
                            let s3 = _mm_extract_epi32::<3>(lo4);
                            let t0 = _mm_extract_epi16::<0>(c) as u16;
                            let t1 = _mm_extract_epi16::<1>(c) as u16;
                            let t2 = _mm_extract_epi16::<2>(c) as u16;
                            let t3 = _mm_extract_epi16::<3>(c) as u16;
                            for (r, (s, t)) in [(s0, t0), (s1, t1), (s2, t2), (s3, t3)]
                                .into_iter()
                                .enumerate()
                            {
                                let p = base_ptr.add(r_off[r] - 3);
                                (p as *mut i32).write_unaligned(s);
                                (p.add(4) as *mut u16).write_unaligned(t);
                            }
                        }
                    }
                }
            } else {
                // Load inner 8 columns `[-4..=3]` first; outer `[-7..-5]` and `[4..=6]`
                // are loaded lazily only if `fm & flat8in != 0`.
                // SAFETY: caller verified `[-7..=6]` (so `[-4..=3]` is inside) on all 4 rows.
                let ld_in =
                    |r: usize| unsafe { _mm_loadl_epi64(base_ptr.add(r_off[r] - 4).cast()) };
                let (m0, m1, m2, m3) = (ld_in(0), ld_in(1), ld_in(2), ld_in(3));
                let t01 = _mm_unpacklo_epi8(m0, m1);
                let t23 = _mm_unpacklo_epi8(m2, m3);
                let c03 = _mm_unpacklo_epi16(t01, t23);
                let c47 = _mm_unpackhi_epi16(t01, t23);
                px[3] = _mm_cvtepu8_epi16(c03);
                px[4] = _mm_cvtepu8_epi16(_mm_srli_si128::<4>(c03));
                px[5] = _mm_cvtepu8_epi16(_mm_srli_si128::<8>(c03));
                px[6] = _mm_cvtepu8_epi16(_mm_srli_si128::<12>(c03));
                px[7] = _mm_cvtepu8_epi16(c47);
                px[8] = _mm_cvtepu8_epi16(_mm_srli_si128::<4>(c47));
                px[9] = _mm_cvtepu8_epi16(_mm_srli_si128::<8>(c47));
                px[10] = _mm_cvtepu8_epi16(_mm_srli_si128::<12>(c47));

                let (lo, hi) = lf_core::<false, _>(&mut px, e, i, h, wd, |px| {
                    // SAFETY: caller verified `[-7..=6]` on all 4 rows.
                    let ld_l = |r: usize| unsafe {
                        _mm_cvtsi32_si128(
                            (base_ptr.add(r_off[r] - 7) as *const i32).read_unaligned(),
                        )
                    };
                    // SAFETY: caller verified `[3..=6]` on all 4 rows.
                    let ld_r = |r: usize| unsafe {
                        _mm_cvtsi32_si128(
                            (base_ptr.add(r_off[r] + 3) as *const i32).read_unaligned(),
                        )
                    };
                    let (l0, l1, l2, l3) = (ld_l(0), ld_l(1), ld_l(2), ld_l(3));
                    let lt01 = _mm_unpacklo_epi8(l0, l1);
                    let lt23 = _mm_unpacklo_epi8(l2, l3);
                    let lc = _mm_unpacklo_epi16(lt01, lt23);
                    px[0] = _mm_cvtepu8_epi16(lc);
                    px[1] = _mm_cvtepu8_epi16(_mm_srli_si128::<4>(lc));
                    px[2] = _mm_cvtepu8_epi16(_mm_srli_si128::<8>(lc));

                    let (h0, h1, h2, h3) = (ld_r(0), ld_r(1), ld_r(2), ld_r(3));
                    let ht01 = _mm_unpacklo_epi8(h0, h1);
                    let ht23 = _mm_unpacklo_epi8(h2, h3);
                    let hc = _mm_unpacklo_epi16(ht01, ht23);
                    px[11] = _mm_cvtepu8_epi16(_mm_srli_si128::<4>(hc));
                    px[12] = _mm_cvtepu8_epi16(_mm_srli_si128::<8>(hc));
                    px[13] = _mm_cvtepu8_epi16(_mm_srli_si128::<12>(hc));
                });
                if lo < hi {
                    let write_4 = |k_start: usize, col_off: isize| {
                        let a = _mm_packus_epi16(px[k_start], px[k_start + 1]);
                        let b = _mm_packus_epi16(px[k_start + 2], px[k_start + 3]);
                        let ab0 = _mm_unpacklo_epi8(a, _mm_srli_si128::<8>(a));
                        let ab1 = _mm_unpacklo_epi8(b, _mm_srli_si128::<8>(b));
                        let out = _mm_unpacklo_epi16(ab0, ab1);
                        // SAFETY: `[col_off..col_off + 4]` is inside `[-6..=5]`, verified in bounds.
                        unsafe {
                            (base_ptr.add(r_off[0].wrapping_add_signed(col_off)) as *mut i32)
                                .write_unaligned(_mm_cvtsi128_si32(out));
                            (base_ptr.add(r_off[1].wrapping_add_signed(col_off)) as *mut i32)
                                .write_unaligned(_mm_extract_epi32::<1>(out));
                            (base_ptr.add(r_off[2].wrapping_add_signed(col_off)) as *mut i32)
                                .write_unaligned(_mm_extract_epi32::<2>(out));
                            (base_ptr.add(r_off[3].wrapping_add_signed(col_off)) as *mut i32)
                                .write_unaligned(_mm_extract_epi32::<3>(out));
                        }
                    };
                    if lo == 5 && hi == 9 {
                        write_4(5, -2);
                    } else if lo == 4 && hi == 10 {
                        write_4(4, -3);
                        let p89 = _mm_packus_epi16(px[8], px[9]);
                        let c = _mm_unpacklo_epi8(p89, _mm_srli_si128::<8>(p89));
                        // SAFETY: `[1..=2]` verified in bounds on all 4 rows.
                        unsafe {
                            (base_ptr.add(r_off[0] + 1) as *mut u16)
                                .write_unaligned(_mm_extract_epi16::<0>(c) as u16);
                            (base_ptr.add(r_off[1] + 1) as *mut u16)
                                .write_unaligned(_mm_extract_epi16::<1>(c) as u16);
                            (base_ptr.add(r_off[2] + 1) as *mut u16)
                                .write_unaligned(_mm_extract_epi16::<2>(c) as u16);
                            (base_ptr.add(r_off[3] + 1) as *mut u16)
                                .write_unaligned(_mm_extract_epi16::<3>(c) as u16);
                        }
                    } else {
                        write_4(1, -6);
                        write_4(5, -2);
                        write_4(9, 2);
                    }
                }
            }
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

        // Edge CDF values across all update rates (count = 0, 16, 32) and hi_tok.
        let edges: [u16; 14] = [
            0, 1, 15, 16, 63, 64, 16384, 32640, 32641, 32704, 32705, 32752, 32753, 32767,
        ];
        for count in [0u16, 16, 32] {
            for &edge in &edges {
                let mut cdf_a = [0u16; 16];
                for (i, slot) in cdf_a.iter_mut().enumerate().take(15) {
                    *slot = edge.saturating_sub(i as u16 * 3);
                }
                for ns in [1u8, 2, 3, 7, 15] {
                    let mut a = cdf_a;
                    a[ns as usize] = count;
                    let mut b = a;
                    let got = if ns < 4 {
                        msac_decode_symbol_adapt4(&mut s_simd, &mut a[..4], ns)
                    } else if ns < 8 {
                        msac_decode_symbol_adapt8(&mut s_simd, &mut a[..8], ns)
                    } else {
                        msac_decode_symbol_adapt16(&mut s_simd, &mut a, ns)
                    };
                    let want = msac_decode_symbol_adapt_scalar(&mut s_ref, &mut b, ns);
                    assert_eq!(
                        got, want,
                        "edge symbol mismatch ns={ns} edge={edge} count={count}"
                    );
                    assert_eq!(a, b, "edge cdf mismatch ns={ns} edge={edge} count={count}");
                }
                let mut ha = [edge, edge / 2, edge / 4, count];
                let mut hb = ha;
                let got = msac_decode_hi_tok(&mut s_simd, &mut ha);
                let mut want = 3u8;
                for _ in 0..4 {
                    let br = msac_decode_symbol_adapt_scalar(&mut s_ref, &mut hb, 3);
                    want += br;
                    if br < 3 {
                        break;
                    }
                }
                assert_eq!(got, want, "hi_tok mismatch edge={edge} count={count}");
                assert_eq!(ha, hb, "hi_tok cdf mismatch edge={edge} count={count}");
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

    #[test]
    fn cdef_dir_simd_matches_scalar() {
        let mut seed = 0x1357_9bdf_2468_ace0u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 33) as u32
        };
        let mut buf = vec![0u8; 64 * 32];
        for case in 0..200 {
            for b in &mut buf {
                *b = match case % 4 {
                    0 => (next() & 0xff) as u8,
                    1 => ((next() % 16) * 16) as u8,
                    2 => {
                        if next() & 1 == 0 {
                            0
                        } else {
                            255
                        }
                    }
                    _ => (120 + (next() % 16)) as u8,
                };
            }
            let (mut var_a, mut var_b) = (0u32, 0u32);
            let dir_a = cdef_find_dir_8bit(&buf, 3 * 64 + 5, 64, &mut var_a);
            let dir_b = cdef_find_dir_scalar(&buf, 3 * 64 + 5, 64, &mut var_b);
            assert_eq!((dir_a, var_a), (dir_b, var_b), "cdef_dir case {case}");
        }
    }

    #[test]
    fn loop_filter_simd_matches_scalar() {
        let mut seed = 0xabcd_ef01_2345_6789u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 33) as u32
        };
        for wd in [4, 6, 8, 16] {
            for &(stridea, strideb) in &[(1isize, 32isize), (32isize, 1isize)] {
                for case in 0..120 {
                    let mut a = vec![0u8; 32 * 32];
                    for (idx, b) in a.iter_mut().enumerate() {
                        *b = match case % 5 {
                            0 => (next() & 0xff) as u8,
                            1 => (128i32 + (next() % 3) as i32 - 1) as u8,
                            2 => {
                                if (idx % 32) < 16 {
                                    40 + (next() % 4) as u8
                                } else {
                                    210 + (next() % 4) as u8
                                }
                            }
                            3 => {
                                if (idx / 32) < 16 {
                                    100 + (next() % 4) as u8
                                } else {
                                    102 + (next() % 4) as u8
                                }
                            }
                            _ => (next() % 5) as u8,
                        };
                    }
                    let mut b = a.clone();
                    let e = (next() % 180) as u8;
                    let i = (next() % 64) as u8;
                    let h = (next() % 4) as u8;
                    let off = 12 * 32 + 12;
                    loop_filter_8bit_n(&mut a, off, e, i, h, stridea, strideb, wd, case & 1 == 0);
                    loop_filter_scalar(&mut b, off, e, i, h, stridea, strideb, wd);
                    if case & 1 == 0 {
                        loop_filter_scalar(
                            &mut b,
                            off.wrapping_add_signed(4 * stridea),
                            e,
                            i,
                            h,
                            stridea,
                            strideb,
                            wd,
                        );
                    }
                    assert_eq!(
                        a, b,
                        "loop_filter mismatch wd={wd} sa={stridea} sb={strideb} case={case} e={e} i={i} h={h}"
                    );
                }
            }
        }
    }
}
