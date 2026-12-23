//! `POLAR32` rotations, eight or four at a time: 7x and 4x as fast as one at a
//! time, mostly from computing sines and cosines together. Each function
//! returns how many rotations it decoded; the caller does the rest.
use glam::Vec4;
use std::arch::x86_64::*;

/// Eight vectors from their components.
#[inline]
#[target_feature(enable = "avx2")]
fn store_transposed(dst: &mut [Vec4; 8], x: __m256, y: __m256, z: __m256, w: __m256) {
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
    let out = dst.as_mut_ptr().cast::<f32>();
    // SAFETY: `dst` is 32 floats, written eight at a time.
    unsafe {
        _mm256_storeu_ps(out, q01);
        _mm256_storeu_ps(out.add(8), q23);
        _mm256_storeu_ps(out.add(16), q45);
        _mm256_storeu_ps(out.add(24), q67);
    }
}

/// High-accuracy `sin` and `cos` on `[0, pi/2]` (< 1e-7 max error).
#[inline]
#[target_feature(enable = "avx2")]
fn sincos_avx2(x: __m256) -> (__m256, __m256) {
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
fn sincos_sse2(x: __m128) -> (__m128, __m128) {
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
pub(super) fn decode_avx2(raw: &[u8], dst: &mut [Vec4]) -> usize {
    const PI: f32 = std::f32::consts::PI;
    let r_mask = _mm256_set1_epi32(0x3FF);
    let pt_mask = _mm256_set1_epi32(0x3FFFF);
    let sign_mask = _mm256_set1_epi32(i32::MIN);
    let r_frac = _mm256_set1_ps(1.0 / 1023.0);
    let phi_frac = _mm256_set1_ps((PI / 2.0) / 511.0);
    let pi_4 = _mm256_set1_ps(PI / 4.0);
    let one = _mm256_set1_ps(1.0);
    let zero = _mm256_setzero_ps();

    let mut done = 0;
    for (block, dst) in raw.as_chunks::<32>().0.iter().zip(dst.as_chunks_mut().0) {
        // SAFETY: `block` is 32 readable bytes.
        let c = unsafe { _mm256_loadu_si256(block.as_ptr().cast()) };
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

        let (sin_phi, cos_phi) = sincos_avx2(phi);
        let (sin_theta, cos_theta) = sincos_avx2(theta);
        let sin_phi_mag = _mm256_mul_ps(sin_phi, mag);

        let sx = _mm256_castsi256_ps(_mm256_and_si256(_mm256_slli_epi32::<3>(c), sign_mask));
        let sy = _mm256_castsi256_ps(_mm256_and_si256(_mm256_slli_epi32::<2>(c), sign_mask));
        let sz = _mm256_castsi256_ps(_mm256_and_si256(_mm256_slli_epi32::<1>(c), sign_mask));
        let sw = _mm256_castsi256_ps(_mm256_and_si256(c, sign_mask));

        let x = _mm256_xor_ps(_mm256_mul_ps(sin_phi_mag, cos_theta), sx);
        let y = _mm256_xor_ps(_mm256_mul_ps(sin_phi_mag, sin_theta), sy);
        let z = _mm256_xor_ps(_mm256_mul_ps(cos_phi, mag), sz);
        let w = _mm256_xor_ps(rr, sw);

        store_transposed(dst, x, y, z, w);
        done += dst.len();
    }
    done
}

#[target_feature(enable = "sse2")]
pub(super) fn decode_sse2(raw: &[u8], dst: &mut [Vec4]) -> usize {
    const PI: f32 = std::f32::consts::PI;
    let r_mask = _mm_set1_epi32(0x3FF);
    let pt_mask = _mm_set1_epi32(0x3FFFF);
    let sign_mask = _mm_set1_epi32(i32::MIN);
    let r_frac = _mm_set1_ps(1.0 / 1023.0);
    let phi_frac = _mm_set1_ps((PI / 2.0) / 511.0);
    let pi_4 = _mm_set1_ps(PI / 4.0);
    let one = _mm_set1_ps(1.0);
    let zero = _mm_setzero_ps();

    let mut done = 0;
    for (block, dst) in raw
        .as_chunks::<16>()
        .0
        .iter()
        .zip(dst.as_chunks_mut::<4>().0)
    {
        // SAFETY: `block` is 16 readable bytes.
        let c = unsafe { _mm_loadu_si128(block.as_ptr().cast()) };
        let r_i = _mm_and_si128(_mm_srli_epi32::<18>(c), r_mask);
        let r0 = _mm_mul_ps(_mm_cvtepi32_ps(r_i), r_frac);
        let rr = _mm_sub_ps(one, _mm_mul_ps(r0, r0));
        let mag = _mm_sqrt_ps(_mm_max_ps(_mm_sub_ps(one, _mm_mul_ps(rr, rr)), zero));

        let pt = _mm_cvtepi32_ps(_mm_and_si128(c, pt_mask));
        // Non-negative sqrt truncated to integer via cvttps_epi32 equals floor.
        let phi_raw = _mm_cvtepi32_ps(_mm_cvttps_epi32(_mm_sqrt_ps(pt)));
        let gt_zero = _mm_cmpgt_ps(phi_raw, zero);
        let denom = _mm_or_ps(_mm_andnot_ps(gt_zero, one), _mm_and_ps(gt_zero, phi_raw));
        let theta = _mm_and_ps(
            gt_zero,
            _mm_div_ps(
                _mm_mul_ps(pi_4, _mm_sub_ps(pt, _mm_mul_ps(phi_raw, phi_raw))),
                denom,
            ),
        );
        let phi = _mm_mul_ps(phi_raw, phi_frac);

        let (sin_phi, cos_phi) = sincos_sse2(phi);
        let (sin_theta, cos_theta) = sincos_sse2(theta);
        let sin_phi_mag = _mm_mul_ps(sin_phi, mag);

        let sx = _mm_castsi128_ps(_mm_and_si128(_mm_slli_epi32::<3>(c), sign_mask));
        let sy = _mm_castsi128_ps(_mm_and_si128(_mm_slli_epi32::<2>(c), sign_mask));
        let sz = _mm_castsi128_ps(_mm_and_si128(_mm_slli_epi32::<1>(c), sign_mask));
        let sw = _mm_castsi128_ps(_mm_and_si128(c, sign_mask));

        let x = _mm_xor_ps(_mm_mul_ps(sin_phi_mag, cos_theta), sx);
        let y = _mm_xor_ps(_mm_mul_ps(sin_phi_mag, sin_theta), sy);
        let z = _mm_xor_ps(_mm_mul_ps(cos_phi, mag), sz);
        let w = _mm_xor_ps(rr, sw);

        let (lo, hi) = (_mm_unpacklo_ps(x, y), _mm_unpackhi_ps(x, y));
        let (lo2, hi2) = (_mm_unpacklo_ps(z, w), _mm_unpackhi_ps(z, w));
        *dst = [
            _mm_movelh_ps(lo, lo2),
            _mm_movehl_ps(lo2, lo),
            _mm_movelh_ps(hi, hi2),
            _mm_movehl_ps(hi2, hi),
        ]
        .map(Vec4::from);
        done += dst.len();
    }
    done
}
