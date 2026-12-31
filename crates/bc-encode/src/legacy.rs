//! BC1's RGB565 line and the separate channels used by BC2 through BC5.
use super::{
    Block, Pixel,
    fit::{self, Nearest},
};

fn pack([r, g, b, _]: Pixel) -> u16 {
    let q = |v, max| (u16::from(v) * max + 127) / 255;
    q(r, 31) << 11 | q(g, 63) << 5 | q(b, 31)
}

fn unpack(v: u16) -> Pixel {
    let r = (v >> 11) as u8;
    let g = ((v >> 5) & 63) as u8;
    let b = (v & 31) as u8;
    [r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2, 0]
}

pub(super) fn color(block: &Block, cutout: bool, nearest: Nearest) -> [u8; 8] {
    let clear = block.map(|p| cutout && p[3] < 128);
    let Some(first) = clear.iter().position(|&x| !x) else {
        return [0, 0, 0, 0, 255, 255, 255, 255];
    };
    let rgb: Block = std::array::from_fn(|i| {
        let [r, g, b, _] = block[if clear[i] { first } else { i }];
        [r, g, b, 0]
    });
    let three = clear.contains(&true);
    let mut ends = fit::extremes(&rgb, !0).map(pack);
    let mut best = (u32::MAX, 0u64);
    for _ in 0..4 {
        if (ends[0] > ends[1]) == three {
            ends.swap(0, 1);
        }
        let [a, b] = ends.map(unpack);
        let mix = |m: u16, n: u16| {
            std::array::from_fn(|i| ((u16::from(a[i]) * m + u16::from(b[i]) * n) / (m + n)) as u8)
        };
        let scores = if three {
            nearest(&rgb, &[a, b, mix(1, 1)])
        } else {
            nearest(&rgb, &[a, b, mix(2, 1), mix(1, 2)])
        };
        let mut bits = u64::from(ends[0]) | u64::from(ends[1]) << 16;
        let mut error = 0;
        let mut weights = [-1; 16];
        for i in 0..16 {
            let index = if clear[i] {
                3
            } else {
                error += scores[i] >> 4;
                let k = (scores[i] & 3) as usize;
                weights[i] = if three {
                    [0, 2, 1, 0][k]
                } else {
                    [0, 3, 1, 2][k]
                };
                k
            };
            bits |= (index as u64) << (32 + 2 * i);
        }
        if error >= best.0 {
            break;
        }
        best = (error, bits);
        if error == 0 {
            break;
        }
        let Some(next) = fit::solve(&rgb, weights, if three { 2 } else { 3 }) else {
            break;
        };
        let next = next.map(pack);
        if next == ends {
            break;
        }
        ends = next;
    }
    best.1.to_le_bytes()
}

pub(super) fn explicit_alpha(block: &Block) -> [u8; 8] {
    let nibble = |i: usize| ((u16::from(block[i][3]) + 8) / 17) as u8;
    std::array::from_fn(|i| nibble(2 * i) | nibble(2 * i + 1) << 4)
}

pub(super) fn channel(block: &Block, c: usize, nearest: Nearest) -> [u8; 8] {
    let values = block.map(|p| p[c]);
    let min = *values.iter().min().unwrap();
    let max = *values.iter().max().unwrap();
    if min == max {
        return [min, min, 0, 0, 0, 0, 0, 0];
    }
    let pixels = values.map(|v| [v, 0, 0, 0]);
    let mut best = (u32::MAX, 0u64);
    // Eight interpolated values, or six with black and white for free.
    for six in [false, true] {
        let scale = if six { 5 } else { 7 };
        let mut ends = if six {
            let mut range = [255, 0];
            for v in values {
                if v != 0 && v != 255 {
                    range = [range[0].min(v), range[1].max(v)];
                }
            }
            if range[0] > range[1] {
                break;
            }
            range
        } else {
            [max, min]
        };
        for _ in 0..3 {
            let [a, b] = ends.map(i32::from);
            let mut palette = [[0; 4]; 8];
            palette[0][0] = ends[0];
            palette[1][0] = ends[1];
            palette[7][0] = 255;
            for k in 1..scale {
                palette[k as usize + 1][0] = ((a * (scale - k) + b * k) / scale) as u8;
            }
            let scores = nearest(&pixels, &palette);
            let mut bits = (a | b << 8) as u64;
            let mut error = 0;
            let mut weights = [0; 16];
            for (i, score) in scores.into_iter().enumerate() {
                error += score >> 4;
                let index = score & 7;
                bits |= u64::from(index) << (16 + 3 * i);
                weights[i] = match index {
                    0 => 0,
                    1 => scale,
                    6 | 7 if six => -1,
                    _ => index as i32 - 1,
                };
            }
            if error == 0 {
                return bits.to_le_bytes();
            }
            if error < best.0 {
                best = (error, bits);
            }
            let Some(next) = fit::solve(&pixels, weights, scale) else {
                break;
            };
            let next = next.map(|p| p[0]);
            if next == ends || (next[0] <= next[1]) != six {
                break;
            }
            ends = next;
        }
    }
    best.1.to_le_bytes()
}
