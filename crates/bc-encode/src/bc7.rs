//! BC7 mode 6 for gradients, mode 5 for independent colour and opacity.
use super::{
    Block, Pixel,
    fit::{self, Nearest},
};

const FOUR: [i32; 4] = [0, 21, 43, 64];
const SIXTEEN: [i32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

struct Line {
    ends: [Pixel; 2],
    indices: u128,
    error: u32,
}

fn line<const N: usize>(
    pixels: &Block,
    weights: [i32; N],
    quantize: impl Fn(Pixel) -> Pixel,
    nearest: Nearest,
) -> Line {
    let mut ends = fit::extremes(pixels).map(&quantize);
    let mut best = Line {
        ends,
        indices: 0,
        error: u32::MAX,
    };
    let bits = N.ilog2();
    for _ in 0..3 {
        let [a, b] = ends;
        let palette = weights.map(|w| {
            std::array::from_fn(|c| {
                ((i32::from(a[c]) * (64 - w) + i32::from(b[c]) * w + 32) >> 6) as u8
            })
        });
        let scores = nearest(pixels, &palette);
        let error = scores.iter().map(|s| s >> 4).sum();
        if error >= best.error {
            break;
        }
        // The first index has one fewer bit. Reverse the line if needed.
        let reverse = scores[0] & 15 >= N as u32 / 2;
        let mut indices = 0u128;
        for score in scores.iter().rev() {
            let i = score & 15;
            indices = indices << bits | u128::from(if reverse { N as u32 - 1 - i } else { i });
        }
        best = Line {
            ends: if reverse { [b, a] } else { ends },
            indices: indices & ((1 << (bits - 1)) - 1) | (indices >> bits) << (bits - 1),
            error,
        };
        if error == 0 {
            break;
        }
        let Some(next) = fit::solve(pixels, scores.map(|s| weights[(s & 15) as usize]), 64) else {
            break;
        };
        let next = next.map(&quantize);
        if next == ends {
            break;
        }
        ends = next;
    }
    best
}

fn colors(ends: [Pixel; 2]) -> u128 {
    let mut bits = 0;
    for c in (0..3).rev() {
        for p in ends.iter().rev() {
            bits = bits << 7 | u128::from(p[c] >> 1);
        }
    }
    bits
}

pub(super) fn encode(block: &Block, nearest: Nearest) -> [u8; 16] {
    let opaque = block.iter().all(|p| p[3] == 255);
    let shared = line(
        block,
        SIXTEEN,
        |p| {
            // Each endpoint gets one low bit shared by all four channels.
            let low = u8::from(opaque || p.iter().filter(|&&c| c & 1 != 0).count() >= 2);
            p.map(|v| v & !1 | low)
        },
        nearest,
    );
    let [a, b] = shared.ends.map(|p| u128::from(p[3]));
    let mut bits = 1 << 6
        | colors(shared.ends) << 7
        | (a >> 1) << 49
        | (b >> 1) << 56
        | (a & 1) << 63
        | (b & 1) << 64
        | shared.indices << 65;
    if !opaque && shared.error > 0 {
        let rgb = line(
            &block.map(|[r, g, b, _]| [r, g, b, 0]),
            FOUR,
            |p| p.map(|v| v & !1 | v >> 7),
            nearest,
        );
        let alpha = line(&block.map(|p| [0, 0, 0, p[3]]), FOUR, |p| p, nearest);
        if rgb.error + alpha.error < shared.error {
            let [a, b] = alpha.ends.map(|p| u128::from(p[3]));
            bits = 1 << 5
                | colors(rgb.ends) << 8
                | a << 50
                | b << 58
                | rgb.indices << 66
                | alpha.indices << 97;
        }
    }
    bits.to_le_bytes()
}
