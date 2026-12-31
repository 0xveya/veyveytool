//! Fit a line through a block, then alternate between assigning palette
//! entries and solving for the best endpoints with those assignments.
use super::{Block, Pixel};

pub(super) type Nearest = fn(&Block, &[Pixel]) -> [u32; 16];

pub(super) fn kernel() -> Nearest {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        // SAFETY: this function pointer is only returned on AVX2 CPUs.
        return |pixels, colors| unsafe { avx2(pixels, colors) };
    }
    scalar
}

// The low four bits break ties by palette order and carry the selected index.
fn scalar(block: &Block, palette: &[Pixel]) -> [u32; 16] {
    block.map(|p| {
        let mut best = u32::MAX;
        for (i, q) in palette.iter().enumerate() {
            let error: u32 = p
                .iter()
                .zip(q)
                .map(|(x, y)| u32::from(x.abs_diff(*y)).pow(2))
                .sum();
            best = best.min(error * 16 + i as u32);
        }
        best
    })
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn avx2(block: &Block, palette: &[Pixel]) -> [u32; 16] {
    use std::arch::x86_64::*;
    // Split each pair of channels into the two halves of a 32-bit lane.
    let split = |v| {
        (
            _mm256_and_si256(v, _mm256_set1_epi32(0x00ff00ff)),
            _mm256_srli_epi16::<8>(v),
        )
    };
    // SAFETY: 16 RGBA pixels occupy exactly two vectors. Neither type has padding.
    let pixels = unsafe { std::mem::transmute::<Block, [__m256i; 2]>(*block) }.map(split);
    let mut best = [_mm256_set1_epi32(i32::MAX); 2];
    for (i, &color) in palette.iter().enumerate() {
        let (rb, ga) = split(_mm256_set1_epi32(i32::from_le_bytes(color)));
        for (value, (x, y)) in best.iter_mut().zip(pixels) {
            let a = _mm256_sub_epi16(x, rb);
            let b = _mm256_sub_epi16(y, ga);
            let error = _mm256_add_epi32(_mm256_madd_epi16(a, a), _mm256_madd_epi16(b, b));
            *value = _mm256_min_epi32(
                *value,
                _mm256_add_epi32(_mm256_slli_epi32::<4>(error), _mm256_set1_epi32(i as i32)),
            );
        }
    }
    // SAFETY: the two vectors contain 16 consecutive 32-bit scores.
    unsafe { std::mem::transmute::<[__m256i; 2], [u32; 16]>(best) }
}

/// Start at opposite extremes of the pixels in `mask`. The two sweeps approximate
/// the longest axis without forming a covariance matrix.
pub(super) fn extremes(block: &Block, mask: u16) -> [Pixel; 2] {
    let far = |a: Pixel| {
        let mut max = 0;
        let mut end = a;
        for (i, &p) in block.iter().enumerate() {
            if mask >> i & 1 == 0 {
                continue;
            }
            let d: u32 = p
                .into_iter()
                .zip(a)
                .map(|(x, y)| u32::from(x.abs_diff(y)).pow(2))
                .sum();
            if d > max {
                max = d;
                end = p;
            }
        }
        end
    };
    let a = far(block[mask.trailing_zeros() as usize & 15]);
    [a, far(a)]
}

/// Least squares with integer interpolation weights. A zero determinant
/// means every pixel chose the same point on the line.
pub(super) fn solve(block: &Block, weights: [i32; 16], scale: i32) -> Option<[Pixel; 2]> {
    let (mut aa, mut ab, mut bb) = (0, 0, 0);
    let (mut ax, mut bx) = ([0; 4], [0; 4]);
    for (p, b) in block.iter().zip(weights) {
        if b < 0 {
            continue;
        }
        let a = scale - b;
        aa += a * a;
        ab += a * b;
        bb += b * b;
        for c in 0..4 {
            ax[c] += a * i32::from(p[c]);
            bx[c] += b * i32::from(p[c]);
        }
    }
    let det = aa * bb - ab * ab;
    if det == 0 {
        return None;
    }
    let factor = scale as f32 / det as f32;
    let end = |x: [i32; 4], y: [i32; 4], k: i32| {
        std::array::from_fn(|c| {
            ((x[c] as f32 * k as f32 - y[c] as f32 * ab as f32) * factor).round() as u8
        })
    };
    Some([end(ax, bx, bb), end(bx, ax, aa)])
}

#[cfg(all(test, target_arch = "x86_64"))]
#[test]
fn simd_and_scalar_write_the_same_blocks() {
    use super::{bc7, legacy};
    for seed in 0u32..64 {
        let block = std::array::from_fn(|i| {
            (seed * 16 + i as u32)
                .wrapping_mul(1234567891)
                .to_le_bytes()
        });
        for cutout in [false, true] {
            assert_eq!(
                legacy::color(&block, cutout, scalar),
                legacy::color(&block, cutout, kernel())
            );
        }
        for channel in [0, 1, 3] {
            assert_eq!(
                legacy::channel(&block, channel, scalar),
                legacy::channel(&block, channel, kernel())
            );
        }
        assert_eq!(bc7::encode(&block, scalar), bc7::encode(&block, kernel()));
    }
}
