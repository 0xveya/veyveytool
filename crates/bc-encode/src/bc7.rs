//! BC7: mode 6 for gradients, 4 and 5 for one channel that goes its own way,
//! and 1, 3 and 7 for blocks with two kinds of pixels.
use super::{
    Block, Pixel,
    fit::{self, Nearest},
};

const FOUR: &[i32] = &[0, 21, 43, 64];
const EIGHT: &[i32] = &[0, 9, 18, 27, 37, 46, 55, 64];
const SIXTEEN: &[i32] = &[0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

/// Good enough to stop: less than a quarter of a step per channel.
const FINE: u32 = 16;

/// How many ways to split a block are tried in full.
const SPLITS: usize = 4;

pub(super) fn encode(block: &Block, nearest: Nearest) -> [u8; 16] {
    let opaque = block.iter().all(|p| p[3] == 255);
    let mut best = whole(block, opaque, nearest);
    let mut error = best.0;
    let mut keep = |next: (u32, Bits)| {
        if next.0 < best.0 {
            best = next;
        }
        best.0
    };
    // Alpha of an opaque block needs no palette of its own.
    for rotation in u32::from(opaque)..4 {
        if error <= FINE {
            break;
        }
        for mode in [Apart::Five, Apart::Four, Apart::FourSwapped] {
            error = keep(apart(block, rotation, mode, nearest));
        }
    }
    if error > FINE {
        let ways: &[Split] = if opaque { &[ONE, THREE] } else { &[SEVEN] };
        for (score, partition) in splits(block, !opaque) {
            // Not even a perfect line would do.
            if score >= error as f32 {
                break;
            }
            for how in ways {
                error = keep(split(block, partition, how, nearest));
            }
        }
    }
    best.1.0.to_le_bytes()
}

/// A block written from its lowest bit up, and where the next one goes.
#[derive(Clone, Copy)]
struct Bits(u128, u32);

impl Bits {
    fn put(&mut self, value: impl Into<u128>, count: u32) {
        self.0 |= value.into() << self.1;
        self.1 += count;
    }

    /// The first index of each subset lacks its upper bit, which is 0.
    fn indices(&mut self, indices: &[u8; 16], bits: u32, second: usize) {
        for (i, &index) in indices.iter().enumerate() {
            self.put(index, bits - u32::from(i == 0 || i == second));
        }
    }
}

struct Line {
    ends: [Pixel; 2],
    indices: [u8; 16],
    error: u32,
}

/// The best line through the pixels of `mask`, whose `anchor` gets an index
/// in the lower half.
fn line(
    pixels: &Block,
    (mask, anchor): (u16, usize),
    weights: &[i32],
    snap: impl Fn([Pixel; 2]) -> [Pixel; 2],
    nearest: Nearest,
) -> Line {
    let inside = |i: usize| mask >> i & 1 == 1;
    let mut ends = snap(fit::extremes(pixels, mask));
    let mut best = Line {
        ends,
        indices: [0; 16],
        error: u32::MAX,
    };
    for _ in 0..4 {
        let [a, b] = ends;
        let mut palette = [[0; 4]; 16];
        for (color, w) in palette.iter_mut().zip(weights) {
            *color = std::array::from_fn(|c| {
                ((i32::from(a[c]) * (64 - w) + i32::from(b[c]) * w + 32) >> 6) as u8
            });
        }
        let scores = nearest(pixels, &palette[..weights.len()]);
        let error = (0..16).filter(|&i| inside(i)).map(|i| scores[i] >> 4).sum();
        if error >= best.error {
            break;
        }
        best = Line {
            ends,
            indices: scores.map(|s| (s & 15) as u8),
            error,
        };
        if error == 0 {
            break;
        }
        let at = std::array::from_fn(|i| {
            if inside(i) {
                weights[(scores[i] & 15) as usize]
            } else {
                -1
            }
        });
        let Some(next) = fit::solve(pixels, at, 64) else {
            break;
        };
        let next = snap(next);
        if next == ends {
            break;
        }
        ends = next;
    }
    let last = weights.len() as u8 - 1;
    if best.indices[anchor] > last / 2 {
        best.ends.swap(0, 1);
        best.indices = best.indices.map(|i| last - i);
    }
    best
}

/// `bits` of a channel repeated to fill a byte.
fn widen(raw: u32, bits: u32) -> u8 {
    let v = raw << (8 - bits);
    (v | v >> bits) as u8
}

/// The nearest value of `bits`, with the given lowest one.
fn level(v: u8, bits: u32, low: Option<u32>) -> u8 {
    let max = (1 << bits) - 1;
    let raw = (u32::from(v) * max + 127) / 255;
    let Some(low) = low.filter(|low| raw & 1 != *low) else {
        return widen(raw, bits);
    };
    let below = widen(if raw == 0 { low } else { raw - 1 }, bits);
    let above = widen(if raw == max { max - 1 } else { raw + 1 }, bits);
    if v.abs_diff(below) <= v.abs_diff(above) {
        below
    } else {
        above
    }
}

/// Both ends with `bits` per channel, the lowest of which all channels of an
/// end share, or even both ends.
fn low_bits(ends: [Pixel; 2], bits: u32, both: bool) -> [Pixel; 2] {
    let options = [0, 1].map(|low| ends.map(|p| p.map(|v| level(v, bits, Some(low)))));
    let error = |low: usize, end: usize| -> u32 {
        let pairs = options[low][end].iter().zip(ends[end]);
        pairs.map(|(x, y)| u32::from(x.abs_diff(y)).pow(2)).sum()
    };
    if both {
        let sum = |low| error(low, 0) + error(low, 1);
        options[usize::from(sum(1) < sum(0))]
    } else {
        [0, 1].map(|end| options[usize::from(error(1, end) < error(0, end))][end])
    }
}

/// Mode 6: one line through all channels, sixteen steps.
fn whole(block: &Block, opaque: bool, nearest: Nearest) -> (u32, Bits) {
    let snap = |ends: [Pixel; 2]| {
        if opaque {
            // Alpha is only 255 with a low bit of 1.
            ends.map(|p| p.map(|v| v | 1))
        } else {
            low_bits(ends, 8, false)
        }
    };
    let line = line(block, (!0, 0), SIXTEEN, snap, nearest);
    let mut bits = Bits(1 << 6, 7);
    for c in 0..4 {
        for end in line.ends {
            bits.put(end[c] >> 1, 7);
        }
    }
    for end in line.ends {
        bits.put(end[0] & 1, 1);
    }
    bits.indices(&line.indices, 4, 0);
    (line.error, bits)
}

#[derive(Clone, Copy, PartialEq)]
enum Apart {
    /// 7 bits of colour, 8 of the other, four steps each.
    Five,
    /// 5 bits of colour in four steps, 6 of the other in eight.
    Four,
    /// The same with eight steps for colour.
    FourSwapped,
}

/// Modes 4 and 5: alpha, or the channel that trades places with it, has a
/// line of its own.
fn apart(block: &Block, rotation: u32, mode: Apart, nearest: Nearest) -> (u32, Bits) {
    let turned = block.map(|mut p| {
        if rotation > 0 {
            p.swap(rotation as usize - 1, 3);
        }
        p
    });
    let (color_bits, other_bits) = if mode == Apart::Five { (7, 8) } else { (5, 6) };
    let (color_steps, other_steps) = match mode {
        Apart::Five => (FOUR, FOUR),
        Apart::Four => (FOUR, EIGHT),
        Apart::FourSwapped => (EIGHT, FOUR),
    };
    let snap = |bits| move |ends: [Pixel; 2]| ends.map(|p| p.map(|v| level(v, bits, None)));
    let color = line(
        &turned.map(|[r, g, b, _]| [r, g, b, 0]),
        (!0, 0),
        color_steps,
        snap(color_bits),
        nearest,
    );
    let other = line(
        &turned.map(|p| [0, 0, 0, p[3]]),
        (!0, 0),
        other_steps,
        snap(other_bits),
        nearest,
    );
    let mut bits = if mode == Apart::Five {
        Bits(1 << 5, 6)
    } else {
        Bits(1 << 4, 5)
    };
    bits.put(rotation, 2);
    if mode != Apart::Five {
        bits.put(mode == Apart::FourSwapped, 1);
    }
    for c in 0..3 {
        for end in color.ends {
            bits.put(end[c] >> (8 - color_bits), color_bits);
        }
    }
    for end in other.ends {
        bits.put(end[3] >> (8 - other_bits), other_bits);
    }
    // The indices with four steps come first.
    let mut lines = [(&color, color_steps), (&other, other_steps)];
    lines.sort_by_key(|(_, steps)| steps.len());
    for (line, steps) in lines {
        bits.indices(&line.indices, steps.len().ilog2(), 0);
    }
    (color.error + other.error, bits)
}

/// How a mode with two subsets stores them.
struct Split {
    mode: u32,
    /// Of a channel, with the low one.
    bits: u32,
    alpha: bool,
    /// Both ends of a subset have the same low bit.
    shared: bool,
    steps: &'static [i32],
}

const ONE: Split = Split {
    mode: 1,
    bits: 7,
    alpha: false,
    shared: true,
    steps: EIGHT,
};
const THREE: Split = Split {
    mode: 3,
    bits: 8,
    alpha: false,
    shared: false,
    steps: FOUR,
};
const SEVEN: Split = Split {
    mode: 7,
    bits: 6,
    alpha: true,
    shared: false,
    steps: FOUR,
};

fn split(block: &Block, partition: usize, how: &Split, nearest: Nearest) -> (u32, Bits) {
    let second = PARTITIONS[partition];
    let anchor = usize::from(ANCHORS[partition]);
    let block = block.map(|[r, g, b, a]| [r, g, b, if how.alpha { a } else { 0 }]);
    let snap = |ends| low_bits(ends, how.bits, how.shared);
    let lines = [(!second, 0), (second, anchor)]
        .map(|subset| line(&block, subset, how.steps, snap, nearest));
    let mut bits = Bits(1 << how.mode, how.mode + 1);
    bits.put(partition as u32, 6);
    let ends = lines.each_ref().map(|line| line.ends);
    for c in 0..if how.alpha { 4 } else { 3 } {
        for end in ends.as_flattened() {
            bits.put(end[c] >> (9 - how.bits), how.bits - 1);
        }
    }
    for pair in ends {
        for end in &pair[..if how.shared { 1 } else { 2 }] {
            bits.put(end[0] >> (8 - how.bits) & 1, 1);
        }
    }
    let indices = std::array::from_fn(|i| lines[usize::from(second >> i & 1 == 1)].indices[i]);
    bits.indices(&indices, how.steps.len().ilog2(), anchor);
    (lines[0].error + lines[1].error, bits)
}

/// The most promising ways to split a block: what is left of the variance of
/// both parts next to their longest axis.
fn splits(block: &Block, alpha: bool) -> [(f32, usize); SPLITS] {
    // Sums of the channels and of their products.
    const PRODUCTS: [(usize, usize); 10] = [
        (0, 0),
        (1, 1),
        (2, 2),
        (3, 3),
        (0, 1),
        (0, 2),
        (0, 3),
        (1, 2),
        (1, 3),
        (2, 3),
    ];
    let sums = block.map(|p| {
        let p = p.map(f32::from);
        let p = [p[0], p[1], p[2], if alpha { p[3] } else { 0. }];
        let mut out = [0f32; 16];
        out[..4].copy_from_slice(&p);
        for (out, (a, b)) in out[4..].iter_mut().zip(PRODUCTS) {
            *out = p[a] * p[b];
        }
        out[14] = 1.;
        out
    });
    let add = |mask: u16| {
        let mut out = [0f32; 16];
        for (i, sum) in sums.iter().enumerate() {
            if mask >> i & 1 == 1 {
                for (out, v) in out.iter_mut().zip(sum) {
                    *out += v;
                }
            }
        }
        out
    };
    let left = |s: [f32; 16]| {
        let mut m = [[0f32; 4]; 4];
        for (i, (a, b)) in PRODUCTS.into_iter().enumerate() {
            m[a][b] = s[4 + i] - s[a] * s[b] / s[14];
            m[b][a] = m[a][b];
        }
        let trace = m[0][0] + m[1][1] + m[2][2] + m[3][3];
        // One step of the power iteration, from the widest channel on.
        let widest = (0..4)
            .max_by(|&a, &b| m[a][a].total_cmp(&m[b][b]))
            .unwrap_or(0);
        let axis = m[widest];
        let dot = |a: [f32; 4], b: [f32; 4]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
        let along = dot(axis, m.map(|row| dot(row, axis))) / dot(axis, axis).max(1e-6);
        (trace - along).max(0.)
    };
    let all = add(!0);
    let mut best = [(f32::MAX, 0); SPLITS];
    for (i, &mask) in PARTITIONS.iter().enumerate() {
        let second = add(mask);
        let first = std::array::from_fn(|c| all[c] - second[c]);
        let score = left(first) + left(second);
        if score < best[SPLITS - 1].0 {
            best[SPLITS - 1] = (score, i);
            best.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
    }
    best
}

/// The pixels of the second subset, a bit each.
const PARTITIONS: [u16; 64] = [
    0xCCCC, 0x8888, 0xEEEE, 0xECC8, 0xC880, 0xFEEC, 0xFEC8, 0xEC80, 0xC800, 0xFFEC, 0xFE80, 0xE800,
    0xFFE8, 0xFF00, 0xFFF0, 0xF000, 0xF710, 0x008E, 0x7100, 0x08CE, 0x008C, 0x7310, 0x3100, 0x8CCE,
    0x088C, 0x3110, 0x6666, 0x366C, 0x17E8, 0x0FF0, 0x718E, 0x399C, 0xAAAA, 0xF0F0, 0x5A5A, 0x33CC,
    0x3C3C, 0x55AA, 0x9696, 0xA55A, 0x73CE, 0x13C8, 0x324C, 0x3BDC, 0x6996, 0xC33C, 0x9966, 0x0660,
    0x0272, 0x04E4, 0x4E40, 0x2720, 0xC936, 0x936C, 0x39C6, 0x639C, 0x9336, 0x9CC6, 0x817E, 0xE718,
    0xCCF0, 0x0FCC, 0x7744, 0xEE22,
];

/// The pixel of the second subset whose index lacks a bit.
const ANCHORS: [u8; 64] = [
    15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 2, 8, 2, 2, 8, 8, 15, 2, 8,
    2, 2, 8, 8, 2, 2, 15, 15, 6, 8, 2, 8, 15, 15, 2, 8, 2, 2, 2, 15, 15, 6, 6, 2, 6, 8, 15, 15, 2,
    2, 15, 15, 15, 15, 15, 2, 2, 15,
];
