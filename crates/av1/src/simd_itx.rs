//! Checked SSE4.1 / AVX2 2D inverse transforms for 8-bit AV1 (`4x4` through `16x16`,
//! all DCT / ADST / FLIPADST / IDTX combinations).
//!
//! Uses exact 32-bit signed arithmetic matching `itx_1d.rs` so every output pixel is
//! bit-exact with the scalar reference. Every entry point checks slice bounds in safe
//! Rust before dispatching to SIMD.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tx1d {
    Dct,
    Adst,
    FlipAdst,
    Identity,
}

fn check_rect_bounds(len: usize, off: usize, stride: isize, w: usize, h: usize) -> bool {
    if w == 0 || h == 0 {
        return true;
    }
    let Some(first_end) = off.checked_add(w) else {
        return false;
    };
    if first_end > len {
        return false;
    }
    if h == 1 {
        return true;
    }
    let Some(last_off) = off.checked_add_signed((h as isize - 1) * stride) else {
        return false;
    };
    let Some(last_end) = last_off.checked_add(w) else {
        return false;
    };
    last_end <= len
}

/// Accelerated 8-bit 2D inverse transform + add for `W <= 16 && H <= 16`.
/// Returns `true` if handled by SIMD, or `false` to fall back to the scalar path.
#[inline]
pub(crate) fn inv_txfm_add_8bit<const W: usize, const H: usize>(
    plane: &mut [u8],
    dst_off: usize,
    dst_stride: isize,
    coeff: &mut [i16],
    shift: u8,
    first: Tx1d,
    second: Tx1d,
) -> bool {
    if W > 16 || H > 16 {
        return false;
    }
    if coeff.len() < W * H || !check_rect_bounds(plane.len(), dst_off, dst_stride, W, H) {
        return false;
    }
    #[cfg(target_arch = "x86_64")]
    {
        if W == 4 && H == 4 && is_x86_feature_detected!("sse4.1") {
            // SAFETY: SSE4.1 checked at runtime; `coeff.len() >= 16` and `4x4` rect
            // in `plane` verified above.
            unsafe {
                x86::itx_4x4_sse41(plane, dst_off, dst_stride, coeff, shift, first, second);
            }
            return true;
        }
        if is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 checked at runtime; `coeff.len() >= W * H` and `W x H` rect
            // in `plane` verified above.
            unsafe {
                x86::itx_avx2::<W, H>(plane, dst_off, dst_stride, coeff, shift, first, second);
            }
            return true;
        }
    }
    let _ = (plane, dst_off, dst_stride, coeff, shift, first, second);
    false
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::Tx1d;
    use std::arch::x86_64::*;

    // ========================================================================
    // SSE4.1 4-wide i32 helpers (`__m128i`)
    // ========================================================================

    #[inline]
    #[target_feature(enable = "sse4.1")]
    fn clip4(v: __m128i) -> __m128i {
        _mm_min_epi32(
            _mm_max_epi32(v, _mm_set1_epi32(i16::MIN as i32)),
            _mm_set1_epi32(i16::MAX as i32),
        )
    }

    #[inline]
    #[target_feature(enable = "sse4.1")]
    fn mul_rshift8_4(v: __m128i, c: i32) -> __m128i {
        _mm_srai_epi32(
            _mm_add_epi32(_mm_mullo_epi32(v, _mm_set1_epi32(c)), _mm_set1_epi32(128)),
            8,
        )
    }

    #[inline]
    #[target_feature(enable = "sse4.1")]
    fn butterfly12_4(a: __m128i, ca: i32, b: __m128i, cb: i32) -> __m128i {
        _mm_srai_epi32(
            _mm_add_epi32(
                _mm_add_epi32(
                    _mm_mullo_epi32(a, _mm_set1_epi32(ca)),
                    _mm_mullo_epi32(b, _mm_set1_epi32(cb)),
                ),
                _mm_set1_epi32(2048),
            ),
            12,
        )
    }

    #[inline]
    #[target_feature(enable = "sse4.1")]
    fn dct4_x4(c: &mut [__m128i; 4]) {
        let (in0, in1, in2, in3) = (c[0], c[1], c[2], c[3]);
        let t0 = mul_rshift8_4(_mm_add_epi32(in0, in2), 181);
        let t1 = mul_rshift8_4(_mm_sub_epi32(in0, in2), 181);
        let t2 = _mm_sub_epi32(butterfly12_4(in1, 1567, in3, 4096 - 3784), in3);
        let t3 = _mm_add_epi32(butterfly12_4(in1, 3784 - 4096, in3, 1567), in1);
        c[0] = clip4(_mm_add_epi32(t0, t3));
        c[1] = clip4(_mm_add_epi32(t1, t2));
        c[2] = clip4(_mm_sub_epi32(t1, t2));
        c[3] = clip4(_mm_sub_epi32(t0, t3));
    }

    #[inline]
    #[target_feature(enable = "sse4.1")]
    fn adst4_x4(c: &mut [__m128i; 4], flip: bool) {
        let (in0, in1, in2, in3) = (c[0], c[1], c[2], c[3]);
        let k1321 = _mm_set1_epi32(1321);
        let k_m293 = _mm_set1_epi32(3803 - 4096);
        let k_m1614 = _mm_set1_epi32(2482 - 4096);
        let k_m752 = _mm_set1_epi32(3344 - 4096);
        let rnd12 = _mm_set1_epi32(2048);

        let s0 = _mm_add_epi32(
            _mm_add_epi32(_mm_mullo_epi32(in0, k1321), _mm_mullo_epi32(in2, k_m293)),
            _mm_add_epi32(_mm_mullo_epi32(in3, k_m1614), _mm_mullo_epi32(in1, k_m752)),
        );
        let o0 = _mm_add_epi32(
            _mm_srai_epi32(_mm_add_epi32(s0, rnd12), 12),
            _mm_add_epi32(_mm_add_epi32(in2, in3), in1),
        );

        let s1 = _mm_add_epi32(
            _mm_sub_epi32(_mm_mullo_epi32(in0, k_m1614), _mm_mullo_epi32(in2, k1321)),
            _mm_sub_epi32(_mm_mullo_epi32(in1, k_m752), _mm_mullo_epi32(in3, k_m293)),
        );
        let o1 = _mm_add_epi32(
            _mm_srai_epi32(_mm_add_epi32(s1, rnd12), 12),
            _mm_add_epi32(_mm_sub_epi32(in0, in3), in1),
        );

        let o2 = mul_rshift8_4(_mm_add_epi32(_mm_sub_epi32(in0, in2), in3), 209);

        let s3 = _mm_sub_epi32(
            _mm_add_epi32(_mm_mullo_epi32(in0, k_m293), _mm_mullo_epi32(in2, k_m1614)),
            _mm_add_epi32(_mm_mullo_epi32(in3, k1321), _mm_mullo_epi32(in1, k_m752)),
        );
        let o3 = _mm_add_epi32(
            _mm_srai_epi32(_mm_add_epi32(s3, rnd12), 12),
            _mm_sub_epi32(_mm_add_epi32(in0, in2), in1),
        );

        if flip {
            c[0] = o3;
            c[1] = o2;
            c[2] = o1;
            c[3] = o0;
        } else {
            c[0] = o0;
            c[1] = o1;
            c[2] = o2;
            c[3] = o3;
        }
    }

    #[inline]
    #[target_feature(enable = "sse4.1")]
    fn idtx4_x4(c: &mut [__m128i; 4]) {
        let k = _mm_set1_epi32(1697);
        let rnd = _mm_set1_epi32(2048);
        for v in c.iter_mut() {
            let x = *v;
            *v = _mm_add_epi32(
                x,
                _mm_srai_epi32(_mm_add_epi32(_mm_mullo_epi32(x, k), rnd), 12),
            );
        }
    }

    #[inline]
    #[target_feature(enable = "sse4.1")]
    fn tx4_x4(c: &mut [__m128i; 4], tp: Tx1d) {
        match tp {
            Tx1d::Dct => dct4_x4(c),
            Tx1d::Adst => adst4_x4(c, false),
            Tx1d::FlipAdst => adst4_x4(c, true),
            Tx1d::Identity => idtx4_x4(c),
        }
    }

    #[inline]
    #[target_feature(enable = "sse4.1")]
    fn transpose_4x4(c: &mut [__m128i; 4]) {
        let t0 = _mm_unpacklo_epi32(c[0], c[1]);
        let t1 = _mm_unpacklo_epi32(c[2], c[3]);
        let t2 = _mm_unpackhi_epi32(c[0], c[1]);
        let t3 = _mm_unpackhi_epi32(c[2], c[3]);
        c[0] = _mm_unpacklo_epi64(t0, t1);
        c[1] = _mm_unpackhi_epi64(t0, t1);
        c[2] = _mm_unpacklo_epi64(t2, t3);
        c[3] = _mm_unpackhi_epi64(t2, t3);
    }

    #[target_feature(enable = "sse4.1")]
    pub(super) unsafe fn itx_4x4_sse41(
        plane: &mut [u8],
        dst_off: usize,
        dst_stride: isize,
        coeff: &mut [i16],
        shift: u8,
        first: Tx1d,
        second: Tx1d,
    ) {
        let cptr = coeff.as_mut_ptr();
        let zero = _mm_setzero_si128();
        // SAFETY: caller verified `coeff.len() >= 16`.
        let mut v = unsafe {
            let v0 = _mm_cvtepi16_epi32(_mm_loadl_epi64(cptr.cast()));
            let v1 = _mm_cvtepi16_epi32(_mm_loadl_epi64(cptr.add(4).cast()));
            let v2 = _mm_cvtepi16_epi32(_mm_loadl_epi64(cptr.add(8).cast()));
            let v3 = _mm_cvtepi16_epi32(_mm_loadl_epi64(cptr.add(12).cast()));
            _mm_storeu_si128(cptr.cast(), zero);
            _mm_storeu_si128(cptr.add(8).cast(), zero);
            [v0, v1, v2, v3]
        };

        // Pass 1 (rows: 4 rows in parallel; v[x] holds column x across y=0..4).
        tx4_x4(&mut v, first);
        if shift == 0 {
            for r in &mut v {
                *r = clip4(*r);
            }
        } else {
            let rnd = _mm_set1_epi32(1 << (shift - 1));
            let sh = _mm_cvtsi32_si128(i32::from(shift));
            for r in &mut v {
                *r = clip4(_mm_sra_epi32(_mm_add_epi32(*r, rnd), sh));
            }
        }

        // Transpose: now v[y] holds row y across x=0..4.
        transpose_4x4(&mut v);

        // Pass 2 (columns: 4 columns in parallel).
        tx4_x4(&mut v, second);

        // Add `(v + 8) >> 4` to `plane` and clamp to `0..=255`.
        let rnd4 = _mm_set1_epi32(8);
        let dptr = plane.as_mut_ptr();
        let mut off = dst_off;
        for row in v {
            let delta = _mm_srai_epi32(_mm_add_epi32(row, rnd4), 4);
            // SAFETY: caller verified 4x4 rect is within `plane`.
            unsafe {
                let p = dptr.add(off);
                let cur = _mm_cvtepu8_epi32(_mm_cvtsi32_si128((p as *const i32).read_unaligned()));
                let sum = _mm_add_epi32(cur, delta);
                let packed = _mm_packus_epi16(_mm_packs_epi32(sum, zero), zero);
                (p as *mut i32).write_unaligned(_mm_cvtsi128_si32(packed));
            }
            off = off.wrapping_add_signed(dst_stride);
        }
    }

    // ========================================================================
    // AVX2 8-wide i32 1D transforms (`__m256i`)
    // ========================================================================

    #[inline]
    #[target_feature(enable = "avx2")]
    fn clip8(v: __m256i) -> __m256i {
        _mm256_min_epi32(
            _mm256_max_epi32(v, _mm256_set1_epi32(i16::MIN as i32)),
            _mm256_set1_epi32(i16::MAX as i32),
        )
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn mul_rshift8_8(v: __m256i, c: i32) -> __m256i {
        _mm256_srai_epi32(
            _mm256_add_epi32(
                _mm256_mullo_epi32(v, _mm256_set1_epi32(c)),
                _mm256_set1_epi32(128),
            ),
            8,
        )
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn b11_8(a: __m256i, ca: i32, b: __m256i, cb: i32) -> __m256i {
        _mm256_srai_epi32(
            _mm256_add_epi32(
                _mm256_add_epi32(
                    _mm256_mullo_epi32(a, _mm256_set1_epi32(ca)),
                    _mm256_mullo_epi32(b, _mm256_set1_epi32(cb)),
                ),
                _mm256_set1_epi32(1024),
            ),
            11,
        )
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn b12_8(a: __m256i, ca: i32, b: __m256i, cb: i32) -> __m256i {
        _mm256_srai_epi32(
            _mm256_add_epi32(
                _mm256_add_epi32(
                    _mm256_mullo_epi32(a, _mm256_set1_epi32(ca)),
                    _mm256_mullo_epi32(b, _mm256_set1_epi32(cb)),
                ),
                _mm256_set1_epi32(2048),
            ),
            12,
        )
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn dct4_x8(c: &mut [__m256i], stride: usize) {
        let (in0, in1, in2, in3) = (c[0], c[stride], c[2 * stride], c[3 * stride]);
        let t0 = mul_rshift8_8(_mm256_add_epi32(in0, in2), 181);
        let t1 = mul_rshift8_8(_mm256_sub_epi32(in0, in2), 181);
        let t2 = _mm256_sub_epi32(b12_8(in1, 1567, in3, 4096 - 3784), in3);
        let t3 = _mm256_add_epi32(b12_8(in1, 3784 - 4096, in3, 1567), in1);
        c[0] = clip8(_mm256_add_epi32(t0, t3));
        c[stride] = clip8(_mm256_add_epi32(t1, t2));
        c[2 * stride] = clip8(_mm256_sub_epi32(t1, t2));
        c[3 * stride] = clip8(_mm256_sub_epi32(t0, t3));
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn dct8_x8(c: &mut [__m256i], stride: usize) {
        dct4_x8(c, stride << 1);
        let in1 = c[stride];
        let in3 = c[3 * stride];
        let in5 = c[5 * stride];
        let in7 = c[7 * stride];

        let t4a = _mm256_sub_epi32(b12_8(in1, 799, in7, 4096 - 4017), in7);
        let t5a = b11_8(in5, 1703, in3, -1138);
        let t6a = b11_8(in5, 1138, in3, 1703);
        let t7a = _mm256_add_epi32(b12_8(in1, 4017 - 4096, in7, 799), in1);

        let t4 = clip8(_mm256_add_epi32(t4a, t5a));
        let t5b = clip8(_mm256_sub_epi32(t4a, t5a));
        let t7 = clip8(_mm256_add_epi32(t7a, t6a));
        let t6b = clip8(_mm256_sub_epi32(t7a, t6a));

        let t5 = mul_rshift8_8(_mm256_sub_epi32(t6b, t5b), 181);
        let t6 = mul_rshift8_8(_mm256_add_epi32(t6b, t5b), 181);

        let (t0, t1, t2, t3) = (c[0], c[2 * stride], c[4 * stride], c[6 * stride]);
        c[0] = clip8(_mm256_add_epi32(t0, t7));
        c[stride] = clip8(_mm256_add_epi32(t1, t6));
        c[2 * stride] = clip8(_mm256_add_epi32(t2, t5));
        c[3 * stride] = clip8(_mm256_add_epi32(t3, t4));
        c[4 * stride] = clip8(_mm256_sub_epi32(t3, t4));
        c[5 * stride] = clip8(_mm256_sub_epi32(t2, t5));
        c[6 * stride] = clip8(_mm256_sub_epi32(t1, t6));
        c[7 * stride] = clip8(_mm256_sub_epi32(t0, t7));
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn dct16_x8(c: &mut [__m256i]) {
        dct8_x8(c, 2);
        let (in1, in3, in5, in7) = (c[1], c[3], c[5], c[7]);
        let (in9, in11, in13, in15) = (c[9], c[11], c[13], c[15]);

        let t8a = _mm256_sub_epi32(b12_8(in1, 401, in15, 4096 - 4076), in15);
        let t9a = b11_8(in9, 1583, in7, -1299);
        let t10a = _mm256_sub_epi32(b12_8(in5, 1931, in11, 4096 - 3612), in11);
        let t11a = _mm256_add_epi32(b12_8(in13, 3920 - 4096, in3, -1189), in13);
        let t12a = _mm256_add_epi32(b12_8(in13, 1189, in3, 3920 - 4096), in3);
        let t13a = _mm256_add_epi32(b12_8(in5, 3612 - 4096, in11, 1931), in5);
        let t14a = b11_8(in9, 1299, in7, 1583);
        let t15a = _mm256_add_epi32(b12_8(in1, 4076 - 4096, in15, 401), in1);

        let t8 = clip8(_mm256_add_epi32(t8a, t9a));
        let t9 = clip8(_mm256_sub_epi32(t8a, t9a));
        let t10 = clip8(_mm256_sub_epi32(t11a, t10a));
        let t11 = clip8(_mm256_add_epi32(t11a, t10a));
        let t12 = clip8(_mm256_add_epi32(t12a, t13a));
        let t13 = clip8(_mm256_sub_epi32(t12a, t13a));
        let t14 = clip8(_mm256_sub_epi32(t15a, t14a));
        let t15 = clip8(_mm256_add_epi32(t15a, t14a));

        let t9b = _mm256_sub_epi32(b12_8(t14, 1567, t9, 4096 - 3784), t9);
        let t14b = _mm256_add_epi32(b12_8(t14, 3784 - 4096, t9, 1567), t14);
        let t10b = _mm256_sub_epi32(b12_8(t13, 4096 - 3784, t10, -1567), t13);
        let t13b = _mm256_sub_epi32(b12_8(t13, 1567, t10, 4096 - 3784), t10);

        let t8c = clip8(_mm256_add_epi32(t8, t11));
        let t9c = clip8(_mm256_add_epi32(t9b, t10b));
        let t10c = clip8(_mm256_sub_epi32(t9b, t10b));
        let t11c = clip8(_mm256_sub_epi32(t8, t11));
        let t12c = clip8(_mm256_sub_epi32(t15, t12));
        let t13c = clip8(_mm256_sub_epi32(t14b, t13b));
        let t14c = clip8(_mm256_add_epi32(t14b, t13b));
        let t15c = clip8(_mm256_add_epi32(t15, t12));

        let t10d = mul_rshift8_8(_mm256_sub_epi32(t13c, t10c), 181);
        let t13d = mul_rshift8_8(_mm256_add_epi32(t13c, t10c), 181);
        let t11d = mul_rshift8_8(_mm256_sub_epi32(t12c, t11c), 181);
        let t12d = mul_rshift8_8(_mm256_add_epi32(t12c, t11c), 181);

        let (t0, t1, t2, t3) = (c[0], c[2], c[4], c[6]);
        let (t4, t5, t6, t7) = (c[8], c[10], c[12], c[14]);
        c[0] = clip8(_mm256_add_epi32(t0, t15c));
        c[1] = clip8(_mm256_add_epi32(t1, t14c));
        c[2] = clip8(_mm256_add_epi32(t2, t13d));
        c[3] = clip8(_mm256_add_epi32(t3, t12d));
        c[4] = clip8(_mm256_add_epi32(t4, t11d));
        c[5] = clip8(_mm256_add_epi32(t5, t10d));
        c[6] = clip8(_mm256_add_epi32(t6, t9c));
        c[7] = clip8(_mm256_add_epi32(t7, t8c));
        c[8] = clip8(_mm256_sub_epi32(t7, t8c));
        c[9] = clip8(_mm256_sub_epi32(t6, t9c));
        c[10] = clip8(_mm256_sub_epi32(t5, t10d));
        c[11] = clip8(_mm256_sub_epi32(t4, t11d));
        c[12] = clip8(_mm256_sub_epi32(t3, t12d));
        c[13] = clip8(_mm256_sub_epi32(t2, t13d));
        c[14] = clip8(_mm256_sub_epi32(t1, t14c));
        c[15] = clip8(_mm256_sub_epi32(t0, t15c));
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn adst4_x8(c: &mut [__m256i], flip: bool) {
        let (in0, in1, in2, in3) = (c[0], c[1], c[2], c[3]);
        let k1321 = _mm256_set1_epi32(1321);
        let k_m293 = _mm256_set1_epi32(3803 - 4096);
        let k_m1614 = _mm256_set1_epi32(2482 - 4096);
        let k_m752 = _mm256_set1_epi32(3344 - 4096);
        let rnd12 = _mm256_set1_epi32(2048);

        let s0 = _mm256_add_epi32(
            _mm256_add_epi32(
                _mm256_mullo_epi32(in0, k1321),
                _mm256_mullo_epi32(in2, k_m293),
            ),
            _mm256_add_epi32(
                _mm256_mullo_epi32(in3, k_m1614),
                _mm256_mullo_epi32(in1, k_m752),
            ),
        );
        let o0 = _mm256_add_epi32(
            _mm256_srai_epi32(_mm256_add_epi32(s0, rnd12), 12),
            _mm256_add_epi32(_mm256_add_epi32(in2, in3), in1),
        );

        let s1 = _mm256_add_epi32(
            _mm256_sub_epi32(
                _mm256_mullo_epi32(in0, k_m1614),
                _mm256_mullo_epi32(in2, k1321),
            ),
            _mm256_sub_epi32(
                _mm256_mullo_epi32(in1, k_m752),
                _mm256_mullo_epi32(in3, k_m293),
            ),
        );
        let o1 = _mm256_add_epi32(
            _mm256_srai_epi32(_mm256_add_epi32(s1, rnd12), 12),
            _mm256_add_epi32(_mm256_sub_epi32(in0, in3), in1),
        );

        let o2 = mul_rshift8_8(_mm256_add_epi32(_mm256_sub_epi32(in0, in2), in3), 209);

        let s3 = _mm256_sub_epi32(
            _mm256_add_epi32(
                _mm256_mullo_epi32(in0, k_m293),
                _mm256_mullo_epi32(in2, k_m1614),
            ),
            _mm256_add_epi32(
                _mm256_mullo_epi32(in3, k1321),
                _mm256_mullo_epi32(in1, k_m752),
            ),
        );
        let o3 = _mm256_add_epi32(
            _mm256_srai_epi32(_mm256_add_epi32(s3, rnd12), 12),
            _mm256_sub_epi32(_mm256_add_epi32(in0, in2), in1),
        );

        if flip {
            c[0] = o3;
            c[1] = o2;
            c[2] = o1;
            c[3] = o0;
        } else {
            c[0] = o0;
            c[1] = o1;
            c[2] = o2;
            c[3] = o3;
        }
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn neg8(v: __m256i) -> __m256i {
        _mm256_sub_epi32(_mm256_setzero_si256(), v)
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn adst8_x8(c: &mut [__m256i], flip: bool) {
        let (in0, in1, in2, in3) = (c[0], c[1], c[2], c[3]);
        let (in4, in5, in6, in7) = (c[4], c[5], c[6], c[7]);

        let t0a = _mm256_add_epi32(b12_8(in7, 4076 - 4096, in0, 401), in7);
        let t1a = _mm256_sub_epi32(b12_8(in7, 401, in0, 4096 - 4076), in0);
        let t2a = _mm256_add_epi32(b12_8(in5, 3612 - 4096, in2, 1931), in5);
        let t3a = _mm256_sub_epi32(b12_8(in5, 1931, in2, 4096 - 3612), in2);
        let t4a = b11_8(in3, 1299, in4, 1583);
        let t5a = b11_8(in3, 1583, in4, -1299);
        let t6a = _mm256_add_epi32(b12_8(in1, 1189, in6, 3920 - 4096), in6);
        let t7a = _mm256_add_epi32(b12_8(in1, 3920 - 4096, in6, -1189), in1);

        let t0 = clip8(_mm256_add_epi32(t0a, t4a));
        let t1 = clip8(_mm256_add_epi32(t1a, t5a));
        let t2 = clip8(_mm256_add_epi32(t2a, t6a));
        let t3 = clip8(_mm256_add_epi32(t3a, t7a));
        let t4 = clip8(_mm256_sub_epi32(t0a, t4a));
        let t5 = clip8(_mm256_sub_epi32(t1a, t5a));
        let t6 = clip8(_mm256_sub_epi32(t2a, t6a));
        let t7 = clip8(_mm256_sub_epi32(t3a, t7a));

        let t4b = _mm256_add_epi32(b12_8(t4, 3784 - 4096, t5, 1567), t4);
        let t5b = _mm256_sub_epi32(b12_8(t4, 1567, t5, 4096 - 3784), t5);
        let t6b = _mm256_add_epi32(b12_8(t7, 3784 - 4096, t6, -1567), t7);
        let t7b = _mm256_add_epi32(b12_8(t7, 1567, t6, 3784 - 4096), t6);

        let o0 = clip8(_mm256_add_epi32(t0, t2));
        let o7 = neg8(clip8(_mm256_add_epi32(t1, t3)));
        let t2c = clip8(_mm256_sub_epi32(t0, t2));
        let t3c = clip8(_mm256_sub_epi32(t1, t3));
        let o1 = neg8(clip8(_mm256_add_epi32(t4b, t6b)));
        let o6 = clip8(_mm256_add_epi32(t5b, t7b));
        let t6c = clip8(_mm256_sub_epi32(t4b, t6b));
        let t7c = clip8(_mm256_sub_epi32(t5b, t7b));

        let o3 = neg8(mul_rshift8_8(_mm256_add_epi32(t2c, t3c), 181));
        let o4 = mul_rshift8_8(_mm256_sub_epi32(t2c, t3c), 181);
        let o2 = mul_rshift8_8(_mm256_add_epi32(t6c, t7c), 181);
        let o5 = neg8(mul_rshift8_8(_mm256_sub_epi32(t6c, t7c), 181));

        let out = [o0, o1, o2, o3, o4, o5, o6, o7];
        if flip {
            for i in 0..8 {
                c[i] = out[7 - i];
            }
        } else {
            c[..8].copy_from_slice(&out);
        }
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn adst16_x8(c: &mut [__m256i], flip: bool) {
        let (in0, in1, in2, in3) = (c[0], c[1], c[2], c[3]);
        let (in4, in5, in6, in7) = (c[4], c[5], c[6], c[7]);
        let (in8, in9, in10, in11) = (c[8], c[9], c[10], c[11]);
        let (in12, in13, in14, in15) = (c[12], c[13], c[14], c[15]);

        let t0 = _mm256_add_epi32(b12_8(in15, 4091 - 4096, in0, 201), in15);
        let t1 = _mm256_sub_epi32(b12_8(in15, 201, in0, 4096 - 4091), in0);
        let t2 = _mm256_add_epi32(b12_8(in13, 3973 - 4096, in2, 995), in13);
        let t3 = _mm256_sub_epi32(b12_8(in13, 995, in2, 4096 - 3973), in2);
        let t4 = _mm256_add_epi32(b12_8(in11, 3703 - 4096, in4, 1751), in11);
        let t5 = _mm256_sub_epi32(b12_8(in11, 1751, in4, 4096 - 3703), in4);
        let t6 = b11_8(in9, 1645, in6, 1220);
        let t7 = b11_8(in9, 1220, in6, -1645);
        let t8 = _mm256_add_epi32(b12_8(in7, 2751, in8, 3035 - 4096), in8);
        let t9 = _mm256_add_epi32(b12_8(in7, 3035 - 4096, in8, -2751), in7);
        let t10 = _mm256_add_epi32(b12_8(in5, 2106, in10, 3513 - 4096), in10);
        let t11 = _mm256_add_epi32(b12_8(in5, 3513 - 4096, in10, -2106), in5);
        let t12 = _mm256_add_epi32(b12_8(in3, 1380, in12, 3857 - 4096), in12);
        let t13 = _mm256_add_epi32(b12_8(in3, 3857 - 4096, in12, -1380), in3);
        let t14 = _mm256_add_epi32(b12_8(in1, 601, in14, 4052 - 4096), in14);
        let t15 = _mm256_add_epi32(b12_8(in1, 4052 - 4096, in14, -601), in1);

        let t0a = clip8(_mm256_add_epi32(t0, t8));
        let t1a = clip8(_mm256_add_epi32(t1, t9));
        let t2a = clip8(_mm256_add_epi32(t2, t10));
        let t3a = clip8(_mm256_add_epi32(t3, t11));
        let t4a = clip8(_mm256_add_epi32(t4, t12));
        let t5a = clip8(_mm256_add_epi32(t5, t13));
        let t6a = clip8(_mm256_add_epi32(t6, t14));
        let t7a = clip8(_mm256_add_epi32(t7, t15));
        let t8a = clip8(_mm256_sub_epi32(t0, t8));
        let t9a = clip8(_mm256_sub_epi32(t1, t9));
        let t10a = clip8(_mm256_sub_epi32(t2, t10));
        let t11a = clip8(_mm256_sub_epi32(t3, t11));
        let t12a = clip8(_mm256_sub_epi32(t4, t12));
        let t13a = clip8(_mm256_sub_epi32(t5, t13));
        let t14a = clip8(_mm256_sub_epi32(t6, t14));
        let t15a = clip8(_mm256_sub_epi32(t7, t15));

        let t8b = _mm256_add_epi32(b12_8(t8a, 4017 - 4096, t9a, 799), t8a);
        let t9b = _mm256_sub_epi32(b12_8(t8a, 799, t9a, 4096 - 4017), t9a);
        let t10b = _mm256_add_epi32(b12_8(t10a, 2276, t11a, 3406 - 4096), t11a);
        let t11b = _mm256_add_epi32(b12_8(t10a, 3406 - 4096, t11a, -2276), t10a);
        let t12b = _mm256_add_epi32(b12_8(t13a, 4017 - 4096, t12a, -799), t13a);
        let t13b = _mm256_add_epi32(b12_8(t13a, 799, t12a, 4017 - 4096), t12a);
        let t14b = _mm256_sub_epi32(b12_8(t15a, 2276, t14a, 4096 - 3406), t14a);
        let t15b = _mm256_add_epi32(b12_8(t15a, 3406 - 4096, t14a, 2276), t15a);

        let t0c = clip8(_mm256_add_epi32(t0a, t4a));
        let t1c = clip8(_mm256_add_epi32(t1a, t5a));
        let t2c = clip8(_mm256_add_epi32(t2a, t6a));
        let t3c = clip8(_mm256_add_epi32(t3a, t7a));
        let t4c = clip8(_mm256_sub_epi32(t0a, t4a));
        let t5c = clip8(_mm256_sub_epi32(t1a, t5a));
        let t6c = clip8(_mm256_sub_epi32(t2a, t6a));
        let t7c = clip8(_mm256_sub_epi32(t3a, t7a));
        let t8c = clip8(_mm256_add_epi32(t8b, t12b));
        let t9c = clip8(_mm256_add_epi32(t9b, t13b));
        let t10c = clip8(_mm256_add_epi32(t10b, t14b));
        let t11c = clip8(_mm256_add_epi32(t11b, t15b));
        let t12c = clip8(_mm256_sub_epi32(t8b, t12b));
        let t13c = clip8(_mm256_sub_epi32(t9b, t13b));
        let t14c = clip8(_mm256_sub_epi32(t10b, t14b));
        let t15c = clip8(_mm256_sub_epi32(t11b, t15b));

        let t4d = _mm256_add_epi32(b12_8(t4c, 3784 - 4096, t5c, 1567), t4c);
        let t5d = _mm256_sub_epi32(b12_8(t4c, 1567, t5c, 4096 - 3784), t5c);
        let t6d = _mm256_add_epi32(b12_8(t7c, 3784 - 4096, t6c, -1567), t7c);
        let t7d = _mm256_add_epi32(b12_8(t7c, 1567, t6c, 3784 - 4096), t6c);
        let t12d = _mm256_add_epi32(b12_8(t12c, 3784 - 4096, t13c, 1567), t12c);
        let t13d = _mm256_sub_epi32(b12_8(t12c, 1567, t13c, 4096 - 3784), t13c);
        let t14d = _mm256_add_epi32(b12_8(t15c, 3784 - 4096, t14c, -1567), t15c);
        let t15d = _mm256_add_epi32(b12_8(t15c, 1567, t14c, 3784 - 4096), t14c);

        let o0 = clip8(_mm256_add_epi32(t0c, t2c));
        let o15 = neg8(clip8(_mm256_add_epi32(t1c, t3c)));
        let t2e = clip8(_mm256_sub_epi32(t0c, t2c));
        let t3e = clip8(_mm256_sub_epi32(t1c, t3c));
        let o3 = neg8(clip8(_mm256_add_epi32(t4d, t6d)));
        let o12 = clip8(_mm256_add_epi32(t5d, t7d));
        let t6e = clip8(_mm256_sub_epi32(t4d, t6d));
        let t7e = clip8(_mm256_sub_epi32(t5d, t7d));
        let o1 = neg8(clip8(_mm256_add_epi32(t8c, t10c)));
        let o14 = clip8(_mm256_add_epi32(t9c, t11c));
        let t10e = clip8(_mm256_sub_epi32(t8c, t10c));
        let t11e = clip8(_mm256_sub_epi32(t9c, t11c));
        let o2 = clip8(_mm256_add_epi32(t12d, t14d));
        let o13 = neg8(clip8(_mm256_add_epi32(t13d, t15d)));
        let t14e = clip8(_mm256_sub_epi32(t12d, t14d));
        let t15e = clip8(_mm256_sub_epi32(t13d, t15d));

        let o7 = neg8(mul_rshift8_8(_mm256_add_epi32(t2e, t3e), 181));
        let o8 = mul_rshift8_8(_mm256_sub_epi32(t2e, t3e), 181);
        let o4 = mul_rshift8_8(_mm256_add_epi32(t6e, t7e), 181);
        let o11 = neg8(mul_rshift8_8(_mm256_sub_epi32(t6e, t7e), 181));
        let o6 = mul_rshift8_8(_mm256_add_epi32(t10e, t11e), 181);
        let o9 = neg8(mul_rshift8_8(_mm256_sub_epi32(t10e, t11e), 181));
        let o5 = neg8(mul_rshift8_8(_mm256_add_epi32(t14e, t15e), 181));
        let o10 = mul_rshift8_8(_mm256_sub_epi32(t14e, t15e), 181);

        let out = [
            o0, o1, o2, o3, o4, o5, o6, o7, o8, o9, o10, o11, o12, o13, o14, o15,
        ];
        if flip {
            for i in 0..16 {
                c[i] = out[15 - i];
            }
        } else {
            c[..16].copy_from_slice(&out);
        }
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn idtx_x8(c: &mut [__m256i], n: usize) {
        match n {
            4 => {
                let k = _mm256_set1_epi32(1697);
                let rnd = _mm256_set1_epi32(2048);
                for v in &mut c[..4] {
                    let x = *v;
                    *v = _mm256_add_epi32(
                        x,
                        _mm256_srai_epi32(_mm256_add_epi32(_mm256_mullo_epi32(x, k), rnd), 12),
                    );
                }
            }
            8 => {
                for v in &mut c[..8] {
                    *v = _mm256_slli_epi32(*v, 1);
                }
            }
            16 => {
                let k = _mm256_set1_epi32(1697);
                let rnd = _mm256_set1_epi32(1024);
                for v in &mut c[..16] {
                    let x = *v;
                    *v = _mm256_add_epi32(
                        _mm256_slli_epi32(x, 1),
                        _mm256_srai_epi32(_mm256_add_epi32(_mm256_mullo_epi32(x, k), rnd), 11),
                    );
                }
            }
            _ => unreachable!(),
        }
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn tx_x8(c: &mut [__m256i], n: usize, tp: Tx1d) {
        match (tp, n) {
            (Tx1d::Dct, 4) => dct4_x8(c, 1),
            (Tx1d::Dct, 8) => dct8_x8(c, 1),
            (Tx1d::Dct, 16) => dct16_x8(c),
            (Tx1d::Adst, 4) => adst4_x8(c, false),
            (Tx1d::Adst, 8) => adst8_x8(c, false),
            (Tx1d::Adst, 16) => adst16_x8(c, false),
            (Tx1d::FlipAdst, 4) => adst4_x8(c, true),
            (Tx1d::FlipAdst, 8) => adst8_x8(c, true),
            (Tx1d::FlipAdst, 16) => adst16_x8(c, true),
            (Tx1d::Identity, _) => idtx_x8(c, n),
            _ => unreachable!(),
        }
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn transpose_8x8(r: &mut [__m256i; 8]) {
        let t0 = _mm256_unpacklo_epi32(r[0], r[1]);
        let t1 = _mm256_unpackhi_epi32(r[0], r[1]);
        let t2 = _mm256_unpacklo_epi32(r[2], r[3]);
        let t3 = _mm256_unpackhi_epi32(r[2], r[3]);
        let t4 = _mm256_unpacklo_epi32(r[4], r[5]);
        let t5 = _mm256_unpackhi_epi32(r[4], r[5]);
        let t6 = _mm256_unpacklo_epi32(r[6], r[7]);
        let t7 = _mm256_unpackhi_epi32(r[6], r[7]);

        let s0 = _mm256_unpacklo_epi64(t0, t2);
        let s1 = _mm256_unpackhi_epi64(t0, t2);
        let s2 = _mm256_unpacklo_epi64(t1, t3);
        let s3 = _mm256_unpackhi_epi64(t1, t3);
        let s4 = _mm256_unpacklo_epi64(t4, t6);
        let s5 = _mm256_unpackhi_epi64(t4, t6);
        let s6 = _mm256_unpacklo_epi64(t5, t7);
        let s7 = _mm256_unpackhi_epi64(t5, t7);

        r[0] = _mm256_permute2x128_si256::<0x20>(s0, s4);
        r[1] = _mm256_permute2x128_si256::<0x20>(s1, s5);
        r[2] = _mm256_permute2x128_si256::<0x20>(s2, s6);
        r[3] = _mm256_permute2x128_si256::<0x20>(s3, s7);
        r[4] = _mm256_permute2x128_si256::<0x31>(s0, s4);
        r[5] = _mm256_permute2x128_si256::<0x31>(s1, s5);
        r[6] = _mm256_permute2x128_si256::<0x31>(s2, s6);
        r[7] = _mm256_permute2x128_si256::<0x31>(s3, s7);
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn add_row_8(dst: *mut u8, row: __m256i) {
        let rnd4 = _mm256_set1_epi32(8);
        let delta = _mm256_srai_epi32(_mm256_add_epi32(row, rnd4), 4);
        // SAFETY: caller verified 8 readable/writable bytes at `dst`.
        unsafe {
            let cur = _mm256_cvtepu8_epi32(_mm_loadl_epi64(dst.cast()));
            let sum = _mm256_add_epi32(cur, delta);
            let lo = _mm256_castsi256_si128(sum);
            let hi = _mm256_extracti128_si256::<1>(sum);
            let packed = _mm_packus_epi16(_mm_packs_epi32(lo, hi), _mm_setzero_si128());
            _mm_storel_epi64(dst.cast(), packed);
        }
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn add_row_4(dst: *mut u8, row: __m128i) {
        let delta = _mm_srai_epi32(_mm_add_epi32(row, _mm_set1_epi32(8)), 4);
        // SAFETY: caller verified 4 readable/writable bytes at `dst`.
        unsafe {
            let cur = _mm_cvtepu8_epi32(_mm_cvtsi32_si128((dst as *const i32).read_unaligned()));
            let sum = _mm_add_epi32(cur, delta);
            let packed = _mm_packus_epi16(
                _mm_packs_epi32(sum, _mm_setzero_si128()),
                _mm_setzero_si128(),
            );
            (dst as *mut i32).write_unaligned(_mm_cvtsi128_si32(packed));
        }
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn itx_avx2<const W: usize, const H: usize>(
        plane: &mut [u8],
        dst_off: usize,
        dst_stride: isize,
        coeff: &mut [i16],
        shift: u8,
        first: Tx1d,
        second: Tx1d,
    ) {
        let is_rect2 = W * 2 == H || H * 2 == W;
        let zero256 = _mm256_setzero_si256();
        let zero128 = _mm_setzero_si128();
        let cptr = coeff.as_mut_ptr();
        let dptr = plane.as_mut_ptr();

        // Fast specialized in-register 8x8 path (the hottest transform size).
        if W == 8 && H == 8 {
            let mut r = [zero256; 8];
            for x in 0..8 {
                // SAFETY: caller verified `coeff.len() >= 64`.
                unsafe {
                    let p = cptr.add(x * 8);
                    r[x] = _mm256_cvtepi16_epi32(_mm_loadu_si128(p.cast()));
                    _mm_storeu_si128(p.cast(), zero128);
                }
            }
            tx_x8(&mut r, 8, first);
            let rnd = _mm256_set1_epi32(1); // shift == 1 for 8x8
            for v in &mut r {
                *v = clip8(_mm256_srai_epi32(_mm256_add_epi32(*v, rnd), 1));
            }
            transpose_8x8(&mut r);
            tx_x8(&mut r, 8, second);
            let mut off = dst_off;
            for row in r {
                // SAFETY: caller verified 8x8 rect in `plane`.
                unsafe { add_row_8(dptr.add(off), row) };
                off = off.wrapping_add_signed(dst_stride);
            }
            return;
        }

        // General `W <= 16, H <= 16` path in 8-wide chunks (supports H=4,8,16 and W=4,8,16).
        // Pass 1: store shifted+clipped results in `mid[y][x]` (up to 16x16 i32).
        let mut mid = [[0i32; 16]; 16];
        let sh_v = _mm_cvtsi32_si128(i32::from(shift));
        let rnd_v = if shift == 0 {
            zero256
        } else {
            _mm256_set1_epi32(1 << (shift - 1))
        };

        let y_step = if H >= 8 { 8 } else { 4 };
        let mut y = 0;
        while y < H {
            let mut buf = [zero256; 16];
            for x in 0..W {
                // SAFETY: `x * H + y + y_step <= W * H <= coeff.len()`.
                let v = unsafe {
                    let p = cptr.add(x * H + y);
                    if y_step == 8 {
                        let raw = _mm_loadu_si128(p.cast());
                        _mm_storeu_si128(p.cast(), zero128);
                        _mm256_cvtepi16_epi32(raw)
                    } else {
                        let raw = _mm_loadl_epi64(p.cast());
                        _mm_storel_epi64(p.cast(), zero128);
                        _mm256_cvtepi16_epi32(raw)
                    }
                };
                buf[x] = if is_rect2 { mul_rshift8_8(v, 181) } else { v };
            }
            tx_x8(&mut buf[..W], W, first);
            for v in &mut buf[..W] {
                let shifted = if shift == 0 {
                    *v
                } else {
                    _mm256_sra_epi32(_mm256_add_epi32(*v, rnd_v), sh_v)
                };
                *v = clip8(shifted);
            }
            // Transpose 8x8 (or 4x8) blocks from `buf[x]` (each holding y..y+y_step) into `mid[y..][x..]`.
            let mut x = 0;
            while x < W {
                if x + 8 <= W {
                    let mut blk = [
                        buf[x],
                        buf[x + 1],
                        buf[x + 2],
                        buf[x + 3],
                        buf[x + 4],
                        buf[x + 5],
                        buf[x + 6],
                        buf[x + 7],
                    ];
                    transpose_8x8(&mut blk);
                    for dy in 0..y_step {
                        // SAFETY: `x + 8 <= 16` and `y + dy < 16`.
                        unsafe {
                            _mm256_storeu_si256(mid[y + dy].as_mut_ptr().add(x).cast(), blk[dy]);
                        }
                    }
                    x += 8;
                } else {
                    // Remaining 4 columns (`W == 4`).
                    let mut blk = [
                        buf[x],
                        buf[x + 1],
                        buf[x + 2],
                        buf[x + 3],
                        zero256,
                        zero256,
                        zero256,
                        zero256,
                    ];
                    transpose_8x8(&mut blk);
                    for dy in 0..y_step {
                        // SAFETY: `x + 4 <= 16` and `y + dy < 16`.
                        unsafe {
                            _mm_storeu_si128(
                                mid[y + dy].as_mut_ptr().add(x).cast(),
                                _mm256_castsi256_si128(blk[dy]),
                            );
                        }
                    }
                    x += 4;
                }
            }
            y += y_step;
        }

        // Pass 2: columns in chunks of 8 (or 4 when W == 4).
        let mut x = 0;
        while x < W {
            let mut col = [zero256; 16];
            if x + 8 <= W {
                for yy in 0..H {
                    // SAFETY: `x + 8 <= 16` and `yy < 16`.
                    col[yy] = unsafe { _mm256_loadu_si256(mid[yy].as_ptr().add(x).cast()) };
                }
                tx_x8(&mut col[..H], H, second);
                let mut off = dst_off + x;
                for yy in 0..H {
                    // SAFETY: caller verified `W x H` rect in `plane` and `x + 8 <= W`.
                    unsafe { add_row_8(dptr.add(off), col[yy]) };
                    off = off.wrapping_add_signed(dst_stride);
                }
                x += 8;
            } else {
                for yy in 0..H {
                    // SAFETY: `x + 4 <= 16` and `yy < 16`.
                    let lo = unsafe { _mm_loadu_si128(mid[yy].as_ptr().add(x).cast()) };
                    col[yy] = _mm256_castsi128_si256(lo);
                }
                tx_x8(&mut col[..H], H, second);
                let mut off = dst_off + x;
                for yy in 0..H {
                    // SAFETY: caller verified `W x H` rect in `plane` and `x + 4 <= W`.
                    unsafe { add_row_4(dptr.add(off), _mm256_castsi256_si128(col[yy])) };
                    off = off.wrapping_add_signed(dst_stride);
                }
                x += 4;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::itx_1d::*;
    use std::num::NonZeroUsize;

    fn scalar_1d(tp: Tx1d, n: usize, c: &mut [i32], stride: usize) {
        let s = NonZeroUsize::new(stride).unwrap();
        let (min, max) = (i16::MIN as i32, i16::MAX as i32);
        match (tp, n) {
            (Tx1d::Dct, 4) => rav1d_inv_dct4_1d_c(c, s, min, max),
            (Tx1d::Dct, 8) => rav1d_inv_dct8_1d_c(c, s, min, max),
            (Tx1d::Dct, 16) => rav1d_inv_dct16_1d_c(c, s, min, max),
            (Tx1d::Adst, 4) => rav1d_inv_adst4_1d_c(c, s, min, max),
            (Tx1d::Adst, 8) => rav1d_inv_adst8_1d_c(c, s, min, max),
            (Tx1d::Adst, 16) => rav1d_inv_adst16_1d_c(c, s, min, max),
            (Tx1d::FlipAdst, 4) => rav1d_inv_flipadst4_1d_c(c, s, min, max),
            (Tx1d::FlipAdst, 8) => rav1d_inv_flipadst8_1d_c(c, s, min, max),
            (Tx1d::FlipAdst, 16) => rav1d_inv_flipadst16_1d_c(c, s, min, max),
            (Tx1d::Identity, 4) => rav1d_inv_identity4_1d_c(c, s, min, max),
            (Tx1d::Identity, 8) => rav1d_inv_identity8_1d_c(c, s, min, max),
            (Tx1d::Identity, 16) => rav1d_inv_identity16_1d_c(c, s, min, max),
            _ => unreachable!(),
        }
    }

    fn scalar_2d<const W: usize, const H: usize>(
        plane: &mut [u8],
        stride: usize,
        coeff: &mut [i16],
        shift: u8,
        first: Tx1d,
        second: Tx1d,
    ) {
        let is_rect2 = W * 2 == H || H * 2 == W;
        let rnd = (1i32 << shift) >> 1;
        let mut tmp = vec![0i32; W * H];
        for y in 0..H {
            let row = &mut tmp[y * W..(y + 1) * W];
            for x in 0..W {
                let v = i32::from(coeff[y + x * H]);
                row[x] = if is_rect2 { (v * 181 + 128) >> 8 } else { v };
            }
            scalar_1d(first, W, row, 1);
        }
        coeff.fill(0);
        for v in &mut tmp {
            *v = ((*v + rnd) >> shift).clamp(i16::MIN as i32, i16::MAX as i32);
        }
        for x in 0..W {
            scalar_1d(second, H, &mut tmp[x..], W);
        }
        for y in 0..H {
            for x in 0..W {
                let p = &mut plane[y * stride + x];
                *p = (i32::from(*p) + ((tmp[y * W + x] + 8) >> 4)).clamp(0, 255) as u8;
            }
        }
    }

    fn check_size<const W: usize, const H: usize>(shift: u8) {
        let mut seed = ((W as u64) << 32) ^ (H as u64) ^ 0x55aa_1234_9876_fedcu64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 32) as u32
        };
        let tps = [Tx1d::Dct, Tx1d::Adst, Tx1d::FlipAdst, Tx1d::Identity];
        let stride = 32usize;
        for &first in &tps {
            for &second in &tps {
                for case in 0..4 {
                    let mut c_a = vec![0i16; W * H];
                    for v in &mut c_a {
                        *v = match case {
                            0 => ((next() % 256) as i32 - 128) as i16,
                            1 => ((next() % 4096) as i32 - 2048) as i16,
                            2 => {
                                if next() % 4 == 0 {
                                    ((next() % 16384) as i32 - 8192) as i16
                                } else {
                                    0
                                }
                            }
                            _ => (next() as i16) >> 1,
                        };
                    }
                    let mut c_b = c_a.clone();
                    let mut p_a: Vec<u8> = (0..stride * H).map(|_| (next() & 0xff) as u8).collect();
                    let mut p_b = p_a.clone();
                    let ran = inv_txfm_add_8bit::<W, H>(
                        &mut p_a,
                        0,
                        stride as isize,
                        &mut c_a,
                        shift,
                        first,
                        second,
                    );
                    if !ran {
                        // Not on this processor.
                        return;
                    }
                    scalar_2d::<W, H>(&mut p_b, stride, &mut c_b, shift, first, second);
                    assert_eq!(
                        p_a, p_b,
                        "itx pixel mismatch {W}x{H} {first:?}/{second:?} case {case}"
                    );
                    assert_eq!(c_a, c_b, "itx coeff zeroing mismatch {W}x{H}");
                }
            }
        }
    }

    #[test]
    fn itx_simd_matches_scalar() {
        check_size::<4, 4>(0);
        check_size::<4, 8>(0);
        check_size::<8, 4>(0);
        check_size::<4, 16>(1);
        check_size::<16, 4>(1);
        check_size::<8, 8>(1);
        check_size::<8, 16>(1);
        check_size::<16, 8>(1);
        check_size::<16, 16>(2);
    }
}
