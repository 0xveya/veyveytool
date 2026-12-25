//! BC7 blocks decoded straight to RGBA, 7x as fast as `texture2ddecoder` and
//! bit-exact with it. The tables are the format's, taken from there
//! (MIT/Apache-2.0).
//!
//! A block has one of eight modes. Most interpolate all channels together
//! between two endpoints for each of up to three subsets of its pixels
//! ([`together`]); modes 4 and 5 interpolate one channel on its own ([`apart`]).

type Pixels = [[u8; 4]; 16];

/// `src` must hold every block of a `w` pixels wide image, `out` its pixels.
pub(super) fn decode(src: &[u8], w: usize, out: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    {
        #[target_feature(enable = "avx2,bmi1,bmi2")]
        fn image_avx2(src: &[u8], w: usize, out: &mut [u8]) {
            image(src, w, out);
        }
        if is_x86_feature_detected!("avx2")
            && is_x86_feature_detected!("bmi1")
            && is_x86_feature_detected!("bmi2")
        {
            // SAFETY: these features were just detected.
            return unsafe { image_avx2(src, w, out) };
        }
    }
    image(src, w, out);
}

/// Compiled once per instruction set.
#[inline(always)]
fn image(src: &[u8], w: usize, out: &mut [u8]) {
    let blocks_wide = w.div_ceil(4);
    let lines = src.chunks_exact(blocks_wide * 16);
    for (out, line) in out.chunks_mut(w * 4 * 4).zip(lines) {
        for (x, data) in line.as_chunks::<16>().0.iter().enumerate() {
            let pixels = block(data);
            let pixels = pixels.as_flattened().as_chunks::<16>().0;
            let left = x * 16;
            let len = (w * 4 - left).min(16);
            for (out, row) in out.chunks_exact_mut(w * 4).zip(pixels) {
                match out[left..].first_chunk_mut::<16>() {
                    Some(out) => *out = *row,
                    None => out[left..left + len].copy_from_slice(&row[..len]),
                }
            }
        }
    }
}

#[inline(always)]
fn block(data: &[u8; 16]) -> Pixels {
    let bits = u128::from_le_bytes(*data);
    // The mode is the number of zeros before the first one.
    let mode = data[0].trailing_zeros();
    let bits = Bits(bits >> (mode + 1));
    match mode {
        0 => together::<3, 4, 4, 0, EACH, 3>(bits),
        1 => together::<2, 6, 6, 0, SHARED, 3>(bits),
        2 => together::<3, 6, 5, 0, NONE, 2>(bits),
        3 => together::<2, 6, 7, 0, EACH, 2>(bits),
        4 => apart::<5, 6, 1, 3>(bits),
        5 => apart::<7, 8, 0, 2>(bits),
        6 => together::<1, 0, 7, 7, EACH, 4>(bits),
        7 => together::<2, 6, 5, 5, EACH, 2>(bits),
        _ => [[0; 4]; 16],
    }
}

/// What is left of a block, lowest bit first.
struct Bits(u128);

impl Bits {
    #[inline(always)]
    fn take(&mut self, count: u32) -> u32 {
        let value = self.0 as u32 & ((1 << count) - 1);
        self.0 >>= count;
        value
    }
}

/// Whether endpoints have one more low bit for all channels: none, one for each
/// or one for each pair.
const NONE: u32 = 0;
const EACH: u32 = 1;
const SHARED: u32 = 2;

/// Repeats the upper bits of a `bits` wide value below it to fill a byte.
#[inline(always)]
fn widen(value: u32, bits: u32) -> u16 {
    let value = value << (8 - bits);
    (value | value >> bits) as u16
}

#[inline(always)]
fn weights(bits: u32) -> &'static [u16; 16] {
    match bits {
        2 => &[0, 21, 43, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        3 => &[0, 9, 18, 27, 37, 46, 55, 64, 0, 0, 0, 0, 0, 0, 0, 0],
        _ => &[0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64],
    }
}

#[inline(always)]
fn mix(from: [u16; 4], to: [u16; 4], weight: u16) -> [u8; 4] {
    std::array::from_fn(|c| ((from[c] * (64 - weight) + to[c] * weight + 32) >> 6) as u8)
}

/// Adds the bit that an index lacks because it is known to be 0, so that all
/// of them are `bits` wide.
#[inline(always)]
fn fill_anchor(indices: u64, pixel: u32, bits: u32) -> u64 {
    let at = pixel * bits + bits - 1;
    let below = (1 << at) - 1;
    (indices & below) | (indices & !below) << 1
}

/// Modes with all channels interpolated together. `ALPHA` is 0 without alpha.
#[inline(always)]
fn together<
    const SUBSETS: usize,
    const PARTITION: u32,
    const COLOR: u32,
    const ALPHA: u32,
    const LOW: u32,
    const INDEX: u32,
>(
    mut bits: Bits,
) -> Pixels {
    let partition = bits.take(PARTITION) as usize & 63;
    let mut ends = [[255u32; 4]; 6];
    let ends = &mut ends[..SUBSETS * 2];
    for channel in 0..3 {
        for end in ends.iter_mut() {
            end[channel] = bits.take(COLOR);
        }
    }
    if ALPHA > 0 {
        for end in ends.iter_mut() {
            end[3] = bits.take(ALPHA);
        }
    }
    let mut low = 0;
    for (i, end) in ends.iter_mut().enumerate() {
        if LOW == EACH || LOW == SHARED && i % 2 == 0 {
            low = bits.take(1);
        }
        if LOW != NONE {
            *end = end.map(|value| value << 1 | low);
        }
    }
    let extra = u32::from(LOW != NONE);
    let wide = |end: [u32; 4]| -> [u16; 4] {
        std::array::from_fn(|c| match c {
            3 if ALPHA == 0 => 255,
            3 => widen(end[c], ALPHA + extra),
            _ => widen(end[c], COLOR + extra),
        })
    };

    // Every colour of every subset.
    let mut palette = [[0u8; 4]; 32];
    for (pair, palette) in (ends.as_chunks::<2>().0.iter()).zip(palette.chunks_mut(1 << INDEX)) {
        let (from, to) = (wide(pair[0]), wide(pair[1]));
        for (color, weight) in palette.iter_mut().zip(weights(INDEX)) {
            *color = mix(from, to, *weight);
        }
    }

    let mut indices = fill_anchor(bits.0 as u64, 0, INDEX);
    let subsets = match SUBSETS {
        1 => 0,
        2 => {
            indices = fill_anchor(indices, ANCHORS_2[partition].into(), INDEX);
            spread(PARTITIONS_2[partition])
        }
        _ => {
            let [first, second] = ANCHORS_3[partition];
            indices = fill_anchor(indices, first.into(), INDEX);
            indices = fill_anchor(indices, second.into(), INDEX);
            PARTITIONS_3[partition]
        }
    };
    std::array::from_fn(|i| {
        let index = (indices >> (i as u32 * INDEX)) as usize & ((1 << INDEX) - 1);
        let subset = (subsets >> (i * 2)) as usize & 3;
        palette[(subset << INDEX | index) & 31]
    })
}

/// One bit per pixel to two.
#[inline(always)]
const fn spread(bits: u16) -> u32 {
    let mut x = bits as u32;
    x = (x | x << 8) & 0x00FF_00FF;
    x = (x | x << 4) & 0x0F0F_0F0F;
    x = (x | x << 2) & 0x3333_3333;
    (x | x << 1) & 0x5555_5555
}

/// Modes with one channel interpolated on its own, which may trade places with
/// alpha. `SELECT` is 1 if a bit tells which indices are whose.
#[inline(always)]
fn apart<const COLOR: u32, const ALPHA: u32, const SELECT: u32, const SECOND: u32>(
    mut bits: Bits,
) -> Pixels {
    let rotation = bits.take(2);
    let swapped = bits.take(SELECT) == 1;
    let mut ends = [[0u16; 4]; 2];
    for channel in 0..4 {
        let width = if channel == 3 { ALPHA } else { COLOR };
        for end in &mut ends {
            end[channel] = widen(bits.take(width), width);
        }
    }
    let first = fill_anchor(u64::from(bits.take(31)), 0, 2);
    let second = fill_anchor(bits.0 as u64, 0, SECOND);
    let palette = |bits| weights(bits).map(|weight| mix(ends[0], ends[1], weight));
    let (first_colors, second_colors) = (palette(2), palette(SECOND));
    let pixels: Pixels = std::array::from_fn(|i| {
        let one = first_colors[(first >> (i * 2)) as usize & 3];
        let other = second_colors[(second >> (i as u32 * SECOND)) as usize & ((1 << SECOND) - 1)];
        let (color, alpha) = if swapped { (other, one) } else { (one, other) };
        [color[0], color[1], color[2], alpha[3]]
    });
    match rotation {
        1 => pixels.map(|[r, g, b, a]| [a, g, b, r]),
        2 => pixels.map(|[r, g, b, a]| [r, a, b, g]),
        3 => pixels.map(|[r, g, b, a]| [r, g, a, b]),
        _ => pixels,
    }
}

/// The subset of each pixel, a bit each.
const PARTITIONS_2: [u16; 64] = [
    0xCCCC, 0x8888, 0xEEEE, 0xECC8, 0xC880, 0xFEEC, 0xFEC8, 0xEC80, 0xC800, 0xFFEC, 0xFE80, 0xE800,
    0xFFE8, 0xFF00, 0xFFF0, 0xF000, 0xF710, 0x008E, 0x7100, 0x08CE, 0x008C, 0x7310, 0x3100, 0x8CCE,
    0x088C, 0x3110, 0x6666, 0x366C, 0x17E8, 0x0FF0, 0x718E, 0x399C, 0xAAAA, 0xF0F0, 0x5A5A, 0x33CC,
    0x3C3C, 0x55AA, 0x9696, 0xA55A, 0x73CE, 0x13C8, 0x324C, 0x3BDC, 0x6996, 0xC33C, 0x9966, 0x0660,
    0x0272, 0x04E4, 0x4E40, 0x2720, 0xC936, 0x936C, 0x39C6, 0x639C, 0x9336, 0x9CC6, 0x817E, 0xE718,
    0xCCF0, 0x0FCC, 0x7744, 0xEE22,
];

/// The subset of each pixel, two bits each.
const PARTITIONS_3: [u32; 64] = [
    0xAA685050, 0x6A5A5040, 0x5A5A4200, 0x5450A0A8, 0xA5A50000, 0xA0A05050, 0x5555A0A0, 0x5A5A5050,
    0xAA550000, 0xAA555500, 0xAAAA5500, 0x90909090, 0x94949494, 0xA4A4A4A4, 0xA9A59450, 0x2A0A4250,
    0xA5945040, 0x0A425054, 0xA5A5A500, 0x55A0A0A0, 0xA8A85454, 0x6A6A4040, 0xA4A45000, 0x1A1A0500,
    0x0050A4A4, 0xAAA59090, 0x14696914, 0x69691400, 0xA08585A0, 0xAA821414, 0x50A4A450, 0x6A5A0200,
    0xA9A58000, 0x5090A0A8, 0xA8A09050, 0x24242424, 0x00AA5500, 0x24924924, 0x24499224, 0x50A50A50,
    0x500AA550, 0xAAAA4444, 0x66660000, 0xA5A0A5A0, 0x50A050A0, 0x69286928, 0x44AAAA44, 0x66666600,
    0xAA444444, 0x54A854A8, 0x95809580, 0x96969600, 0xA85454A8, 0x80959580, 0xAA141414, 0x96960000,
    0xAAAA1414, 0xA05050A0, 0xA0A5A5A0, 0x96000000, 0x40804080, 0xA9A8A9A8, 0xAAAAAA44, 0x2A4A5254,
];

/// The pixel whose index lacks a bit in the second subset.
const ANCHORS_2: [u8; 64] = [
    15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 2, 8, 2, 2, 8, 8, 15, 2, 8,
    2, 2, 8, 8, 2, 2, 15, 15, 6, 8, 2, 8, 15, 15, 2, 8, 2, 2, 2, 15, 15, 6, 6, 2, 6, 8, 15, 15, 2,
    2, 15, 15, 15, 15, 15, 2, 2, 15,
];

/// Those of the second and third subset, in the order of the pixels.
const ANCHORS_3: [[u8; 2]; 64] = [
    [3, 15],
    [3, 8],
    [8, 15],
    [3, 15],
    [8, 15],
    [3, 15],
    [3, 15],
    [8, 15],
    [8, 15],
    [8, 15],
    [6, 15],
    [6, 15],
    [6, 15],
    [5, 15],
    [3, 15],
    [3, 8],
    [3, 15],
    [3, 8],
    [8, 15],
    [3, 15],
    [3, 15],
    [3, 8],
    [6, 15],
    [8, 10],
    [3, 5],
    [8, 15],
    [6, 8],
    [6, 10],
    [8, 15],
    [5, 15],
    [10, 15],
    [8, 15],
    [8, 15],
    [3, 15],
    [3, 15],
    [5, 10],
    [6, 10],
    [8, 10],
    [8, 9],
    [10, 15],
    [6, 15],
    [3, 15],
    [8, 15],
    [5, 15],
    [3, 15],
    [6, 15],
    [6, 15],
    [8, 15],
    [3, 15],
    [3, 15],
    [5, 15],
    [5, 15],
    [5, 15],
    [8, 15],
    [5, 15],
    [10, 15],
    [5, 15],
    [10, 15],
    [8, 15],
    [13, 15],
    [3, 15],
    [12, 15],
    [3, 15],
    [3, 8],
];
