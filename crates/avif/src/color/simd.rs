//! Runtime-dispatched SIMD kernels for YUV-to-BGRA conversion and two-pass
//! downscaling: AVX2 and SSE4.1 on x86-64, NEON on aarch64.
use super::{INV_BIAS, Matrix};

/// Converts one native-size row to BGRA. Returns the number of pixels handled.
pub(super) fn row_1to1(
    y: &[u8],
    chroma: Option<(&[u8], &[u8], usize)>,
    alpha: Option<&[u8]>,
    matrix: Option<&Matrix>,
    out: &mut [u8],
) -> usize {
    // The kernels only look at how long these two are.
    let mut width = y.len().min(out.len() / 4);
    width = width.min(alpha.map_or(width, <[u8]>::len));
    if let Some((u, v, shift)) = chroma {
        width = width.min(u.len().min(v.len()) << shift);
    }
    let (y, out) = (&y[..width], &mut out[..width * 4]);
    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 was just detected.
            return unsafe { x86::row_1to1_avx2(y, chroma, alpha, matrix, out) };
        }
        if is_x86_feature_detected!("sse4.1") {
            // SAFETY: SSE4.1 was just detected.
            return unsafe { x86::row_1to1_sse41(y, chroma, alpha, matrix, out) };
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: NEON is always available on aarch64.
        unsafe { neon::row_1to1_neon(y, chroma, alpha, matrix, out) }
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        let _ = (y, chroma, alpha, matrix, out);
        0
    }
}

/// Runs the 4-tap horizontal pass for one source row. Returns the number of
/// output pixels handled.
pub(super) fn horiz_taps4(
    bases: &[usize],
    weights: &[[u32; 4]],
    y: &[u8],
    u: &[u8],
    v: &[u8],
    alpha: Option<&[u8]>,
    out: &mut [[u32; 4]],
) -> usize {
    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 was just detected.
            return unsafe { x86::horiz_taps4_avx2(bases, weights, y, u, v, alpha, out) };
        }
        if is_x86_feature_detected!("sse4.1") {
            // SAFETY: SSE4.1 was just detected.
            return unsafe { x86::horiz_taps4_sse41(bases, weights, y, u, v, alpha, out) };
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: NEON is always available on aarch64.
        unsafe { neon::horiz_taps4_neon(bases, weights, y, u, v, alpha, out) }
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        let _ = (bases, weights, y, u, v, alpha, out);
        0
    }
}

/// Vertical accumulation: `sums = horiz * down` when `add` is false, or
/// `sums += horiz * down` when `add` is true. Returns pixels handled.
pub(super) fn vert_row(horiz: &[[u32; 4]], down: u32, sums: &mut [[u32; 4]], add: bool) -> usize {
    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 was just detected.
            return unsafe { x86::vert_row_avx2(horiz, down, sums, add) };
        }
        if is_x86_feature_detected!("sse4.1") {
            // SAFETY: SSE4.1 was just detected.
            return unsafe { x86::vert_row_sse41(horiz, down, sums, add) };
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: NEON is always available on aarch64.
        unsafe { neon::vert_row_neon(horiz, down, sums, add) }
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        let _ = (horiz, down, sums, add);
        0
    }
}

/// Finishes a downscaled row (divides by alpha when `has_alpha`, converts to
/// BGRA). Returns pixels handled.
pub(super) fn finish_row(
    sums: &[[u32; 4]],
    has_alpha: bool,
    matrix: Option<&Matrix>,
    out: &mut [u8],
) -> usize {
    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 was just detected.
            return unsafe { x86::finish_row_avx2(sums, has_alpha, matrix, out) };
        }
        if is_x86_feature_detected!("sse4.1") {
            // SAFETY: SSE4.1 was just detected.
            return unsafe { x86::finish_row_sse41(sums, has_alpha, matrix, out) };
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: NEON is always available on aarch64.
        unsafe { neon::finish_row_neon(sums, has_alpha, matrix, out) }
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        let _ = (sums, has_alpha, matrix, out);
        0
    }
}

#[cfg(target_arch = "x86_64")]
pub(super) mod x86 {
    use super::{INV_BIAS, Matrix};
    use std::arch::x86_64::*;

    #[inline(always)]
    fn read_u16_ne(slice: &[u8], at: usize) -> i32 {
        i32::from(u16::from_ne_bytes([slice[at], slice[at + 1]]))
    }

    #[target_feature(enable = "sse4.1")]
    #[inline]
    unsafe fn load_u32_as_u32x4(ptr: *const u8) -> __m128i {
        // SAFETY: caller guarantees at least 4 readable bytes at `ptr`.
        _mm_cvtepu8_epi32(unsafe { _mm_loadu_si32(ptr.cast()) })
    }

    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn load_u32x2_as_u32x8(p0: *const u8, p1: *const u8) -> __m256i {
        // SAFETY: caller guarantees at least 4 readable bytes at `p0` and `p1`.
        let lo = unsafe { (p0.cast::<u32>()).read_unaligned() };
        // SAFETY: caller guarantees at least 4 readable bytes at `p1`.
        let hi = unsafe { (p1.cast::<u32>()).read_unaligned() };
        let packed = _mm_cvtsi64_si128((u64::from(lo) | (u64::from(hi) << 32)) as i64);
        _mm256_cvtepu8_epi32(packed)
    }

    #[target_feature(enable = "sse4.1")]
    #[inline]
    unsafe fn pack_yuv4_sse41(
        yv: __m128i,
        uv: __m128i,
        vv: __m128i,
        av: __m128i,
        matrix: Option<&Matrix>,
    ) -> __m128i {
        let (b, g, r) = match matrix {
            None => (uv, yv, vv),
            Some(m) => {
                let zero = _mm_setzero_si128();
                let c255 = _mm_set1_epi32(255);
                let c128 = _mm_set1_epi32(128);
                let half = _mm_set1_epi32(1 << 15);
                let ym = _mm_mullo_epi32(
                    _mm_set1_epi32(m.y),
                    _mm_sub_epi32(yv, _mm_set1_epi32(m.black)),
                );
                let uc = _mm_sub_epi32(uv, c128);
                let vc = _mm_sub_epi32(vv, c128);
                let b = _mm_srai_epi32::<16>(_mm_add_epi32(
                    _mm_add_epi32(ym, _mm_mullo_epi32(_mm_set1_epi32(m.blue_u), uc)),
                    half,
                ));
                let g = _mm_srai_epi32::<16>(_mm_add_epi32(
                    _mm_add_epi32(
                        ym,
                        _mm_add_epi32(
                            _mm_mullo_epi32(_mm_set1_epi32(m.green_u), uc),
                            _mm_mullo_epi32(_mm_set1_epi32(m.green_v), vc),
                        ),
                    ),
                    half,
                ));
                let r = _mm_srai_epi32::<16>(_mm_add_epi32(
                    _mm_add_epi32(ym, _mm_mullo_epi32(_mm_set1_epi32(m.red_v), vc)),
                    half,
                ));
                (
                    _mm_max_epi32(zero, _mm_min_epi32(c255, b)),
                    _mm_max_epi32(zero, _mm_min_epi32(c255, g)),
                    _mm_max_epi32(zero, _mm_min_epi32(c255, r)),
                )
            }
        };
        let bg = _mm_or_si128(b, _mm_slli_epi32::<8>(g));
        let ra = _mm_or_si128(_mm_slli_epi32::<16>(r), _mm_slli_epi32::<24>(av));
        _mm_or_si128(bg, ra)
    }

    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn pack_yuv8_avx2(
        yv: __m256i,
        uv: __m256i,
        vv: __m256i,
        av: __m256i,
        matrix: Option<&Matrix>,
    ) -> __m256i {
        let (b, g, r) = match matrix {
            None => (uv, yv, vv),
            Some(m) => {
                let zero = _mm256_setzero_si256();
                let c255 = _mm256_set1_epi32(255);
                let c128 = _mm256_set1_epi32(128);
                let half = _mm256_set1_epi32(1 << 15);
                let ym = _mm256_mullo_epi32(
                    _mm256_set1_epi32(m.y),
                    _mm256_sub_epi32(yv, _mm256_set1_epi32(m.black)),
                );
                let uc = _mm256_sub_epi32(uv, c128);
                let vc = _mm256_sub_epi32(vv, c128);
                let b = _mm256_srai_epi32::<16>(_mm256_add_epi32(
                    _mm256_add_epi32(ym, _mm256_mullo_epi32(_mm256_set1_epi32(m.blue_u), uc)),
                    half,
                ));
                let g = _mm256_srai_epi32::<16>(_mm256_add_epi32(
                    _mm256_add_epi32(
                        ym,
                        _mm256_add_epi32(
                            _mm256_mullo_epi32(_mm256_set1_epi32(m.green_u), uc),
                            _mm256_mullo_epi32(_mm256_set1_epi32(m.green_v), vc),
                        ),
                    ),
                    half,
                ));
                let r = _mm256_srai_epi32::<16>(_mm256_add_epi32(
                    _mm256_add_epi32(ym, _mm256_mullo_epi32(_mm256_set1_epi32(m.red_v), vc)),
                    half,
                ));
                (
                    _mm256_max_epi32(zero, _mm256_min_epi32(c255, b)),
                    _mm256_max_epi32(zero, _mm256_min_epi32(c255, g)),
                    _mm256_max_epi32(zero, _mm256_min_epi32(c255, r)),
                )
            }
        };
        let bg = _mm256_or_si256(b, _mm256_slli_epi32::<8>(g));
        let ra = _mm256_or_si256(_mm256_slli_epi32::<16>(r), _mm256_slli_epi32::<24>(av));
        _mm256_or_si256(bg, ra)
    }

    #[target_feature(enable = "avx2")]
    pub(crate) unsafe fn row_1to1_avx2(
        y: &[u8],
        chroma: Option<(&[u8], &[u8], usize)>,
        alpha: Option<&[u8]>,
        matrix: Option<&Matrix>,
        out: &mut [u8],
    ) -> usize {
        let width = y.len().min(out.len() / 4);
        let n = width & !7;
        if n == 0 {
            return 0;
        }
        let zero = _mm256_setzero_si256();
        let c128 = _mm256_set1_epi32(128);
        let c255 = _mm256_set1_epi32(255);
        let mut x = 0;
        while x < n {
            // SAFETY: `x + 8 <= n <= y.len()`.
            let mut yv = _mm256_cvtepu8_epi32(unsafe { _mm_loadl_epi64(y.as_ptr().add(x).cast()) });
            let (mut uv, mut vv) = match chroma {
                Some((u, v, 0)) => {
                    // SAFETY: `x + 8 <= n <= u.len(), v.len()` for 4:4:4.
                    unsafe {
                        (
                            _mm256_cvtepu8_epi32(_mm_loadl_epi64(u.as_ptr().add(x).cast())),
                            _mm256_cvtepu8_epi32(_mm_loadl_epi64(v.as_ptr().add(x).cast())),
                        )
                    }
                }
                Some((u, v, _)) => {
                    let cx = x >> 1;
                    // SAFETY: `x + 8 <= width`, so `cx + 4 <= width.div_ceil(2) <= u.len(), v.len()`.
                    let (u4, v4) = unsafe {
                        (
                            _mm_loadu_si32(u.as_ptr().add(cx).cast()),
                            _mm_loadu_si32(v.as_ptr().add(cx).cast()),
                        )
                    };
                    (
                        _mm256_cvtepu8_epi32(_mm_unpacklo_epi8(u4, u4)),
                        _mm256_cvtepu8_epi32(_mm_unpacklo_epi8(v4, v4)),
                    )
                }
                None => (c128, c128),
            };
            let av = match alpha {
                Some(a) => {
                    // SAFETY: `x + 8 <= n <= a.len()`.
                    let av =
                        _mm256_cvtepu8_epi32(unsafe { _mm_loadl_epi64(a.as_ptr().add(x).cast()) });
                    let nz = _mm256_cmpgt_epi32(av, zero);
                    yv = _mm256_and_si256(yv, nz);
                    uv = _mm256_and_si256(uv, nz);
                    vv = _mm256_and_si256(vv, nz);
                    av
                }
                None => c255,
            };
            // SAFETY: AVX2 is active on this function.
            let bgra = unsafe { pack_yuv8_avx2(yv, uv, vv, av, matrix) };
            // SAFETY: `(x + 8) * 4 <= n * 4 <= out.len()`.
            unsafe { _mm256_storeu_si256(out.as_mut_ptr().add(x * 4).cast(), bgra) };
            x += 8;
        }
        n
    }

    #[target_feature(enable = "sse4.1")]
    pub(crate) unsafe fn row_1to1_sse41(
        y: &[u8],
        chroma: Option<(&[u8], &[u8], usize)>,
        alpha: Option<&[u8]>,
        matrix: Option<&Matrix>,
        out: &mut [u8],
    ) -> usize {
        let width = y.len().min(out.len() / 4);
        let n = width & !3;
        if n == 0 {
            return 0;
        }
        let zero = _mm_setzero_si128();
        let c128 = _mm_set1_epi32(128);
        let c255 = _mm_set1_epi32(255);
        let mut x = 0;
        while x < n {
            // SAFETY: `x + 4 <= n <= y.len()`.
            let mut yv = unsafe { load_u32_as_u32x4(y.as_ptr().add(x)) };
            let (mut uv, mut vv) = match chroma {
                Some((u, v, 0)) => {
                    // SAFETY: `x + 4 <= n <= u.len(), v.len()`.
                    unsafe {
                        (
                            load_u32_as_u32x4(u.as_ptr().add(x)),
                            load_u32_as_u32x4(v.as_ptr().add(x)),
                        )
                    }
                }
                Some((u, v, _)) => {
                    let cx = x >> 1;
                    let u2 = _mm_cvtsi32_si128(read_u16_ne(u, cx));
                    let v2 = _mm_cvtsi32_si128(read_u16_ne(v, cx));
                    (
                        _mm_cvtepu8_epi32(_mm_unpacklo_epi8(u2, u2)),
                        _mm_cvtepu8_epi32(_mm_unpacklo_epi8(v2, v2)),
                    )
                }
                None => (c128, c128),
            };
            let av = match alpha {
                Some(a) => {
                    // SAFETY: `x + 4 <= n <= a.len()`.
                    let av = unsafe { load_u32_as_u32x4(a.as_ptr().add(x)) };
                    let nz = _mm_cmpgt_epi32(av, zero);
                    yv = _mm_and_si128(yv, nz);
                    uv = _mm_and_si128(uv, nz);
                    vv = _mm_and_si128(vv, nz);
                    av
                }
                None => c255,
            };
            // SAFETY: SSE4.1 is active on this function.
            let bgra = unsafe { pack_yuv4_sse41(yv, uv, vv, av, matrix) };
            // SAFETY: `(x + 4) * 4 <= n * 4 <= out.len()`.
            unsafe { _mm_storeu_si128(out.as_mut_ptr().add(x * 4).cast(), bgra) };
            x += 4;
        }
        n
    }

    /// Sums each 4-tap lane of `(wa, wy, wu, wv)` into `[sa, sy, su, sv]` per
    /// 128-bit lane using single-uop unpacks and adds instead of microcoded `vphaddd`.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn hsum4x4_avx2(wa: __m256i, wy: __m256i, wu: __m256i, wv: __m256i) -> __m256i {
        let s01 = _mm256_add_epi32(_mm256_unpacklo_epi32(wa, wy), _mm256_unpackhi_epi32(wa, wy));
        let s23 = _mm256_add_epi32(_mm256_unpacklo_epi32(wu, wv), _mm256_unpackhi_epi32(wu, wv));
        _mm256_add_epi32(
            _mm256_unpacklo_epi64(s01, s23),
            _mm256_unpackhi_epi64(s01, s23),
        )
    }

    #[target_feature(enable = "sse4.1")]
    #[inline]
    unsafe fn hsum4x4_sse41(wa: __m128i, wy: __m128i, wu: __m128i, wv: __m128i) -> __m128i {
        let s01 = _mm_add_epi32(_mm_unpacklo_epi32(wa, wy), _mm_unpackhi_epi32(wa, wy));
        let s23 = _mm_add_epi32(_mm_unpacklo_epi32(wu, wv), _mm_unpackhi_epi32(wu, wv));
        _mm_add_epi32(_mm_unpacklo_epi64(s01, s23), _mm_unpackhi_epi64(s01, s23))
    }

    #[target_feature(enable = "avx2")]
    pub(crate) unsafe fn horiz_taps4_avx2(
        bases: &[usize],
        weights: &[[u32; 4]],
        y: &[u8],
        u: &[u8],
        v: &[u8],
        alpha: Option<&[u8]>,
        out: &mut [[u32; 4]],
    ) -> usize {
        let count = bases.len().min(weights.len()).min(out.len());
        let min_len = y
            .len()
            .min(u.len())
            .min(v.len())
            .min(alpha.map_or(usize::MAX, |a| a.len()));
        if count < 2 || min_len < 4 || bases[..count].iter().any(|&b| b > min_len - 4) {
            return 0;
        }
        let pairs = count & !1;
        let (yp, up, vp) = (y.as_ptr(), u.as_ptr(), v.as_ptr());
        let mut i = 0;
        if let Some(a) = alpha {
            let ap = a.as_ptr();
            while i < pairs {
                let (b0, b1) = (bases[i], bases[i + 1]);
                // SAFETY: `i + 2 <= pairs <= weights.len()`, `b0, b1 <= min_len - 4`,
                // and `i + 2 <= out.len()`.
                unsafe {
                    let w = _mm256_loadu_si256(weights.as_ptr().add(i).cast());
                    let wa = _mm256_mullo_epi32(w, load_u32x2_as_u32x8(ap.add(b0), ap.add(b1)));
                    let wy = _mm256_mullo_epi32(wa, load_u32x2_as_u32x8(yp.add(b0), yp.add(b1)));
                    let wu = _mm256_mullo_epi32(wa, load_u32x2_as_u32x8(up.add(b0), up.add(b1)));
                    let wv = _mm256_mullo_epi32(wa, load_u32x2_as_u32x8(vp.add(b0), vp.add(b1)));
                    let res = hsum4x4_avx2(wa, wy, wu, wv);
                    _mm256_storeu_si256(out.as_mut_ptr().add(i).cast(), res);
                }
                i += 2;
            }
        } else {
            let zero = _mm256_setzero_si256();
            while i < pairs {
                let (b0, b1) = (bases[i], bases[i + 1]);
                // SAFETY: `i + 2 <= pairs <= weights.len()`, `b0, b1 <= min_len - 4`,
                // and `i + 2 <= out.len()`.
                unsafe {
                    let w = _mm256_loadu_si256(weights.as_ptr().add(i).cast());
                    let wy = _mm256_mullo_epi32(w, load_u32x2_as_u32x8(yp.add(b0), yp.add(b1)));
                    let wu = _mm256_mullo_epi32(w, load_u32x2_as_u32x8(up.add(b0), up.add(b1)));
                    let wv = _mm256_mullo_epi32(w, load_u32x2_as_u32x8(vp.add(b0), vp.add(b1)));
                    let res = hsum4x4_avx2(zero, wy, wu, wv);
                    _mm256_storeu_si256(out.as_mut_ptr().add(i).cast(), res);
                }
                i += 2;
            }
        }
        pairs
    }

    #[target_feature(enable = "sse4.1")]
    pub(crate) unsafe fn horiz_taps4_sse41(
        bases: &[usize],
        weights: &[[u32; 4]],
        y: &[u8],
        u: &[u8],
        v: &[u8],
        alpha: Option<&[u8]>,
        out: &mut [[u32; 4]],
    ) -> usize {
        let count = bases.len().min(weights.len()).min(out.len());
        let min_len = y
            .len()
            .min(u.len())
            .min(v.len())
            .min(alpha.map_or(usize::MAX, |a| a.len()));
        if count == 0 || min_len < 4 || bases[..count].iter().any(|&b| b > min_len - 4) {
            return 0;
        }
        let (yp, up, vp) = (y.as_ptr(), u.as_ptr(), v.as_ptr());
        if let Some(a) = alpha {
            let ap = a.as_ptr();
            for ((&base, w), dst) in bases[..count]
                .iter()
                .zip(&weights[..count])
                .zip(&mut out[..count])
            {
                // SAFETY: `base <= min_len - 4`; `w` and `dst` are `[u32; 4]` (16 bytes).
                unsafe {
                    let wv_k = _mm_loadu_si128(w.as_ptr().cast());
                    let wa = _mm_mullo_epi32(wv_k, load_u32_as_u32x4(ap.add(base)));
                    let wy = _mm_mullo_epi32(wa, load_u32_as_u32x4(yp.add(base)));
                    let wu = _mm_mullo_epi32(wa, load_u32_as_u32x4(up.add(base)));
                    let wv = _mm_mullo_epi32(wa, load_u32_as_u32x4(vp.add(base)));
                    _mm_storeu_si128(dst.as_mut_ptr().cast(), hsum4x4_sse41(wa, wy, wu, wv));
                }
            }
        } else {
            let zero = _mm_setzero_si128();
            for ((&base, w), dst) in bases[..count]
                .iter()
                .zip(&weights[..count])
                .zip(&mut out[..count])
            {
                // SAFETY: `base <= min_len - 4`; `w` and `dst` are `[u32; 4]` (16 bytes).
                unsafe {
                    let wv_k = _mm_loadu_si128(w.as_ptr().cast());
                    let wy = _mm_mullo_epi32(wv_k, load_u32_as_u32x4(yp.add(base)));
                    let wu = _mm_mullo_epi32(wv_k, load_u32_as_u32x4(up.add(base)));
                    let wv = _mm_mullo_epi32(wv_k, load_u32_as_u32x4(vp.add(base)));
                    _mm_storeu_si128(dst.as_mut_ptr().cast(), hsum4x4_sse41(zero, wy, wu, wv));
                }
            }
        }
        count
    }

    #[target_feature(enable = "avx2")]
    pub(crate) unsafe fn vert_row_avx2(
        horiz: &[[u32; 4]],
        down: u32,
        sums: &mut [[u32; 4]],
        add: bool,
    ) -> usize {
        let count = horiz.len().min(sums.len());
        let pairs = count & !1;
        let dv = _mm256_set1_epi32(down as i32);
        let mut i = 0;
        if add {
            while i < pairs {
                // SAFETY: `i + 2 <= pairs <= horiz.len(), sums.len()` (32 bytes each).
                unsafe {
                    let h = _mm256_loadu_si256(horiz.as_ptr().add(i).cast());
                    let s = _mm256_loadu_si256(sums.as_ptr().add(i).cast());
                    let prod = _mm256_mullo_epi32(h, dv);
                    _mm256_storeu_si256(sums.as_mut_ptr().add(i).cast(), _mm256_add_epi32(s, prod));
                }
                i += 2;
            }
        } else {
            while i < pairs {
                // SAFETY: `i + 2 <= pairs <= horiz.len(), sums.len()` (32 bytes each).
                unsafe {
                    let h = _mm256_loadu_si256(horiz.as_ptr().add(i).cast());
                    _mm256_storeu_si256(sums.as_mut_ptr().add(i).cast(), _mm256_mullo_epi32(h, dv));
                }
                i += 2;
            }
        }
        pairs
    }

    #[target_feature(enable = "sse4.1")]
    pub(crate) unsafe fn vert_row_sse41(
        horiz: &[[u32; 4]],
        down: u32,
        sums: &mut [[u32; 4]],
        add: bool,
    ) -> usize {
        let count = horiz.len().min(sums.len());
        let dv = _mm_set1_epi32(down as i32);
        if add {
            for (h, s) in horiz[..count].iter().zip(&mut sums[..count]) {
                // SAFETY: `h` and `s` are `[u32; 4]` (16 bytes).
                unsafe {
                    let hv = _mm_loadu_si128(h.as_ptr().cast());
                    let sv = _mm_loadu_si128(s.as_ptr().cast());
                    let prod = _mm_mullo_epi32(hv, dv);
                    _mm_storeu_si128(s.as_mut_ptr().cast(), _mm_add_epi32(sv, prod));
                }
            }
        } else {
            for (h, s) in horiz[..count].iter().zip(&mut sums[..count]) {
                // SAFETY: `h` and `s` are `[u32; 4]` (16 bytes).
                unsafe {
                    let hv = _mm_loadu_si128(h.as_ptr().cast());
                    _mm_storeu_si128(s.as_mut_ptr().cast(), _mm_mullo_epi32(hv, dv));
                }
            }
        }
        count
    }

    #[target_feature(enable = "sse4.1")]
    #[inline]
    unsafe fn transpose4_sse41(
        sums: &[[u32; 4]],
        at: usize,
    ) -> (__m128i, __m128i, __m128i, __m128i) {
        // SAFETY: caller guarantees `at + 4 <= sums.len()`.
        let (p0, p1, p2, p3) = unsafe {
            let ptr = sums.as_ptr().add(at).cast::<__m128i>();
            (
                _mm_loadu_si128(ptr),
                _mm_loadu_si128(ptr.add(1)),
                _mm_loadu_si128(ptr.add(2)),
                _mm_loadu_si128(ptr.add(3)),
            )
        };
        let t0 = _mm_unpacklo_epi32(p0, p1);
        let t1 = _mm_unpacklo_epi32(p2, p3);
        let t2 = _mm_unpackhi_epi32(p0, p1);
        let t3 = _mm_unpackhi_epi32(p2, p3);
        (
            _mm_unpacklo_epi64(t0, t1),
            _mm_unpackhi_epi64(t0, t1),
            _mm_unpacklo_epi64(t2, t3),
            _mm_unpackhi_epi64(t2, t3),
        )
    }

    #[target_feature(enable = "avx2")]
    pub(crate) unsafe fn finish_row_avx2(
        sums: &[[u32; 4]],
        has_alpha: bool,
        matrix: Option<&Matrix>,
        out: &mut [u8],
    ) -> usize {
        let count = sums.len().min(out.len() / 4);
        let n = count & !3;
        if n == 0 {
            return 0;
        }
        let one = _mm_set1_epi32(1);
        let half = _mm_set1_epi32(1 << 15);
        let sign = _mm_set1_epi32(i32::MIN);
        let c255 = _mm_set1_epi32(255);
        let bias = _mm256_set1_pd(2_147_483_648.0);
        let inv_bias = _mm256_set1_pd(INV_BIAS);
        let mut x = 0;
        while x < n {
            // SAFETY: `x + 4 <= n <= sums.len()`, and AVX2 implies SSE4.1.
            let (sa, sy, su, sv) = unsafe { transpose4_sse41(sums, x) };
            let (yv, uv, vv, av) = if has_alpha {
                // `sa <= 255 << 16 < i32::MAX`, so signed max and i32->f64 are exact.
                let inv = _mm256_div_pd(inv_bias, _mm256_cvtepi32_pd(_mm_max_epi32(sa, one)));
                let div = |v: __m128i| {
                    let f = _mm256_add_pd(_mm256_cvtepi32_pd(_mm_xor_si128(v, sign)), bias);
                    _mm256_cvttpd_epi32(_mm256_mul_pd(f, inv))
                };
                (
                    div(sy),
                    div(su),
                    div(sv),
                    _mm_srli_epi32::<16>(_mm_add_epi32(sa, half)),
                )
            } else {
                (
                    _mm_srli_epi32::<16>(sy),
                    _mm_srli_epi32::<16>(su),
                    _mm_srli_epi32::<16>(sv),
                    c255,
                )
            };
            // SAFETY: AVX2 implies SSE4.1.
            let bgra = unsafe { pack_yuv4_sse41(yv, uv, vv, av, matrix) };
            // SAFETY: `(x + 4) * 4 <= n * 4 <= out.len()`.
            unsafe { _mm_storeu_si128(out.as_mut_ptr().add(x * 4).cast(), bgra) };
            x += 4;
        }
        n
    }

    #[target_feature(enable = "sse4.1")]
    pub(crate) unsafe fn finish_row_sse41(
        sums: &[[u32; 4]],
        has_alpha: bool,
        matrix: Option<&Matrix>,
        out: &mut [u8],
    ) -> usize {
        let count = sums.len().min(out.len() / 4);
        let n = count & !3;
        if n == 0 {
            return 0;
        }
        let one = _mm_set1_epi32(1);
        let half = _mm_set1_epi32(1 << 15);
        let sign = _mm_set1_epi32(i32::MIN);
        let c255 = _mm_set1_epi32(255);
        let bias = _mm_set1_pd(2_147_483_648.0);
        let inv_bias = _mm_set1_pd(INV_BIAS);
        let mut x = 0;
        while x < n {
            // SAFETY: `x + 4 <= n <= sums.len()`.
            let (sa, sy, su, sv) = unsafe { transpose4_sse41(sums, x) };
            let (yv, uv, vv, av) = if has_alpha {
                let denom = _mm_max_epi32(sa, one);
                let inv_lo = _mm_div_pd(inv_bias, _mm_cvtepi32_pd(denom));
                let inv_hi =
                    _mm_div_pd(inv_bias, _mm_cvtepi32_pd(_mm_unpackhi_epi64(denom, denom)));
                let div = |v: __m128i| {
                    let flip = _mm_xor_si128(v, sign);
                    let lo = _mm_add_pd(_mm_cvtepi32_pd(flip), bias);
                    let hi = _mm_add_pd(_mm_cvtepi32_pd(_mm_unpackhi_epi64(flip, flip)), bias);
                    let q_lo = _mm_cvttpd_epi32(_mm_mul_pd(lo, inv_lo));
                    let q_hi = _mm_cvttpd_epi32(_mm_mul_pd(hi, inv_hi));
                    _mm_unpacklo_epi64(q_lo, q_hi)
                };
                (
                    div(sy),
                    div(su),
                    div(sv),
                    _mm_srli_epi32::<16>(_mm_add_epi32(sa, half)),
                )
            } else {
                (
                    _mm_srli_epi32::<16>(sy),
                    _mm_srli_epi32::<16>(su),
                    _mm_srli_epi32::<16>(sv),
                    c255,
                )
            };
            // SAFETY: SSE4.1 is active on this function.
            let bgra = unsafe { pack_yuv4_sse41(yv, uv, vv, av, matrix) };
            // SAFETY: `(x + 4) * 4 <= n * 4 <= out.len()`.
            unsafe { _mm_storeu_si128(out.as_mut_ptr().add(x * 4).cast(), bgra) };
            x += 4;
        }
        n
    }
}

#[cfg(target_arch = "aarch64")]
mod neon {
    use super::{INV_BIAS, Matrix};
    use std::arch::aarch64::*;

    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn load_u8x4_as_u32x4(slice: &[u8], at: usize) -> uint32x4_t {
        let packed = u32::from_ne_bytes([slice[at], slice[at + 1], slice[at + 2], slice[at + 3]]);
        let bytes = vreinterpret_u8_u32(vdup_n_u32(packed));
        vmovl_u16(vget_low_u16(vmovl_u8(bytes)))
    }

    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn pack_yuv4_neon(
        yv: int32x4_t,
        uv: int32x4_t,
        vv: int32x4_t,
        av: uint32x4_t,
        matrix: Option<&Matrix>,
    ) -> uint32x4_t {
        let (b, g, r) = match matrix {
            None => (
                vreinterpretq_u32_s32(uv),
                vreinterpretq_u32_s32(yv),
                vreinterpretq_u32_s32(vv),
            ),
            Some(m) => {
                let zero = vdupq_n_s32(0);
                let c255 = vdupq_n_s32(255);
                let c128 = vdupq_n_s32(128);
                let half = vdupq_n_s32(1 << 15);
                let ym = vmulq_s32(vdupq_n_s32(m.y), vsubq_s32(yv, vdupq_n_s32(m.black)));
                let uc = vsubq_s32(uv, c128);
                let vc = vsubq_s32(vv, c128);
                let b =
                    vshrq_n_s32::<16>(vaddq_s32(vmlaq_s32(ym, vdupq_n_s32(m.blue_u), uc), half));
                let g = vshrq_n_s32::<16>(vaddq_s32(
                    vmlaq_s32(
                        vmlaq_s32(ym, vdupq_n_s32(m.green_u), uc),
                        vdupq_n_s32(m.green_v),
                        vc,
                    ),
                    half,
                ));
                let r = vshrq_n_s32::<16>(vaddq_s32(vmlaq_s32(ym, vdupq_n_s32(m.red_v), vc), half));
                (
                    vreinterpretq_u32_s32(vmaxq_s32(zero, vminq_s32(c255, b))),
                    vreinterpretq_u32_s32(vmaxq_s32(zero, vminq_s32(c255, g))),
                    vreinterpretq_u32_s32(vmaxq_s32(zero, vminq_s32(c255, r))),
                )
            }
        };
        let bg = vorrq_u32(b, vshlq_n_u32::<8>(g));
        let ra = vorrq_u32(vshlq_n_u32::<16>(r), vshlq_n_u32::<24>(av));
        vorrq_u32(bg, ra)
    }

    #[target_feature(enable = "neon")]
    pub(super) unsafe fn row_1to1_neon(
        y: &[u8],
        chroma: Option<(&[u8], &[u8], usize)>,
        alpha: Option<&[u8]>,
        matrix: Option<&Matrix>,
        out: &mut [u8],
    ) -> usize {
        let width = y.len().min(out.len() / 4);
        let n = width & !3;
        if n == 0 {
            return 0;
        }
        let zero = vdupq_n_u32(0);
        let c128 = vdupq_n_s32(128);
        let c255 = vdupq_n_u32(255);
        let mut x = 0;
        while x < n {
            // SAFETY: `x + 4 <= n <= y.len()`.
            let mut yv = vreinterpretq_s32_u32(unsafe { load_u8x4_as_u32x4(y, x) });
            let (mut uv, mut vv) = match chroma {
                Some((u, v, 0)) => {
                    // SAFETY: `x + 4 <= n <= u.len(), v.len()`.
                    unsafe {
                        (
                            vreinterpretq_s32_u32(load_u8x4_as_u32x4(u, x)),
                            vreinterpretq_s32_u32(load_u8x4_as_u32x4(v, x)),
                        )
                    }
                }
                Some((u, v, _)) => {
                    let cx = x >> 1;
                    let u4 = [u[cx], u[cx], u[cx + 1], u[cx + 1]];
                    let v4 = [v[cx], v[cx], v[cx + 1], v[cx + 1]];
                    // SAFETY: `u4` and `v4` have 4 bytes.
                    unsafe {
                        (
                            vreinterpretq_s32_u32(load_u8x4_as_u32x4(&u4, 0)),
                            vreinterpretq_s32_u32(load_u8x4_as_u32x4(&v4, 0)),
                        )
                    }
                }
                None => (c128, c128),
            };
            let av = match alpha {
                Some(a) => {
                    // SAFETY: `x + 4 <= n <= a.len()`.
                    let av = unsafe { load_u8x4_as_u32x4(a, x) };
                    let nz = vreinterpretq_s32_u32(vcgtq_u32(av, zero));
                    yv = vandq_s32(yv, nz);
                    uv = vandq_s32(uv, nz);
                    vv = vandq_s32(vv, nz);
                    av
                }
                None => c255,
            };
            // SAFETY: NEON is available on aarch64.
            let bgra = unsafe { pack_yuv4_neon(yv, uv, vv, av, matrix) };
            // SAFETY: `(x + 4) * 4 <= n * 4 <= out.len()`.
            unsafe { vst1q_u8(out.as_mut_ptr().add(x * 4), vreinterpretq_u8_u32(bgra)) };
            x += 4;
        }
        n
    }

    #[target_feature(enable = "neon")]
    pub(super) unsafe fn horiz_taps4_neon(
        bases: &[usize],
        weights: &[[u32; 4]],
        y: &[u8],
        u: &[u8],
        v: &[u8],
        alpha: Option<&[u8]>,
        out: &mut [[u32; 4]],
    ) -> usize {
        let count = bases.len().min(weights.len()).min(out.len());
        if let Some(a) = alpha {
            for ((&base, w), dst) in bases[..count]
                .iter()
                .zip(&weights[..count])
                .zip(&mut out[..count])
            {
                // SAFETY: `w` and `dst` are `[u32; 4]`; `base + 4 <= plane.len()`.
                unsafe {
                    let wv_k = vld1q_u32(w.as_ptr());
                    let wa = vmulq_u32(wv_k, load_u8x4_as_u32x4(a, base));
                    let wy = vmulq_u32(wa, load_u8x4_as_u32x4(y, base));
                    let wu = vmulq_u32(wa, load_u8x4_as_u32x4(u, base));
                    let wv = vmulq_u32(wa, load_u8x4_as_u32x4(v, base));
                    let t0 = vpaddq_u32(wa, wy);
                    let t1 = vpaddq_u32(wu, wv);
                    vst1q_u32(dst.as_mut_ptr(), vpaddq_u32(t0, t1));
                }
            }
        } else {
            let zero = vdupq_n_u32(0);
            for ((&base, w), dst) in bases[..count]
                .iter()
                .zip(&weights[..count])
                .zip(&mut out[..count])
            {
                // SAFETY: `w` and `dst` are `[u32; 4]`; `base + 4 <= plane.len()`.
                unsafe {
                    let wv_k = vld1q_u32(w.as_ptr());
                    let wy = vmulq_u32(wv_k, load_u8x4_as_u32x4(y, base));
                    let wu = vmulq_u32(wv_k, load_u8x4_as_u32x4(u, base));
                    let wv = vmulq_u32(wv_k, load_u8x4_as_u32x4(v, base));
                    let t0 = vpaddq_u32(zero, wy);
                    let t1 = vpaddq_u32(wu, wv);
                    vst1q_u32(dst.as_mut_ptr(), vpaddq_u32(t0, t1));
                }
            }
        }
        count
    }

    #[target_feature(enable = "neon")]
    pub(super) unsafe fn vert_row_neon(
        horiz: &[[u32; 4]],
        down: u32,
        sums: &mut [[u32; 4]],
        add: bool,
    ) -> usize {
        let count = horiz.len().min(sums.len());
        let dv = vdupq_n_u32(down);
        if add {
            for (h, s) in horiz[..count].iter().zip(&mut sums[..count]) {
                // SAFETY: `h` and `s` are `[u32; 4]`.
                unsafe {
                    let hv = vld1q_u32(h.as_ptr());
                    let sv = vld1q_u32(s.as_ptr());
                    vst1q_u32(s.as_mut_ptr(), vmlaq_u32(sv, hv, dv));
                }
            }
        } else {
            for (h, s) in horiz[..count].iter().zip(&mut sums[..count]) {
                // SAFETY: `h` and `s` are `[u32; 4]`.
                unsafe {
                    let hv = vld1q_u32(h.as_ptr());
                    vst1q_u32(s.as_mut_ptr(), vmulq_u32(hv, dv));
                }
            }
        }
        count
    }

    #[target_feature(enable = "neon")]
    pub(super) unsafe fn finish_row_neon(
        sums: &[[u32; 4]],
        has_alpha: bool,
        matrix: Option<&Matrix>,
        out: &mut [u8],
    ) -> usize {
        let count = sums.len().min(out.len() / 4);
        let n = count & !3;
        if n == 0 {
            return 0;
        }
        let one = vdupq_n_u32(1);
        let half = vdupq_n_u32(1 << 15);
        let c255 = vdupq_n_u32(255);
        let inv_bias = vdupq_n_f64(INV_BIAS);
        let mut x = 0;
        while x < n {
            // SAFETY: `x + 4 <= n <= sums.len()`, so 16 contiguous u32s exist.
            let uint32x4x4_t(sa, sy, su, sv) =
                unsafe { vld4q_u32(sums.as_ptr().add(x).cast::<u32>()) };
            let (yv, uv, vv, av) = if has_alpha {
                let denom = vmaxq_u32(sa, one);
                let inv_lo = vdivq_f64(inv_bias, vcvtq_f64_u64(vmovl_u32(vget_low_u32(denom))));
                let inv_hi = vdivq_f64(inv_bias, vcvtq_f64_u64(vmovl_u32(vget_high_u32(denom))));
                let div = |v: uint32x4_t| {
                    let lo =
                        vcvtq_s64_f64(vmulq_f64(vcvtq_f64_u64(vmovl_u32(vget_low_u32(v))), inv_lo));
                    let hi = vcvtq_s64_f64(vmulq_f64(
                        vcvtq_f64_u64(vmovl_u32(vget_high_u32(v))),
                        inv_hi,
                    ));
                    vcombine_s32(vmovn_s64(lo), vmovn_s64(hi))
                };
                (
                    div(sy),
                    div(su),
                    div(sv),
                    vshrq_n_u32::<16>(vaddq_u32(sa, half)),
                )
            } else {
                (
                    vreinterpretq_s32_u32(vshrq_n_u32::<16>(sy)),
                    vreinterpretq_s32_u32(vshrq_n_u32::<16>(su)),
                    vreinterpretq_s32_u32(vshrq_n_u32::<16>(sv)),
                    c255,
                )
            };
            // SAFETY: NEON is available on aarch64.
            let bgra = unsafe { pack_yuv4_neon(yv, uv, vv, av, matrix) };
            // SAFETY: `(x + 4) * 4 <= n * 4 <= out.len()`.
            unsafe { vst1q_u8(out.as_mut_ptr().add(x * 4), vreinterpretq_u8_u32(bgra)) };
            x += 4;
        }
        n
    }
}

#[cfg(all(test, target_arch = "x86_64"))]
mod tests {
    use super::x86;
    use super::*;
    use crate::color::{
        Colors, Spans, finish_row_alpha_scalar, finish_row_opaque_scalar, horiz_taps4_scalar,
        row_1to1_scalar, vert_row_scalar,
    };

    fn pattern(len: usize, seed: u32) -> Vec<u8> {
        let mut x = seed ^ 0x9E37_79B9;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                match x & 7 {
                    0 => 0,
                    1 => 255,
                    _ => (x >> 8) as u8,
                }
            })
            .collect()
    }

    fn all_matrices() -> Vec<Option<Matrix>> {
        let mut out = vec![None];
        for matrix in [1u16, 6, 9] {
            for is_full in [true, false] {
                out.push(Some(Colors { matrix, is_full }.to_rgb().unwrap()));
            }
        }
        out
    }

    #[test]
    fn sse41_and_avx2_1to1_match_scalar() {
        let has_sse41 = is_x86_feature_detected!("sse4.1");
        let has_avx2 = is_x86_feature_detected!("avx2");
        assert!(has_sse41, "expected x86-64 test host to support SSE4.1");
        let matrices = all_matrices();

        for width in [1usize, 2, 3, 4, 5, 7, 8, 9, 15, 16, 17, 31, 32, 33, 64, 65] {
            // Unaligned start slice (`+ 3`) to verify unaligned loads/stores.
            let y_raw = pattern(width + 5, width as u32 + 1);
            let u_raw = pattern(width + 5, width as u32 + 2);
            let v_raw = pattern(width + 5, width as u32 + 3);
            let a_raw = pattern(width + 5, width as u32 + 4);
            let y = &y_raw[3..3 + width];
            let a = &a_raw[1..1 + width];

            for shift_opt in [None, Some(0usize), Some(1usize)] {
                let chroma = shift_opt.map(|shift| {
                    let cw = width.div_ceil(1 << shift);
                    (&u_raw[2..2 + cw], &v_raw[2..2 + cw], shift)
                });
                for alpha in [None, Some(a)] {
                    for matrix in &matrices {
                        let mut expected = vec![0u8; width * 4];
                        row_1to1_scalar(y, chroma, alpha, matrix.as_ref(), &mut expected);

                        let mut got = vec![0u8; width * 4];
                        // SAFETY: SSE4.1 was checked above.
                        let done = unsafe {
                            x86::row_1to1_sse41(y, chroma, alpha, matrix.as_ref(), &mut got)
                        };
                        if done < width {
                            let tc = chroma.map(|(u, v, s)| (&u[done >> s..], &v[done >> s..], s));
                            row_1to1_scalar(
                                &y[done..],
                                tc,
                                alpha.map(|al| &al[done..]),
                                matrix.as_ref(),
                                &mut got[done * 4..],
                            );
                        }
                        assert_eq!(got, expected, "sse41 1to1 w={width} sub={shift_opt:?}");

                        if has_avx2 {
                            let mut got = vec![0u8; width * 4];
                            // SAFETY: AVX2 was checked above.
                            let done = unsafe {
                                x86::row_1to1_avx2(y, chroma, alpha, matrix.as_ref(), &mut got)
                            };
                            if done < width {
                                let tc =
                                    chroma.map(|(u, v, s)| (&u[done >> s..], &v[done >> s..], s));
                                row_1to1_scalar(
                                    &y[done..],
                                    tc,
                                    alpha.map(|al| &al[done..]),
                                    matrix.as_ref(),
                                    &mut got[done * 4..],
                                );
                            }
                            assert_eq!(got, expected, "avx2 1to1 w={width} sub={shift_opt:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn sse41_and_avx2_downscale_match_scalar() {
        let has_sse41 = is_x86_feature_detected!("sse4.1");
        let has_avx2 = is_x86_feature_detected!("avx2");
        assert!(has_sse41, "expected x86-64 test host to support SSE4.1");
        let matrices = all_matrices();

        for &(from, to) in &[(4, 3), (7, 5), (16, 11), (33, 21), (64, 44), (130, 44)] {
            let spans = Spans::new(from, to);
            assert!(!spans.taps4.is_empty());
            let y = pattern(from, from as u32 + 10);
            let u = pattern(from, from as u32 + 20);
            let v = pattern(from, from as u32 + 30);
            let a = pattern(from, from as u32 + 40);

            for alpha in [None, Some(a.as_slice())] {
                let mut h_ref = vec![[0u32; 4]; to];
                horiz_taps4_scalar(
                    &spans.taps4.bases,
                    &spans.taps4.weights,
                    &y,
                    &u,
                    &v,
                    alpha,
                    &mut h_ref,
                );

                let mut h_sse = vec![[0u32; 4]; to];
                // SAFETY: SSE4.1 was checked above.
                let done = unsafe {
                    x86::horiz_taps4_sse41(
                        &spans.taps4.bases,
                        &spans.taps4.weights,
                        &y,
                        &u,
                        &v,
                        alpha,
                        &mut h_sse,
                    )
                };
                horiz_taps4_scalar(
                    &spans.taps4.bases[done..],
                    &spans.taps4.weights[done..],
                    &y,
                    &u,
                    &v,
                    alpha,
                    &mut h_sse[done..],
                );
                assert_eq!(h_sse, h_ref, "sse41 horiz {from}->{to}");

                if has_avx2 {
                    let mut h_avx = vec![[0u32; 4]; to];
                    // SAFETY: AVX2 was checked above.
                    let done = unsafe {
                        x86::horiz_taps4_avx2(
                            &spans.taps4.bases,
                            &spans.taps4.weights,
                            &y,
                            &u,
                            &v,
                            alpha,
                            &mut h_avx,
                        )
                    };
                    horiz_taps4_scalar(
                        &spans.taps4.bases[done..],
                        &spans.taps4.weights[done..],
                        &y,
                        &u,
                        &v,
                        alpha,
                        &mut h_avx[done..],
                    );
                    assert_eq!(h_avx, h_ref, "avx2 horiz {from}->{to}");
                }

                // Vertical set + add (weights 100 + 156 = 256).
                let mut s_ref = vec![[0u32; 4]; to];
                vert_row_scalar(&h_ref, 100, &mut s_ref, false);
                vert_row_scalar(&h_ref, 156, &mut s_ref, true);

                let mut s_sse = vec![[0u32; 4]; to];
                // SAFETY: SSE4.1 was checked above.
                let d1 = unsafe { x86::vert_row_sse41(&h_ref, 100, &mut s_sse, false) };
                vert_row_scalar(&h_ref[d1..], 100, &mut s_sse[d1..], false);
                // SAFETY: SSE4.1 was checked above.
                let d2 = unsafe { x86::vert_row_sse41(&h_ref, 156, &mut s_sse, true) };
                vert_row_scalar(&h_ref[d2..], 156, &mut s_sse[d2..], true);
                assert_eq!(s_sse, s_ref, "sse41 vert {from}->{to}");

                if has_avx2 {
                    let mut s_avx = vec![[0u32; 4]; to];
                    // SAFETY: AVX2 was checked above.
                    let d1 = unsafe { x86::vert_row_avx2(&h_ref, 100, &mut s_avx, false) };
                    vert_row_scalar(&h_ref[d1..], 100, &mut s_avx[d1..], false);
                    // SAFETY: AVX2 was checked above.
                    let d2 = unsafe { x86::vert_row_avx2(&h_ref, 156, &mut s_avx, true) };
                    vert_row_scalar(&h_ref[d2..], 156, &mut s_avx[d2..], true);
                    assert_eq!(s_avx, s_ref, "avx2 vert {from}->{to}");
                }

                // Finish row.
                for matrix in &matrices {
                    let mut f_ref = vec![0u8; to * 4];
                    if alpha.is_some() {
                        finish_row_alpha_scalar(&s_ref, matrix.as_ref(), &mut f_ref);
                    } else {
                        finish_row_opaque_scalar(&s_ref, matrix.as_ref(), &mut f_ref);
                    }

                    let mut f_sse = vec![0u8; to * 4];
                    // SAFETY: SSE4.1 was checked above.
                    let d = unsafe {
                        x86::finish_row_sse41(&s_ref, alpha.is_some(), matrix.as_ref(), &mut f_sse)
                    };
                    if alpha.is_some() {
                        finish_row_alpha_scalar(&s_ref[d..], matrix.as_ref(), &mut f_sse[d * 4..]);
                    } else {
                        finish_row_opaque_scalar(&s_ref[d..], matrix.as_ref(), &mut f_sse[d * 4..]);
                    }
                    assert_eq!(f_sse, f_ref, "sse41 finish {from}->{to}");

                    if has_avx2 {
                        let mut f_avx = vec![0u8; to * 4];
                        // SAFETY: AVX2 was checked above.
                        let d = unsafe {
                            x86::finish_row_avx2(
                                &s_ref,
                                alpha.is_some(),
                                matrix.as_ref(),
                                &mut f_avx,
                            )
                        };
                        if alpha.is_some() {
                            finish_row_alpha_scalar(
                                &s_ref[d..],
                                matrix.as_ref(),
                                &mut f_avx[d * 4..],
                            );
                        } else {
                            finish_row_opaque_scalar(
                                &s_ref[d..],
                                matrix.as_ref(),
                                &mut f_avx[d * 4..],
                            );
                        }
                        assert_eq!(f_avx, f_ref, "avx2 finish {from}->{to}");
                    }
                }
            }
        }
    }
}
