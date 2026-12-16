use glam::Vec4;
use std::arch::x86_64::*;

#[inline]
#[target_feature(enable = "avx2")]
unsafe fn store_8_vec4_avx2(dst: *mut Vec4, x: __m256, y: __m256, z: __m256, w: __m256) {
    let t0 = _mm256_unpacklo_ps(x, y);
    let t1 = _mm256_unpackhi_ps(x, y);
    let t2 = _mm256_unpacklo_ps(z, w);
    let t3 = _mm256_unpackhi_ps(z, w);
    let q04 = _mm256_shuffle_ps::<0x44>(t0, t2);
    let q15 = _mm256_shuffle_ps::<0xEE>(t0, t2);
    let q26 = _mm256_shuffle_ps::<0x44>(t1, t3);
    let q37 = _mm256_shuffle_ps::<0xEE>(t1, t3);
    let q01 = _mm256_permute2f128_ps::<0x20>(q04, q15);
    let q23 = _mm256_permute2f128_ps::<0x20>(q26, q37);
    let q45 = _mm256_permute2f128_ps::<0x31>(q04, q15);
    let q67 = _mm256_permute2f128_ps::<0x31>(q26, q37);
    let out = dst as *mut f32;
    unsafe {
        _mm256_storeu_ps(out, q01);
        _mm256_storeu_ps(out.add(8), q23);
        _mm256_storeu_ps(out.add(16), q45);
        _mm256_storeu_ps(out.add(24), q67);
    }
}

#[inline]
#[target_feature(enable = "sse2")]
unsafe fn store_4_vec4_sse2(dst: *mut Vec4, x: __m128, y: __m128, z: __m128, w: __m128) {
    let t0 = _mm_unpacklo_ps(x, y);
    let t1 = _mm_unpackhi_ps(x, y);
    let t2 = _mm_unpacklo_ps(z, w);
    let t3 = _mm_unpackhi_ps(z, w);
    let q0 = _mm_movelh_ps(t0, t2);
    let q1 = _mm_movehl_ps(t2, t0);
    let q2 = _mm_movelh_ps(t1, t3);
    let q3 = _mm_movehl_ps(t3, t1);
    let out = dst as *mut f32;
    unsafe {
        _mm_storeu_ps(out, q0);
        _mm_storeu_ps(out.add(4), q1);
        _mm_storeu_ps(out.add(8), q2);
        _mm_storeu_ps(out.add(12), q3);
    }
}

#[inline]
#[target_feature(enable = "avx2")]
unsafe fn expand_8_avx2(
    c0: __m256,
    c1: __m256,
    c2: __m256,
    shift: __m256i,
    neg_bits: __m256i,
    dst: *mut Vec4,
) {
    let one = _mm256_set1_ps(1.0);
    let zero = _mm256_setzero_ps();
    let w2 = _mm256_sub_ps(
        _mm256_sub_ps(
            _mm256_sub_ps(one, _mm256_mul_ps(c0, c0)),
            _mm256_mul_ps(c1, c1),
        ),
        _mm256_mul_ps(c2, c2),
    );
    let m = _mm256_xor_ps(
        _mm256_sqrt_ps(_mm256_max_ps(w2, zero)),
        _mm256_castsi256_ps(neg_bits),
    );

    let eq0 = _mm256_castsi256_ps(_mm256_cmpeq_epi32(shift, _mm256_setzero_si256()));
    let eq1 = _mm256_castsi256_ps(_mm256_cmpeq_epi32(shift, _mm256_set1_epi32(1)));
    let eq2 = _mm256_castsi256_ps(_mm256_cmpeq_epi32(shift, _mm256_set1_epi32(2)));
    let eq3 = _mm256_castsi256_ps(_mm256_cmpeq_epi32(shift, _mm256_set1_epi32(3)));

    let x = _mm256_blendv_ps(c0, m, eq0);
    let y = _mm256_blendv_ps(_mm256_blendv_ps(c1, c0, eq0), m, eq1);
    let z = _mm256_blendv_ps(_mm256_blendv_ps(c1, c2, eq3), m, eq2);
    let w = _mm256_blendv_ps(c2, m, eq3);
    unsafe { store_8_vec4_avx2(dst, x, y, z, w) };
}

#[inline]
#[target_feature(enable = "sse2")]
unsafe fn blend_sse2(a: __m128, b: __m128, mask: __m128) -> __m128 {
    _mm_or_ps(_mm_and_ps(mask, b), _mm_andnot_ps(mask, a))
}

#[inline]
#[target_feature(enable = "sse2")]
unsafe fn expand_4_sse2(
    c0: __m128,
    c1: __m128,
    c2: __m128,
    shift: __m128i,
    neg_bits: __m128i,
    dst: *mut Vec4,
) {
    let one = _mm_set1_ps(1.0);
    let zero = _mm_setzero_ps();
    let w2 = _mm_sub_ps(
        _mm_sub_ps(_mm_sub_ps(one, _mm_mul_ps(c0, c0)), _mm_mul_ps(c1, c1)),
        _mm_mul_ps(c2, c2),
    );
    let m = _mm_xor_ps(
        _mm_sqrt_ps(_mm_max_ps(w2, zero)),
        _mm_castsi128_ps(neg_bits),
    );

    let eq0 = _mm_castsi128_ps(_mm_cmpeq_epi32(shift, _mm_setzero_si128()));
    let eq1 = _mm_castsi128_ps(_mm_cmpeq_epi32(shift, _mm_set1_epi32(1)));
    let eq2 = _mm_castsi128_ps(_mm_cmpeq_epi32(shift, _mm_set1_epi32(2)));
    let eq3 = _mm_castsi128_ps(_mm_cmpeq_epi32(shift, _mm_set1_epi32(3)));

    let x = unsafe { blend_sse2(c0, m, eq0) };
    let y = unsafe { blend_sse2(blend_sse2(c1, c0, eq0), m, eq1) };
    let z = unsafe { blend_sse2(blend_sse2(c1, c2, eq3), m, eq2) };
    let w = unsafe { blend_sse2(c2, m, eq3) };
    unsafe { store_4_vec4_sse2(dst, x, y, z, w) };
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn decode_threecomp40_avx2(raw: &[u8], dst: &mut [Vec4]) {
    let half = _mm256_set1_epi32(2047);
    let frac = _mm256_set1_ps(0.000_345_436_f32);
    let n = dst.len();
    let mut i = 0usize;
    while i + 8 <= n {
        let mut a0 = [0i32; 8];
        let mut a1 = [0i32; 8];
        let mut a2 = [0i32; 8];
        let mut sh = [0i32; 8];
        let mut ng = [0i32; 8];
        for k in 0..8 {
            let off = (i + k) * 5;
            let lo = u32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]]);
            let hi = raw[off + 4] as u32;
            a0[k] = (lo & 0xFFF) as i32;
            a1[k] = ((lo >> 12) & 0xFFF) as i32;
            a2[k] = (((lo >> 24) | (hi << 8)) & 0xFFF) as i32;
            sh[k] = ((hi >> 4) & 3) as i32;
            ng[k] = (((hi >> 6) & 1) << 31) as i32;
        }
        let c0 = _mm256_mul_ps(
            _mm256_cvtepi32_ps(_mm256_sub_epi32(
                unsafe { _mm256_loadu_si256(a0.as_ptr() as *const __m256i) },
                half,
            )),
            frac,
        );
        let c1 = _mm256_mul_ps(
            _mm256_cvtepi32_ps(_mm256_sub_epi32(
                unsafe { _mm256_loadu_si256(a1.as_ptr() as *const __m256i) },
                half,
            )),
            frac,
        );
        let c2 = _mm256_mul_ps(
            _mm256_cvtepi32_ps(_mm256_sub_epi32(
                unsafe { _mm256_loadu_si256(a2.as_ptr() as *const __m256i) },
                half,
            )),
            frac,
        );
        let shift = unsafe { _mm256_loadu_si256(sh.as_ptr() as *const __m256i) };
        let neg = unsafe { _mm256_loadu_si256(ng.as_ptr() as *const __m256i) };
        unsafe { expand_8_avx2(c0, c1, c2, shift, neg, dst.as_mut_ptr().add(i)) };
        i += 8;
    }
    if i < n {
        unsafe { decode_threecomp40_sse2(&raw[i * 5..], &mut dst[i..]) };
    }
}

#[target_feature(enable = "sse2")]
pub(super) unsafe fn decode_threecomp40_sse2(raw: &[u8], dst: &mut [Vec4]) {
    let half = _mm_set1_epi32(2047);
    let frac = _mm_set1_ps(0.000_345_436_f32);
    let n = dst.len();
    let mut i = 0usize;
    while i + 4 <= n {
        let mut a0 = [0i32; 4];
        let mut a1 = [0i32; 4];
        let mut a2 = [0i32; 4];
        let mut sh = [0i32; 4];
        let mut ng = [0i32; 4];
        for k in 0..4 {
            let off = (i + k) * 5;
            let lo = u32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]]);
            let hi = raw[off + 4] as u32;
            a0[k] = (lo & 0xFFF) as i32;
            a1[k] = ((lo >> 12) & 0xFFF) as i32;
            a2[k] = (((lo >> 24) | (hi << 8)) & 0xFFF) as i32;
            sh[k] = ((hi >> 4) & 3) as i32;
            ng[k] = (((hi >> 6) & 1) << 31) as i32;
        }
        let c0 = _mm_mul_ps(
            _mm_cvtepi32_ps(_mm_sub_epi32(
                unsafe { _mm_loadu_si128(a0.as_ptr() as *const __m128i) },
                half,
            )),
            frac,
        );
        let c1 = _mm_mul_ps(
            _mm_cvtepi32_ps(_mm_sub_epi32(
                unsafe { _mm_loadu_si128(a1.as_ptr() as *const __m128i) },
                half,
            )),
            frac,
        );
        let c2 = _mm_mul_ps(
            _mm_cvtepi32_ps(_mm_sub_epi32(
                unsafe { _mm_loadu_si128(a2.as_ptr() as *const __m128i) },
                half,
            )),
            frac,
        );
        let shift = unsafe { _mm_loadu_si128(sh.as_ptr() as *const __m128i) };
        let neg = unsafe { _mm_loadu_si128(ng.as_ptr() as *const __m128i) };
        unsafe { expand_4_sse2(c0, c1, c2, shift, neg, dst.as_mut_ptr().add(i)) };
        i += 4;
    }
    super::decode_threecomp40_scalar(&raw[i * 5..], &mut dst[i..]);
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn decode_threecomp48_avx2(raw: &[u8], dst: &mut [Vec4]) {
    let half = _mm256_set1_epi32(0x3FFF);
    let frac = _mm256_set1_ps(0.000_043_161_f32);
    let n = dst.len();
    let mut i = 0usize;
    while i + 8 <= n {
        let mut a0 = [0i32; 8];
        let mut a1 = [0i32; 8];
        let mut a2 = [0i32; 8];
        let mut sh = [0i32; 8];
        let mut ng = [0i32; 8];
        for k in 0..8 {
            let off = (i + k) * 6;
            let x = u16::from_le_bytes([raw[off], raw[off + 1]]) as u32;
            let y = u16::from_le_bytes([raw[off + 2], raw[off + 3]]) as u32;
            let z = u16::from_le_bytes([raw[off + 4], raw[off + 5]]) as u32;
            a0[k] = (x & 0x7FFF) as i32;
            a1[k] = (y & 0x7FFF) as i32;
            a2[k] = (z & 0x7FFF) as i32;
            sh[k] = (((y >> 14) & 2) | (x >> 15)) as i32;
            ng[k] = ((z >> 15) << 31) as i32;
        }
        let c0 = _mm256_mul_ps(
            _mm256_cvtepi32_ps(_mm256_sub_epi32(
                unsafe { _mm256_loadu_si256(a0.as_ptr() as *const __m256i) },
                half,
            )),
            frac,
        );
        let c1 = _mm256_mul_ps(
            _mm256_cvtepi32_ps(_mm256_sub_epi32(
                unsafe { _mm256_loadu_si256(a1.as_ptr() as *const __m256i) },
                half,
            )),
            frac,
        );
        let c2 = _mm256_mul_ps(
            _mm256_cvtepi32_ps(_mm256_sub_epi32(
                unsafe { _mm256_loadu_si256(a2.as_ptr() as *const __m256i) },
                half,
            )),
            frac,
        );
        let shift = unsafe { _mm256_loadu_si256(sh.as_ptr() as *const __m256i) };
        let neg = unsafe { _mm256_loadu_si256(ng.as_ptr() as *const __m256i) };
        unsafe { expand_8_avx2(c0, c1, c2, shift, neg, dst.as_mut_ptr().add(i)) };
        i += 8;
    }
    if i < n {
        unsafe { decode_threecomp48_sse2(&raw[i * 6..], &mut dst[i..]) };
    }
}

#[target_feature(enable = "sse2")]
pub(super) unsafe fn decode_threecomp48_sse2(raw: &[u8], dst: &mut [Vec4]) {
    let half = _mm_set1_epi32(0x3FFF);
    let frac = _mm_set1_ps(0.000_043_161_f32);
    let n = dst.len();
    let mut i = 0usize;
    while i + 4 <= n {
        let mut a0 = [0i32; 4];
        let mut a1 = [0i32; 4];
        let mut a2 = [0i32; 4];
        let mut sh = [0i32; 4];
        let mut ng = [0i32; 4];
        for k in 0..4 {
            let off = (i + k) * 6;
            let x = u16::from_le_bytes([raw[off], raw[off + 1]]) as u32;
            let y = u16::from_le_bytes([raw[off + 2], raw[off + 3]]) as u32;
            let z = u16::from_le_bytes([raw[off + 4], raw[off + 5]]) as u32;
            a0[k] = (x & 0x7FFF) as i32;
            a1[k] = (y & 0x7FFF) as i32;
            a2[k] = (z & 0x7FFF) as i32;
            sh[k] = (((y >> 14) & 2) | (x >> 15)) as i32;
            ng[k] = ((z >> 15) << 31) as i32;
        }
        let c0 = _mm_mul_ps(
            _mm_cvtepi32_ps(_mm_sub_epi32(
                unsafe { _mm_loadu_si128(a0.as_ptr() as *const __m128i) },
                half,
            )),
            frac,
        );
        let c1 = _mm_mul_ps(
            _mm_cvtepi32_ps(_mm_sub_epi32(
                unsafe { _mm_loadu_si128(a1.as_ptr() as *const __m128i) },
                half,
            )),
            frac,
        );
        let c2 = _mm_mul_ps(
            _mm_cvtepi32_ps(_mm_sub_epi32(
                unsafe { _mm_loadu_si128(a2.as_ptr() as *const __m128i) },
                half,
            )),
            frac,
        );
        let shift = unsafe { _mm_loadu_si128(sh.as_ptr() as *const __m128i) };
        let neg = unsafe { _mm_loadu_si128(ng.as_ptr() as *const __m128i) };
        unsafe { expand_4_sse2(c0, c1, c2, shift, neg, dst.as_mut_ptr().add(i)) };
        i += 4;
    }
    super::decode_threecomp48_scalar(&raw[i * 6..], &mut dst[i..]);
}

/// High-accuracy `sin` and `cos` on `[0, pi/2]` (< 1e-7 max error).
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn sincos_q1_avx2(x: __m256) -> (__m256, __m256) {
    let x2 = _mm256_mul_ps(x, x);
    // sin(x) = x * (1 + x^2*(-1/6 + x^2*(1/120 + x^2*(-1/5040 + x^2*(1/362880 - x^2/39916800)))))
    let mut s = _mm256_set1_ps(-1.0 / 39_916_800.0);
    s = _mm256_add_ps(_mm256_mul_ps(s, x2), _mm256_set1_ps(1.0 / 362_880.0));
    s = _mm256_add_ps(_mm256_mul_ps(s, x2), _mm256_set1_ps(-1.0 / 5_040.0));
    s = _mm256_add_ps(_mm256_mul_ps(s, x2), _mm256_set1_ps(1.0 / 120.0));
    s = _mm256_add_ps(_mm256_mul_ps(s, x2), _mm256_set1_ps(-1.0 / 6.0));
    s = _mm256_mul_ps(x, _mm256_add_ps(_mm256_mul_ps(s, x2), _mm256_set1_ps(1.0)));

    // cos(x) = 1 + x^2*(-1/2 + x^2*(1/24 + x^2*(-1/720 + x^2*(1/40320 + x^2*(-1/3628800 + x^2/479001600)))))
    let mut c = _mm256_set1_ps(1.0 / 479_001_600.0);
    c = _mm256_add_ps(_mm256_mul_ps(c, x2), _mm256_set1_ps(-1.0 / 3_628_800.0));
    c = _mm256_add_ps(_mm256_mul_ps(c, x2), _mm256_set1_ps(1.0 / 40_320.0));
    c = _mm256_add_ps(_mm256_mul_ps(c, x2), _mm256_set1_ps(-1.0 / 720.0));
    c = _mm256_add_ps(_mm256_mul_ps(c, x2), _mm256_set1_ps(1.0 / 24.0));
    c = _mm256_add_ps(_mm256_mul_ps(c, x2), _mm256_set1_ps(-0.5));
    c = _mm256_add_ps(_mm256_mul_ps(c, x2), _mm256_set1_ps(1.0));
    (s, c)
}

#[inline]
#[target_feature(enable = "sse2")]
unsafe fn sincos_q1_sse2(x: __m128) -> (__m128, __m128) {
    let x2 = _mm_mul_ps(x, x);
    let mut s = _mm_set1_ps(-1.0 / 39_916_800.0);
    s = _mm_add_ps(_mm_mul_ps(s, x2), _mm_set1_ps(1.0 / 362_880.0));
    s = _mm_add_ps(_mm_mul_ps(s, x2), _mm_set1_ps(-1.0 / 5_040.0));
    s = _mm_add_ps(_mm_mul_ps(s, x2), _mm_set1_ps(1.0 / 120.0));
    s = _mm_add_ps(_mm_mul_ps(s, x2), _mm_set1_ps(-1.0 / 6.0));
    s = _mm_mul_ps(x, _mm_add_ps(_mm_mul_ps(s, x2), _mm_set1_ps(1.0)));

    let mut c = _mm_set1_ps(1.0 / 479_001_600.0);
    c = _mm_add_ps(_mm_mul_ps(c, x2), _mm_set1_ps(-1.0 / 3_628_800.0));
    c = _mm_add_ps(_mm_mul_ps(c, x2), _mm_set1_ps(1.0 / 40_320.0));
    c = _mm_add_ps(_mm_mul_ps(c, x2), _mm_set1_ps(-1.0 / 720.0));
    c = _mm_add_ps(_mm_mul_ps(c, x2), _mm_set1_ps(1.0 / 24.0));
    c = _mm_add_ps(_mm_mul_ps(c, x2), _mm_set1_ps(-0.5));
    c = _mm_add_ps(_mm_mul_ps(c, x2), _mm_set1_ps(1.0));
    (s, c)
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn decode_polar32_avx2(raw: &[u8], dst: &mut [Vec4]) {
    const PI: f32 = std::f32::consts::PI;
    let r_mask = _mm256_set1_epi32(0x3FF);
    let pt_mask = _mm256_set1_epi32(0x3FFFF);
    let sign_mask = _mm256_set1_epi32(i32::MIN);
    let r_frac = _mm256_set1_ps(1.0 / 1023.0);
    let phi_frac = _mm256_set1_ps((PI / 2.0) / 511.0);
    let pi_4 = _mm256_set1_ps(PI / 4.0);
    let one = _mm256_set1_ps(1.0);
    let zero = _mm256_setzero_ps();

    let n = dst.len();
    let mut i = 0usize;
    while i + 8 <= n {
        let c = unsafe { _mm256_loadu_si256(raw.as_ptr().add(i * 4) as *const __m256i) };
        let r_i = _mm256_and_si256(_mm256_srli_epi32::<18>(c), r_mask);
        let r0 = _mm256_mul_ps(_mm256_cvtepi32_ps(r_i), r_frac);
        let rr = _mm256_sub_ps(one, _mm256_mul_ps(r0, r0));
        let mag = _mm256_sqrt_ps(_mm256_max_ps(
            _mm256_sub_ps(one, _mm256_mul_ps(rr, rr)),
            zero,
        ));

        let pt = _mm256_cvtepi32_ps(_mm256_and_si256(c, pt_mask));
        let phi_raw = _mm256_floor_ps(_mm256_sqrt_ps(pt));
        let gt_zero = _mm256_cmp_ps::<_CMP_GT_OQ>(phi_raw, zero);
        let denom = _mm256_blendv_ps(one, phi_raw, gt_zero);
        let theta = _mm256_and_ps(
            gt_zero,
            _mm256_div_ps(
                _mm256_mul_ps(pi_4, _mm256_sub_ps(pt, _mm256_mul_ps(phi_raw, phi_raw))),
                denom,
            ),
        );
        let phi = _mm256_mul_ps(phi_raw, phi_frac);

        let (sin_phi, cos_phi) = unsafe { sincos_q1_avx2(phi) };
        let (sin_theta, cos_theta) = unsafe { sincos_q1_avx2(theta) };
        let sin_phi_mag = _mm256_mul_ps(sin_phi, mag);

        let sx = _mm256_castsi256_ps(_mm256_and_si256(_mm256_slli_epi32::<3>(c), sign_mask));
        let sy = _mm256_castsi256_ps(_mm256_and_si256(_mm256_slli_epi32::<2>(c), sign_mask));
        let sz = _mm256_castsi256_ps(_mm256_and_si256(_mm256_slli_epi32::<1>(c), sign_mask));
        let sw = _mm256_castsi256_ps(_mm256_and_si256(c, sign_mask));

        let x = _mm256_xor_ps(_mm256_mul_ps(sin_phi_mag, cos_theta), sx);
        let y = _mm256_xor_ps(_mm256_mul_ps(sin_phi_mag, sin_theta), sy);
        let z = _mm256_xor_ps(_mm256_mul_ps(cos_phi, mag), sz);
        let w = _mm256_xor_ps(rr, sw);

        unsafe { store_8_vec4_avx2(dst.as_mut_ptr().add(i), x, y, z, w) };
        i += 8;
    }
    if i < n {
        unsafe { decode_polar32_sse2(&raw[i * 4..], &mut dst[i..]) };
    }
}

#[target_feature(enable = "sse2")]
pub(super) unsafe fn decode_polar32_sse2(raw: &[u8], dst: &mut [Vec4]) {
    const PI: f32 = std::f32::consts::PI;
    let r_mask = _mm_set1_epi32(0x3FF);
    let pt_mask = _mm_set1_epi32(0x3FFFF);
    let sign_mask = _mm_set1_epi32(i32::MIN);
    let r_frac = _mm_set1_ps(1.0 / 1023.0);
    let phi_frac = _mm_set1_ps((PI / 2.0) / 511.0);
    let pi_4 = _mm_set1_ps(PI / 4.0);
    let one = _mm_set1_ps(1.0);
    let zero = _mm_setzero_ps();

    let n = dst.len();
    let mut i = 0usize;
    while i + 4 <= n {
        let c = unsafe { _mm_loadu_si128(raw.as_ptr().add(i * 4) as *const __m128i) };
        let r_i = _mm_and_si128(_mm_srli_epi32::<18>(c), r_mask);
        let r0 = _mm_mul_ps(_mm_cvtepi32_ps(r_i), r_frac);
        let rr = _mm_sub_ps(one, _mm_mul_ps(r0, r0));
        let mag = _mm_sqrt_ps(_mm_max_ps(_mm_sub_ps(one, _mm_mul_ps(rr, rr)), zero));

        let pt = _mm_cvtepi32_ps(_mm_and_si128(c, pt_mask));
        // Non-negative sqrt truncated to integer via cvttps_epi32 equals floor.
        let phi_raw = _mm_cvtepi32_ps(_mm_cvttps_epi32(_mm_sqrt_ps(pt)));
        let gt_zero = _mm_cmpgt_ps(phi_raw, zero);
        let denom = unsafe { blend_sse2(one, phi_raw, gt_zero) };
        let theta = _mm_and_ps(
            gt_zero,
            _mm_div_ps(
                _mm_mul_ps(pi_4, _mm_sub_ps(pt, _mm_mul_ps(phi_raw, phi_raw))),
                denom,
            ),
        );
        let phi = _mm_mul_ps(phi_raw, phi_frac);

        let (sin_phi, cos_phi) = unsafe { sincos_q1_sse2(phi) };
        let (sin_theta, cos_theta) = unsafe { sincos_q1_sse2(theta) };
        let sin_phi_mag = _mm_mul_ps(sin_phi, mag);

        let sx = _mm_castsi128_ps(_mm_and_si128(_mm_slli_epi32::<3>(c), sign_mask));
        let sy = _mm_castsi128_ps(_mm_and_si128(_mm_slli_epi32::<2>(c), sign_mask));
        let sz = _mm_castsi128_ps(_mm_and_si128(_mm_slli_epi32::<1>(c), sign_mask));
        let sw = _mm_castsi128_ps(_mm_and_si128(c, sign_mask));

        let x = _mm_xor_ps(_mm_mul_ps(sin_phi_mag, cos_theta), sx);
        let y = _mm_xor_ps(_mm_mul_ps(sin_phi_mag, sin_theta), sy);
        let z = _mm_xor_ps(_mm_mul_ps(cos_phi, mag), sz);
        let w = _mm_xor_ps(rr, sw);

        unsafe { store_4_vec4_sse2(dst.as_mut_ptr().add(i), x, y, z, w) };
        i += 4;
    }
    super::decode_polar32_scalar(&raw[i * 4..], &mut dst[i..]);
}

/// Branchless SIMD count of bytes `<= target` in `slice`.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn count_le_u8_avx2(slice: &[u8], target: u8) -> usize {
    let t = _mm256_set1_epi8(target as i8);
    let ptr = slice.as_ptr();
    let len = slice.len();
    let mut i = 0usize;
    let mut count = 0usize;
    while i + 32 <= len {
        let v = unsafe { _mm256_loadu_si256(ptr.add(i) as *const __m256i) };
        let le = _mm256_cmpeq_epi8(_mm256_max_epu8(v, t), t);
        count += (_mm256_movemask_epi8(le) as u32).count_ones() as usize;
        i += 32;
    }
    count + unsafe { count_le_u8_sse2(&slice[i..], target) }
}

#[target_feature(enable = "sse2")]
pub(super) unsafe fn count_le_u8_sse2(slice: &[u8], target: u8) -> usize {
    let t = _mm_set1_epi8(target as i8);
    let ptr = slice.as_ptr();
    let len = slice.len();
    let mut i = 0usize;
    let mut count = 0usize;
    while i + 16 <= len {
        let v = unsafe { _mm_loadu_si128(ptr.add(i) as *const __m128i) };
        let le = _mm_cmpeq_epi8(_mm_max_epu8(v, t), t);
        count += (_mm_movemask_epi8(le) as u32).count_ones() as usize;
        i += 16;
    }
    while i < len {
        count += usize::from(slice[i] <= target);
        i += 1;
    }
    count
}

/// SIMD 3-axis u8 -> Vec4 dequantization: `lo + scale * byte`.
#[target_feature(enable = "sse2")]
pub(super) unsafe fn decode_vec3_u8_sse2(
    raw: &[u8],
    lo: [f32; 3],
    scale: [f32; 3],
    dst: &mut [Vec4],
) {
    let vlo = _mm_set_ps(0.0, lo[2], lo[1], lo[0]);
    let vsc = _mm_set_ps(0.0, scale[2], scale[1], scale[0]);
    let n = dst.len();
    let mut i = 0usize;
    while i < n {
        let off = i * 3;
        let vi = _mm_set_epi32(0, raw[off + 2] as i32, raw[off + 1] as i32, raw[off] as i32);
        let vf = _mm_add_ps(vlo, _mm_mul_ps(vsc, _mm_cvtepi32_ps(vi)));
        unsafe { _mm_storeu_ps(dst.as_mut_ptr().add(i) as *mut f32, vf) };
        i += 1;
    }
}

/// SIMD 3-axis u16 -> Vec4 dequantization: `lo + scale * u16`.
#[target_feature(enable = "sse2")]
pub(super) unsafe fn decode_vec3_u16_sse2(
    raw: &[u8],
    lo: [f32; 3],
    scale: [f32; 3],
    dst: &mut [Vec4],
) {
    let vlo = _mm_set_ps(0.0, lo[2], lo[1], lo[0]);
    let vsc = _mm_set_ps(0.0, scale[2], scale[1], scale[0]);
    let n = dst.len();
    let mut i = 0usize;
    while i < n {
        let off = i * 6;
        let x = u16::from_le_bytes([raw[off], raw[off + 1]]) as i32;
        let y = u16::from_le_bytes([raw[off + 2], raw[off + 3]]) as i32;
        let z = u16::from_le_bytes([raw[off + 4], raw[off + 5]]) as i32;
        let vi = _mm_set_epi32(0, z, y, x);
        let vf = _mm_add_ps(vlo, _mm_mul_ps(vsc, _mm_cvtepi32_ps(vi)));
        unsafe { _mm_storeu_ps(dst.as_mut_ptr().add(i) as *mut f32, vf) };
        i += 1;
    }
}
