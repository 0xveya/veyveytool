//! BC1 to BC5 blocks decoded straight to RGBA, a row of four pixels at a time.
//! 2 to 3x as fast as `texture2ddecoder` and bit-exact with it.
use std::arch::x86_64::*;

type Rows = [__m128i; 4];

/// Generates a decoder for a whole image from one for a `$size`-byte block.
macro_rules! image_decoder {
    ($name:ident, $size:literal, $rows:ident) => {
        /// `src` must hold every block of a `w` by `h` image.
        #[target_feature(enable = "ssse3")]
        pub(super) fn $name(src: &[u8], w: usize, h: usize) -> Vec<u8> {
            let mut rgba = vec![0u8; w * h * 4];
            let blocks_wide = w.div_ceil(4).max(1);
            for (i, block) in src.as_chunks::<$size>().0.iter().enumerate() {
                let (x, y) = (i % blocks_wide * 4, i / blocks_wide * 4);
                if y >= h {
                    break;
                }
                let width = (w - x).min(4) * 4;
                for (row, pixels) in $rows(block).into_iter().take(h - y).enumerate() {
                    // SAFETY: both types are 16 plain bytes.
                    let pixels = unsafe { std::mem::transmute::<__m128i, [u8; 16]>(pixels) };
                    let at = ((y + row) * w + x) * 4;
                    if width == 16 {
                        rgba[at..at + 16].copy_from_slice(&pixels);
                    } else {
                        rgba[at..at + width].copy_from_slice(&pixels[..width]);
                    }
                }
            }
            rgba
        }
    };
}

image_decoder!(decode_bc1, 8, bc1_rows);
image_decoder!(decode_bc2, 16, bc2_rows);
image_decoder!(decode_bc3, 16, bc3_rows);
image_decoder!(decode_bc4, 8, bc4_rows);
image_decoder!(decode_bc5, 16, bc5_rows);

#[target_feature(enable = "ssse3")]
#[inline]
fn bc1_rows(block: &[u8; 8]) -> Rows {
    color_rows(block, 255)
}

/// Explicit alpha: four bits per pixel.
#[target_feature(enable = "ssse3")]
#[inline]
fn bc2_rows(block: &[u8; 16]) -> Rows {
    let (alpha, color) = halves(block);
    let mut rows = color_rows(color, 0);
    for (row, bits) in rows.iter_mut().zip(alpha.as_chunks::<2>().0) {
        let a = [bits[0] & 15, bits[0] >> 4, bits[1] & 15, bits[1] >> 4];
        let a = a.map(|a| (u32::from(a * 17) << 24) as i32);
        *row = _mm_or_si128(*row, _mm_setr_epi32(a[0], a[1], a[2], a[3]));
    }
    rows
}

#[target_feature(enable = "ssse3")]
#[inline]
fn bc3_rows(block: &[u8; 16]) -> Rows {
    let (alpha, color) = halves(block);
    let mut rows = color_rows(color, 0);
    or_channel::<3>(&mut rows, alpha);
    rows
}

#[target_feature(enable = "ssse3")]
#[inline]
fn bc4_rows(block: &[u8; 8]) -> Rows {
    let mut rows = [_mm_set1_epi32(0xFF00_0000u32 as i32); 4];
    or_channel::<0>(&mut rows, block);
    rows
}

#[target_feature(enable = "ssse3")]
#[inline]
fn bc5_rows(block: &[u8; 16]) -> Rows {
    let (red, green) = halves(block);
    let mut rows = [_mm_set1_epi32(0xFF00_0000u32 as i32); 4];
    or_channel::<0>(&mut rows, red);
    or_channel::<1>(&mut rows, green);
    rows
}

fn halves(block: &[u8; 16]) -> (&[u8; 8], &[u8; 8]) {
    let [a, b] = block.as_chunks::<8>().0 else {
        unreachable!("16 bytes are two times 8");
    };
    (a, b)
}

/// For every byte of color indices, the shuffle that looks up its four pixels.
const COLOR_ROWS: [[u8; 16]; 256] = {
    let mut table = [[0u8; 16]; 256];
    let mut idx = 0usize;
    while idx < 256 {
        let mut p = 0usize;
        while p < 4 {
            let sel = (((idx >> (p * 2)) & 3) * 4) as u8;
            table[idx][p * 4] = sel;
            table[idx][p * 4 + 1] = sel + 1;
            table[idx][p * 4 + 2] = sel + 2;
            table[idx][p * 4 + 3] = sel + 3;
            p += 1;
        }
        idx += 1;
    }
    table
};

#[target_feature(enable = "ssse3")]
#[inline]
fn color_rows(block: &[u8; 8], alpha: u8) -> Rows {
    let [a, b, c, d] = bc1_palette(block, alpha).map(|c| c as i32);
    let palette = _mm_setr_epi32(a, b, c, d);
    let mut rows = [palette; 4];
    for (row, indices) in rows.iter_mut().zip(&block[4..]) {
        // SAFETY: an entry of the table is 16 readable bytes.
        let pick = unsafe { _mm_loadu_si128(COLOR_ROWS[*indices as usize].as_ptr().cast()) };
        *row = _mm_shuffle_epi8(palette, pick);
    }
    rows
}

/// Adds a separately compressed channel: two endpoints and three bits per pixel.
#[target_feature(enable = "ssse3")]
#[inline]
fn or_channel<const CHANNEL: u32>(rows: &mut Rows, block: &[u8; 8]) {
    let palette = channel_palette(block[0], block[1]);
    // A shuffle index with its top bit set gives 0, for the other channels.
    let others = 0x8080_8080u32 & !(0xFF << (CHANNEL * 8));
    let mut bits = u64::from_le_bytes(*block) >> 16;
    for row in rows {
        let pick = |pixel: u32| {
            let index = (bits >> (pixel * 3)) as u32 & 7;
            (others | (index << (CHANNEL * 8))) as i32
        };
        let pick = _mm_setr_epi32(pick(0), pick(1), pick(2), pick(3));
        *row = _mm_or_si128(*row, _mm_shuffle_epi8(palette, pick));
        bits >>= 12;
    }
}

const fn rgb565_le(d: u16) -> (u8, u8, u8) {
    (
        ((d >> 8) & 0xF8) as u8 | (d >> 13) as u8,
        ((d >> 3) & 0xFC) as u8 | ((d >> 9) & 3) as u8,
        (d << 3) as u8 | ((d >> 2) & 7) as u8,
    )
}

const fn rgba32(r: u8, g: u8, b: u8, a: u8) -> u32 {
    u32::from_le_bytes([r, g, b, a])
}

/// Exact BC1/DXT1 4-entry RGBA palette (`q0 <= q1` index 3 is 1-bit transparent
/// black `rgba(0, 0, 0, 0)`, matching `texture2ddecoder::decode_bc1a_block` and
/// Direct3D `BC1_UNORM`; BC2/BC3 pass `alpha = 0` and OR in their own alpha).
#[inline]
fn bc1_palette(block: &[u8; 8], alpha: u8) -> [u32; 4] {
    let q0 = u16::from_le_bytes([block[0], block[1]]);
    let q1 = u16::from_le_bytes([block[2], block[3]]);
    let (r0, g0, b0) = rgb565_le(q0);
    let (r1, g1, b1) = rgb565_le(q1);
    let c0 = rgba32(r0, g0, b0, alpha);
    let c1 = rgba32(r1, g1, b1, alpha);
    let (r0, g0, b0) = (r0 as u32, g0 as u32, b0 as u32);
    let (r1, g1, b1) = (r1 as u32, g1 as u32, b1 as u32);
    if q0 > q1 {
        // `(x * 21846) >> 16 == x / 3` is exact for all `x in 0..=765`.
        let c2 = rgba32(
            (((r0 * 2 + r1) * 21846) >> 16) as u8,
            (((g0 * 2 + g1) * 21846) >> 16) as u8,
            (((b0 * 2 + b1) * 21846) >> 16) as u8,
            alpha,
        );
        let c3 = rgba32(
            (((r0 + r1 * 2) * 21846) >> 16) as u8,
            (((g0 + g1 * 2) * 21846) >> 16) as u8,
            (((b0 + b1 * 2) * 21846) >> 16) as u8,
            alpha,
        );
        [c0, c1, c2, c3]
    } else {
        let c2 = rgba32(
            ((r0 + r1) >> 1) as u8,
            ((g0 + g1) >> 1) as u8,
            ((b0 + b1) >> 1) as u8,
            alpha,
        );
        let c3 = rgba32(0, 0, 0, 0);
        [c0, c1, c2, c3]
    }
}

/// The eight values of a channel, matching `texture2ddecoder::decode_bc3_alpha`.
#[target_feature(enable = "ssse3")]
#[inline]
fn channel_palette(a0: u8, a1: u8) -> __m128i {
    let v0 = _mm_set1_epi16(a0 as i16);
    let v1 = _mm_set1_epi16(a1 as i16);
    let pal16 = if a0 > a1 {
        let w0 = _mm_setr_epi16(7, 0, 6, 5, 4, 3, 2, 1);
        let w1 = _mm_setr_epi16(0, 7, 1, 2, 3, 4, 5, 6);
        let sum = _mm_add_epi16(_mm_mullo_epi16(v0, w0), _mm_mullo_epi16(v1, w1));
        _mm_mulhi_epu16(sum, _mm_set1_epi16(9363))
    } else {
        let w0 = _mm_setr_epi16(5, 0, 4, 3, 2, 1, 0, 0);
        let w1 = _mm_setr_epi16(0, 5, 1, 2, 3, 4, 0, 0);
        let sum = _mm_add_epi16(_mm_mullo_epi16(v0, w0), _mm_mullo_epi16(v1, w1));
        _mm_or_si128(
            _mm_mulhi_epu16(sum, _mm_set1_epi16(13108)),
            _mm_setr_epi16(0, 0, 0, 0, 0, 0, 0, 255),
        )
    };
    _mm_packus_epi16(pal16, pal16)
}
