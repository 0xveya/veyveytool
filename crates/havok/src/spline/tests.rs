use super::*;

fn assert_vec4_close(a: &[Vec4], b: &[Vec4], eps: f32) {
    assert_eq!(a.len(), b.len());
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        assert!(
            (*x - *y).abs().max_element() <= eps,
            "mismatch at {i}: {x:?} vs {y:?}"
        );
    }
}

#[test]
fn threecomp40_simd_matches_scalar() {
    let mut raw = Vec::new();
    for i in 0..37u64 {
        let c0 = (i * 113) & 0xFFF;
        let c1 = (i * 257 + 500) & 0xFFF;
        let c2 = (i * 521 + 1000) & 0xFFF;
        let shift = i & 3;
        let neg = (i >> 2) & 1;
        let word = c0 | (c1 << 12) | (c2 << 24) | (shift << 36) | (neg << 38);
        raw.extend_from_slice(&word.to_le_bytes()[..5]);
    }
    let mut scalar = vec![Vec4::ZERO; 37];
    let mut simd = vec![Vec4::ZERO; 37];
    decode_threecomp40_scalar(&raw, &mut scalar);
    decode_threecomp40_slice(&raw, &mut simd);
    assert_vec4_close(&scalar, &simd, 1e-6);
}

#[test]
fn threecomp48_simd_matches_scalar() {
    let mut raw = Vec::new();
    for i in 0..37u32 {
        let shift = i & 3;
        let neg = (i >> 2) & 1;
        let x = (((i * 997) & 0x7FFF) | ((shift & 1) << 15)) as u16;
        let y = (((i * 1543 + 700) & 0x7FFF) | (((shift >> 1) & 1) << 15)) as u16;
        let z = (((i * 2221 + 1300) & 0x7FFF) | (neg << 15)) as u16;
        raw.extend_from_slice(&x.to_le_bytes());
        raw.extend_from_slice(&y.to_le_bytes());
        raw.extend_from_slice(&z.to_le_bytes());
    }
    let mut scalar = vec![Vec4::ZERO; 37];
    let mut simd = vec![Vec4::ZERO; 37];
    decode_threecomp48_scalar(&raw, &mut scalar);
    decode_threecomp48_slice(&raw, &mut simd);
    assert_vec4_close(&scalar, &simd, 1e-6);
}

#[test]
fn polar32_simd_matches_scalar() {
    let mut raw = Vec::new();
    let mut seed = 0x1234_5678u32;
    let samples = [0u32, 1, 2, 0x3FFFF, 0xF000_0000, 0xFFFF_FFFF];
    for s in samples {
        raw.extend_from_slice(&s.to_le_bytes());
    }
    for _ in 0..64 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        raw.extend_from_slice(&seed.to_le_bytes());
    }
    let n = raw.len() / 4;
    let mut scalar = vec![Vec4::ZERO; n];
    let mut simd = vec![Vec4::ZERO; n];
    decode_polar32_scalar(&raw, &mut scalar);
    decode_polar32_slice(&raw, &mut simd);
    assert_vec4_close(&scalar, &simd, 1e-6);
}

#[test]
fn span_simd_matches_binary_search() {
    let cases: &[(&[u8], usize, usize)] = &[
        (&[0, 0, 0, 1, 2, 3, 4, 4, 4], 2, 6),
        (&[0, 0, 0, 5, 5, 10, 10, 10], 2, 5),
        (
            &[
                0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
                20, 20, 20,
            ],
            3,
            23,
        ),
    ];
    for &(knots, deg, n) in cases {
        for step in 0..=45 {
            let frame = step as f32 * 0.5;
            assert_eq!(
                span(deg, frame, n, knots),
                span_binary(deg, frame, n, knots),
                "frame={frame} deg={deg} n={n}"
            );
        }
    }
    // Longer table exercising AVX2 (32+ bytes) + SSE2 + scalar tail.
    let mut long_knots = vec![0u8; 3];
    for i in 0..50u8 {
        long_knots.push(i * 4);
    }
    long_knots.extend_from_slice(&[200, 200, 200]);
    let n = long_knots.len() - 3;
    for step in 0..=410 {
        let frame = step as f32 * 0.5;
        assert_eq!(
            span(2, frame, n, &long_knots),
            span_binary(2, frame, n, &long_knots),
            "long frame={frame}"
        );
    }
}

#[test]
fn basis_partition_of_unity() {
    let knots = [0u8, 0, 0, 0, 10, 20, 30, 30, 30, 30];
    for deg in 1..=3 {
        for f in [0.0f32, 3.5, 10.0, 17.25, 29.9, 30.0] {
            let s = span(deg, f, 6, &knots);
            let b = basis(s, deg, f, &knots);
            let sum: f32 = b[..=deg].iter().sum();
            assert!((sum - 1.0).abs() < 1e-5, "deg={deg} f={f} sum={sum}");
        }
    }
}
