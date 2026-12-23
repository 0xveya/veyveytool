use super::*;

fn assert_unit(decoded: &[Vec4], tolerance: f32) {
    for (i, q) in decoded.iter().enumerate() {
        let length = q.length();
        assert!(
            (length - 1.0).abs() < tolerance,
            "{i}: {q:?} has length {length}"
        );
    }
}

/// The three stored components are the smallest, so the fourth is rebuilt from
/// the unit length, at the index and with the sign the spare bits give.
#[test]
fn threecomp40_rebuilds_the_dropped_component() {
    let mut raw = Vec::new();
    for shift in 0..4u64 {
        for negative in 0..2u64 {
            let (c0, c1, c2) = (2047 + 1000, 2047 - 500, 2047);
            let word = c0 | (c1 << 12) | (c2 << 24) | (shift << 36) | (negative << 38);
            raw.extend_from_slice(&word.to_le_bytes()[..5]);
        }
    }
    let mut out = vec![Vec4::ZERO; 8];
    decode_threecomp40(&raw, &mut out);
    assert_unit(&out, 1e-5);
    for (i, q) in out.iter().enumerate() {
        let (shift, negative) = (i / 2, i % 2 == 1);
        assert!(q[shift].abs() > 0.9, "{i}: {q:?}");
        assert_eq!(q[shift] < 0.0, negative, "{i}: {q:?}");
        let mut rest = q.to_array().to_vec();
        rest.remove(shift);
        assert!((rest[0] - 0.345_436).abs() < 1e-5, "{i}: {q:?}");
        assert!((rest[1] + 0.172_718).abs() < 1e-5, "{i}: {q:?}");
        assert_eq!(rest[2], 0.0);
    }
}

#[test]
fn threecomp48_rebuilds_the_dropped_component() {
    let mut raw = Vec::new();
    for shift in 0..4u16 {
        for negative in 0..2u16 {
            let x = (0x3FFF + 8000) | ((shift & 1) << 15);
            let y = (0x3FFF - 4000) | ((shift >> 1) << 15);
            let z = 0x3FFF | (negative << 15);
            for word in [x, y, z] {
                raw.extend_from_slice(&u16::to_le_bytes(word));
            }
        }
    }
    let mut out = vec![Vec4::ZERO; 8];
    decode_threecomp48(&raw, &mut out);
    assert_unit(&out, 1e-5);
    for (i, q) in out.iter().enumerate() {
        let (shift, negative) = (i / 2, i % 2 == 1);
        assert!(q[shift].abs() > 0.9, "{i}: {q:?}");
        assert_eq!(q[shift] < 0.0, negative, "{i}: {q:?}");
        let mut rest = q.to_array().to_vec();
        rest.remove(shift);
        assert!((rest[0] - 0.345_288).abs() < 1e-5, "{i}: {q:?}");
        assert!((rest[1] + 0.172_644).abs() < 1e-5, "{i}: {q:?}");
        assert_eq!(rest[2], 0.0);
    }
}

#[test]
fn polar32_decodes_unit_quaternions_with_their_signs() {
    // A zero word is the identity.
    let mut raw = Vec::new();
    let mut words = vec![0u32];
    let mut seed = 0x1234_5678u32;
    for _ in 0..64 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        words.push(seed);
    }
    for word in &words {
        raw.extend_from_slice(&word.to_le_bytes());
    }
    let mut out = vec![Vec4::ZERO; words.len()];
    decode_polar32(&raw, &mut out);
    assert_eq!(out[0], Vec4::W);
    assert_unit(&out, 1e-4);
    for (word, q) in words.iter().zip(&out).skip(1) {
        let one = decode_polar32_one(*word);
        assert!(q.abs_diff_eq(one, 1e-6), "{word:#x}: {q:?} vs {one:?}");
        assert_eq!(q.w <= 0.0, word >> 31 == 1, "{word:#x}: {q:?}");
    }
}

/// `span` finds the last knot at or below the frame, inside the valid range.
#[test]
fn span_finds_the_knot_interval() {
    let mut long_knots = vec![0u8; 3];
    long_knots.extend((0..50u8).map(|i| i * 4));
    long_knots.extend([200; 3]);
    let cases: [(&[u8], usize, usize); 3] = [
        (&[0, 0, 0, 1, 2, 3, 4, 4, 4], 2, 6),
        (&[0, 0, 0, 5, 5, 10, 10, 10], 2, 5),
        (&long_knots, 2, long_knots.len() - 3),
    ];
    for (knots, degree, n) in cases {
        for step in 0..=410 {
            let frame = step as f32 * 0.5;
            let expected = (degree..n)
                .rev()
                .find(|&i| knots[i] as f32 <= frame)
                .unwrap_or(degree);
            assert_eq!(span(degree, frame, n, knots), expected, "frame {frame}");
        }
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
