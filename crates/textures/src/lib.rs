//! TPF texture packs (PC) and their DDS textures, decoded to RGBA at a capped
//! size by picking a small enough mip level. TPF layout follows SoulsFormats
//! (GPL-3.0); BC1–BC5 use direct-to-RGBA8 SIMD decoders bit-exact with
//! `texture2ddecoder`, and BC6H/BC7 use `texture2ddecoder` via a scratch arena.
#![allow(clippy::needless_range_loop, clippy::chunks_exact_to_as_chunks)]
use anyhow::{Context, Result, bail, ensure};
use veyveytool_arena::scratch_streaming;
use veyveytool_formats::reader::{Reader, decode_utf16le, utf16le_contains_ascii};

#[derive(Clone, Debug)]
pub struct Texture {
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// RGBA8, row-major.
    pub rgba: Vec<u8>,
}

impl Texture {
    /// Nearest-neighbour sample with wrapping UVs.
    #[inline]
    pub fn sample(&self, u: f32, v: f32) -> [u8; 4] {
        let w = self.width;
        let h = self.height;
        let x = (((u - u.floor()) * w as f32) as u32).min(w.saturating_sub(1));
        let y = (((v - v.floor()) * h as f32) as u32).min(h.saturating_sub(1));
        let i = ((y * w + x) * 4) as usize;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }
}

/// `(name, dds bytes)` of every texture in a TPF.
pub fn tpf(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let data = veyveytool_formats::dcx::decompress_cow(data)?;
    let r = Reader::new(&data);
    ensure!(data.starts_with(b"TPF\0"), "not a TPF");
    let count = r.table(0x10, r.u32_at(8)? as usize, 20)?;
    let platform = r.u8_at(0x0C)?;
    ensure!(platform == 0, "only PC texture packs are supported");
    let encoding = r.u8_at(0x0E)?;
    let mut at = 0x10;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let offset = r.u32_at(at)? as usize;
        let size = r.u32_at(at + 4)? as usize;
        let flags1 = r.u8_at(at + 11)?;
        let name_at = r.u32_at(at + 12)? as usize;
        let float_struct = r.u32_at(at + 16)? == 1;
        at += 20;
        if float_struct {
            let len = r.u32_at(at + 4)? as usize;
            at += 8 + len;
        }
        if flags1 >= 2 {
            continue; // DCP_EDGE compressed (console only)
        }
        let name = if encoding == 1 {
            r.utf16_at(name_at).unwrap_or_default()
        } else {
            r.sjis_at(name_at).unwrap_or_default()
        };
        out.push((name, r.slice(offset, size)?.to_vec()));
    }
    Ok(out)
}

/// `(name, dds bytes)` of the first supported texture in a TPF, without
/// decoding or copying any subsequent entries.
pub fn tpf_first(data: &[u8]) -> Result<Option<(String, Vec<u8>)>> {
    let data = veyveytool_formats::dcx::decompress_cow(data)?;
    let r = Reader::new(&data);
    ensure!(data.starts_with(b"TPF\0"), "not a TPF");
    let count = r.table(0x10, r.u32_at(8)? as usize, 20)?;
    let platform = r.u8_at(0x0C)?;
    ensure!(platform == 0, "only PC texture packs are supported");
    let encoding = r.u8_at(0x0E)?;
    let mut at = 0x10;
    for _ in 0..count {
        let offset = r.u32_at(at)? as usize;
        let size = r.u32_at(at + 4)? as usize;
        let flags1 = r.u8_at(at + 11)?;
        let name_at = r.u32_at(at + 12)? as usize;
        let float_struct = r.u32_at(at + 16)? == 1;
        at += 20;
        if float_struct {
            let len = r.u32_at(at + 4)? as usize;
            at += 8 + len;
        }
        if flags1 >= 2 {
            continue; // DCP_EDGE compressed (console only)
        }
        let name = if encoding == 1 {
            r.utf16_at(name_at).unwrap_or_default()
        } else {
            r.sjis_at(name_at).unwrap_or_default()
        };
        return Ok(Some((name, r.slice(offset, size)?.to_vec())));
    }
    Ok(None)
}

// ---- SIMD BGRA <-> RGBA swizzler ----

#[inline]
fn swizzle_bgra_to_rgba_scalar(src: &[u8], dst: &mut [u8]) {
    for (s, d) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
        d[0] = s[2];
        d[1] = s[1];
        d[2] = s[0];
        d[3] = s[3];
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn swizzle_bgra_to_rgba_ssse3(src: &[u8], dst: &mut [u8]) {
    use std::arch::x86_64::*;
    let mask = _mm_setr_epi8(2, 1, 0, 3, 6, 5, 4, 7, 10, 9, 8, 11, 14, 13, 12, 15);
    let len = src.len().min(dst.len()) & !3;
    let sptr = src.as_ptr();
    let dptr = dst.as_mut_ptr();
    let mut i = 0usize;
    while i + 16 <= len {
        let v = unsafe { _mm_loadu_si128(sptr.add(i) as *const __m128i) };
        let s = _mm_shuffle_epi8(v, mask);
        unsafe { _mm_storeu_si128(dptr.add(i) as *mut __m128i, s) };
        i += 16;
    }
    swizzle_bgra_to_rgba_scalar(&src[i..len], &mut dst[i..len]);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512bw,avx512vl")]
unsafe fn swizzle_bgra_to_rgba_avx512(src: &[u8], dst: &mut [u8]) {
    use std::arch::x86_64::*;
    let lane = [2i8, 1, 0, 3, 6, 5, 4, 7, 10, 9, 8, 11, 14, 13, 12, 15];
    let mut full = [0i8; 64];
    for c in 0..4 {
        full[c * 16..(c + 1) * 16].copy_from_slice(&lane);
    }
    let mask = unsafe { _mm512_loadu_si512(full.as_ptr() as *const __m512i) };
    let len = src.len().min(dst.len()) & !3;
    let sptr = src.as_ptr();
    let dptr = dst.as_mut_ptr();
    let mut i = 0usize;
    while i + 64 <= len {
        let v = unsafe { _mm512_loadu_si512(sptr.add(i) as *const __m512i) };
        let s = _mm512_shuffle_epi8(v, mask);
        unsafe { _mm512_storeu_si512(dptr.add(i) as *mut __m512i, s) };
        i += 64;
    }
    unsafe { swizzle_bgra_to_rgba_avx2(&src[i..len], &mut dst[i..len]) };
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn swizzle_bgra_to_rgba_avx2(src: &[u8], dst: &mut [u8]) {
    use std::arch::x86_64::*;
    let mask = _mm256_setr_epi8(
        2, 1, 0, 3, 6, 5, 4, 7, 10, 9, 8, 11, 14, 13, 12, 15, 2, 1, 0, 3, 6, 5, 4, 7, 10, 9, 8, 11,
        14, 13, 12, 15,
    );
    let len = src.len().min(dst.len()) & !3;
    let sptr = src.as_ptr();
    let dptr = dst.as_mut_ptr();
    let mut i = 0usize;
    while i + 32 <= len {
        let v = unsafe { _mm256_loadu_si256(sptr.add(i) as *const __m256i) };
        let s = _mm256_shuffle_epi8(v, mask);
        unsafe { _mm256_storeu_si256(dptr.add(i) as *mut __m256i, s) };
        i += 32;
    }
    unsafe { swizzle_bgra_to_rgba_ssse3(&src[i..len], &mut dst[i..len]) };
}

#[inline]
fn swizzle_bgra_to_rgba(src: &[u8], dst: &mut [u8]) {
    #[cfg(all(
        target_arch = "x86_64",
        target_feature = "avx512bw",
        target_feature = "avx512vl"
    ))]
    {
        // SAFETY: AVX-512BW+VL enabled at compile time.
        unsafe { swizzle_bgra_to_rgba_avx512(src, dst) };
        return;
    }
    #[cfg(all(
        target_arch = "x86_64",
        not(all(target_feature = "avx512bw", target_feature = "avx512vl")),
        target_feature = "avx2"
    ))]
    {
        if src.len() >= 64
            && is_x86_feature_detected!("avx512bw")
            && is_x86_feature_detected!("avx512vl")
        {
            // SAFETY: AVX-512BW+VL verified at runtime.
            unsafe { swizzle_bgra_to_rgba_avx512(src, dst) };
            return;
        }
        // SAFETY: AVX2 enabled at compile time.
        unsafe { swizzle_bgra_to_rgba_avx2(src, dst) };
        return;
    }
    #[cfg(all(
        target_arch = "x86_64",
        not(all(target_feature = "avx512bw", target_feature = "avx512vl")),
        not(target_feature = "avx2")
    ))]
    {
        if src.len() >= 64
            && is_x86_feature_detected!("avx512bw")
            && is_x86_feature_detected!("avx512vl")
        {
            // SAFETY: AVX-512BW+VL verified at runtime.
            unsafe { swizzle_bgra_to_rgba_avx512(src, dst) };
            return;
        }
        if is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 availability verified at runtime.
            unsafe { swizzle_bgra_to_rgba_avx2(src, dst) };
            return;
        }
        if is_x86_feature_detected!("ssse3") {
            // SAFETY: SSSE3 availability verified at runtime.
            unsafe { swizzle_bgra_to_rgba_ssse3(src, dst) };
            return;
        }
    }
    #[cfg(not(all(
        target_arch = "x86_64",
        any(
            all(target_feature = "avx512bw", target_feature = "avx512vl"),
            target_feature = "avx2"
        )
    )))]
    swizzle_bgra_to_rgba_scalar(src, dst);
}

#[inline]
fn swizzle_u32_bgra_to_rgba(pixels: &[u32], dst: &mut [u8]) {
    #[cfg(target_endian = "little")]
    {
        // SAFETY: `[u32]` on little-endian has byte layout `[b, g, r, a]` per element.
        let bytes =
            unsafe { std::slice::from_raw_parts(pixels.as_ptr() as *const u8, pixels.len() * 4) };
        swizzle_bgra_to_rgba(bytes, dst);
    }
    #[cfg(not(target_endian = "little"))]
    {
        for (p, d) in pixels.iter().zip(dst.chunks_exact_mut(4)) {
            let [b, g, r, a] = p.to_le_bytes();
            d[0] = r;
            d[1] = g;
            d[2] = b;
            d[3] = a;
        }
    }
}

// ---- Bit-exact SIMD direct-to-RGBA8 BC1–BC5 decoders ----

#[inline(always)]
const fn rgb565_le(d: u16) -> (u8, u8, u8) {
    (
        ((d >> 8) & 0xF8) as u8 | (d >> 13) as u8,
        ((d >> 3) & 0xFC) as u8 | ((d >> 9) & 3) as u8,
        (d << 3) as u8 | ((d >> 2) & 7) as u8,
    )
}

#[inline(always)]
const fn rgba32(r: u8, g: u8, b: u8, a: u8) -> u32 {
    u32::from_le_bytes([r, g, b, a])
}

/// Exact BC1/DXT1 4-entry RGBA palette (`q0 <= q1` index 3 is 1-bit transparent
/// black `rgba(0, 0, 0, 0)`, matching `texture2ddecoder::decode_bc1a_block` and
/// Direct3D `BC1_UNORM`; BC2/BC3 pass `alpha = 0` and OR in their own alpha).
#[inline(always)]
fn bc1_palette(block: &[u8], alpha: u8) -> [u32; 4] {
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

/// Exact BC3/BC4/BC5 8-entry alpha palette matching `texture2ddecoder::decode_bc3_alpha`.
#[inline(always)]
fn bc3_alpha_palette_scalar(a0: u8, a1: u8) -> [u8; 8] {
    let mut a = [a0, a1, 0, 0, 0, 0, 0, 0];
    let (u0, u1) = (a0 as u32, a1 as u32);
    if a0 > a1 {
        // `(x * 9363) >> 16 == x / 7` is exact for all `x in 0..=1785`.
        a[2] = (((u0 * 6 + u1) * 9363) >> 16) as u8;
        a[3] = (((u0 * 5 + u1 * 2) * 9363) >> 16) as u8;
        a[4] = (((u0 * 4 + u1 * 3) * 9363) >> 16) as u8;
        a[5] = (((u0 * 3 + u1 * 4) * 9363) >> 16) as u8;
        a[6] = (((u0 * 2 + u1 * 5) * 9363) >> 16) as u8;
        a[7] = (((u0 + u1 * 6) * 9363) >> 16) as u8;
    } else {
        // `(x * 13108) >> 16 == x / 5` is exact for all `x in 0..=1275`.
        a[2] = (((u0 * 4 + u1) * 13108) >> 16) as u8;
        a[3] = (((u0 * 3 + u1 * 2) * 13108) >> 16) as u8;
        a[4] = (((u0 * 2 + u1 * 3) * 13108) >> 16) as u8;
        a[5] = (((u0 + u1 * 4) * 13108) >> 16) as u8;
        a[6] = 0;
        a[7] = 255;
    }
    a
}

#[cfg(target_arch = "x86_64")]
const BC1_SHUF: [[u8; 16]; 256] = {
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

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
#[inline]
unsafe fn bc3_alpha_palette_ssse3(a0: u8, a1: u8) -> std::arch::x86_64::__m128i {
    use std::arch::x86_64::*;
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

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn decode_bc1_ssse3(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    use std::arch::x86_64::*;
    let bx_count = w.div_ceil(4);
    let by_count = h.div_ceil(4);
    let row_bytes = w * 4;
    let dptr = rgba.as_mut_ptr();
    let mut off = 0usize;

    for by in 0..by_count {
        let y0 = by * 4;
        let full_y = y0 + 4 <= h;
        for bx in 0..bx_count {
            let block = &src[off..off + 8];
            off += 8;
            let pal_arr = bc1_palette(block, 255);
            let pal = unsafe { _mm_loadu_si128(pal_arr.as_ptr() as *const __m128i) };
            let x0 = bx * 4;
            if full_y && x0 + 4 <= w {
                let mut dst = unsafe { dptr.add(y0 * row_bytes + x0 * 4) };
                for y in 0..4 {
                    let mask = unsafe {
                        _mm_loadu_si128(BC1_SHUF[block[4 + y] as usize].as_ptr() as *const __m128i)
                    };
                    let row = _mm_shuffle_epi8(pal, mask);
                    unsafe {
                        _mm_storeu_si128(dst as *mut __m128i, row);
                        dst = dst.add(row_bytes);
                    }
                }
            } else {
                let copy_bytes = (w - x0).min(4) * 4;
                let copy_h = (h - y0).min(4);
                let mut tmp = [0u8; 16];
                for y in 0..copy_h {
                    let mask = unsafe {
                        _mm_loadu_si128(BC1_SHUF[block[4 + y] as usize].as_ptr() as *const __m128i)
                    };
                    let row = _mm_shuffle_epi8(pal, mask);
                    unsafe {
                        _mm_storeu_si128(tmp.as_mut_ptr() as *mut __m128i, row);
                    }
                    let dst_off = (y0 + y) * row_bytes + x0 * 4;
                    rgba[dst_off..dst_off + copy_bytes].copy_from_slice(&tmp[..copy_bytes]);
                }
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn decode_bc2_ssse3(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    use std::arch::x86_64::*;
    let bx_count = w.div_ceil(4);
    let by_count = h.div_ceil(4);
    let row_bytes = w * 4;
    let dptr = rgba.as_mut_ptr();
    let mut off = 0usize;

    for by in 0..by_count {
        let y0 = by * 4;
        let full_y = y0 + 4 <= h;
        for bx in 0..bx_count {
            let block = &src[off..off + 16];
            off += 16;
            let pal_arr = bc1_palette(&block[8..], 0);
            let pal = unsafe { _mm_loadu_si128(pal_arr.as_ptr() as *const __m128i) };
            let x0 = bx * 4;
            if full_y && x0 + 4 <= w {
                let mut dst = unsafe { dptr.add(y0 * row_bytes + x0 * 4) };
                for y in 0..4 {
                    let mask = unsafe {
                        _mm_loadu_si128(BC1_SHUF[block[12 + y] as usize].as_ptr() as *const __m128i)
                    };
                    let rgb = _mm_shuffle_epi8(pal, mask);
                    let ab0 = block[y * 2];
                    let ab1 = block[y * 2 + 1];
                    let a0 = ((ab0 & 0xF) as u32) * 17;
                    let a1 = ((ab0 >> 4) as u32) * 17;
                    let a2 = ((ab1 & 0xF) as u32) * 17;
                    let a3 = ((ab1 >> 4) as u32) * 17;
                    let alpha = _mm_setr_epi32(
                        (a0 << 24) as i32,
                        (a1 << 24) as i32,
                        (a2 << 24) as i32,
                        (a3 << 24) as i32,
                    );
                    let row = _mm_or_si128(rgb, alpha);
                    unsafe {
                        _mm_storeu_si128(dst as *mut __m128i, row);
                        dst = dst.add(row_bytes);
                    }
                }
            } else {
                let copy_bytes = (w - x0).min(4) * 4;
                let copy_h = (h - y0).min(4);
                let mut tmp = [0u8; 16];
                for y in 0..copy_h {
                    let mask = unsafe {
                        _mm_loadu_si128(BC1_SHUF[block[12 + y] as usize].as_ptr() as *const __m128i)
                    };
                    let rgb = _mm_shuffle_epi8(pal, mask);
                    let ab0 = block[y * 2];
                    let ab1 = block[y * 2 + 1];
                    let a0 = ((ab0 & 0xF) as u32) * 17;
                    let a1 = ((ab0 >> 4) as u32) * 17;
                    let a2 = ((ab1 & 0xF) as u32) * 17;
                    let a3 = ((ab1 >> 4) as u32) * 17;
                    let alpha = _mm_setr_epi32(
                        (a0 << 24) as i32,
                        (a1 << 24) as i32,
                        (a2 << 24) as i32,
                        (a3 << 24) as i32,
                    );
                    let row = _mm_or_si128(rgb, alpha);
                    unsafe { _mm_storeu_si128(tmp.as_mut_ptr() as *mut __m128i, row) };
                    let dst_off = (y0 + y) * row_bytes + x0 * 4;
                    rgba[dst_off..dst_off + copy_bytes].copy_from_slice(&tmp[..copy_bytes]);
                }
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn decode_bc3_ssse3(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    use std::arch::x86_64::*;
    let bx_count = w.div_ceil(4);
    let by_count = h.div_ceil(4);
    let row_bytes = w * 4;
    let dptr = rgba.as_mut_ptr();
    let mut off = 0usize;

    for by in 0..by_count {
        let y0 = by * 4;
        let full_y = y0 + 4 <= h;
        for bx in 0..bx_count {
            let block = &src[off..off + 16];
            off += 16;
            let pal_arr = bc1_palette(&block[8..], 0);
            let pal = unsafe { _mm_loadu_si128(pal_arr.as_ptr() as *const __m128i) };
            let apal = unsafe { bc3_alpha_palette_ssse3(block[0], block[1]) };
            let mut abits = u64::from_le_bytes(block[..8].try_into().unwrap()) >> 16;
            let x0 = bx * 4;
            if full_y && x0 + 4 <= w {
                let mut dst = unsafe { dptr.add(y0 * row_bytes + x0 * 4) };
                for y in 0..4 {
                    let mask = unsafe {
                        _mm_loadu_si128(BC1_SHUF[block[12 + y] as usize].as_ptr() as *const __m128i)
                    };
                    let rgb = _mm_shuffle_epi8(pal, mask);
                    let r = (abits & 0xFFF) as u32;
                    abits >>= 12;
                    let amask = _mm_setr_epi32(
                        (0x0080_8080u32 | ((r & 7) << 24)) as i32,
                        (0x0080_8080u32 | (((r >> 3) & 7) << 24)) as i32,
                        (0x0080_8080u32 | (((r >> 6) & 7) << 24)) as i32,
                        (0x0080_8080u32 | (((r >> 9) & 7) << 24)) as i32,
                    );
                    let alpha = _mm_shuffle_epi8(apal, amask);
                    let row = _mm_or_si128(rgb, alpha);
                    unsafe {
                        _mm_storeu_si128(dst as *mut __m128i, row);
                        dst = dst.add(row_bytes);
                    }
                }
            } else {
                let copy_bytes = (w - x0).min(4) * 4;
                let copy_h = (h - y0).min(4);
                let mut tmp = [0u8; 16];
                for y in 0..copy_h {
                    let mask = unsafe {
                        _mm_loadu_si128(BC1_SHUF[block[12 + y] as usize].as_ptr() as *const __m128i)
                    };
                    let rgb = _mm_shuffle_epi8(pal, mask);
                    let r = (abits & 0xFFF) as u32;
                    abits >>= 12;
                    let amask = _mm_setr_epi32(
                        (0x0080_8080u32 | ((r & 7) << 24)) as i32,
                        (0x0080_8080u32 | (((r >> 3) & 7) << 24)) as i32,
                        (0x0080_8080u32 | (((r >> 6) & 7) << 24)) as i32,
                        (0x0080_8080u32 | (((r >> 9) & 7) << 24)) as i32,
                    );
                    let alpha = _mm_shuffle_epi8(apal, amask);
                    let row = _mm_or_si128(rgb, alpha);
                    unsafe { _mm_storeu_si128(tmp.as_mut_ptr() as *mut __m128i, row) };
                    let dst_off = (y0 + y) * row_bytes + x0 * 4;
                    rgba[dst_off..dst_off + copy_bytes].copy_from_slice(&tmp[..copy_bytes]);
                }
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn decode_bc4_ssse3(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    use std::arch::x86_64::*;
    let bx_count = w.div_ceil(4);
    let by_count = h.div_ceil(4);
    let row_bytes = w * 4;
    let dptr = rgba.as_mut_ptr();
    let alpha_ff = _mm_set1_epi32(0xFF00_0000u32 as i32);
    let mut off = 0usize;

    for by in 0..by_count {
        let y0 = by * 4;
        let full_y = y0 + 4 <= h;
        for bx in 0..bx_count {
            let block = &src[off..off + 8];
            off += 8;
            let rpal = unsafe { bc3_alpha_palette_ssse3(block[0], block[1]) };
            let mut rbits = u64::from_le_bytes(block[..8].try_into().unwrap()) >> 16;
            let x0 = bx * 4;
            if full_y && x0 + 4 <= w {
                let mut dst = unsafe { dptr.add(y0 * row_bytes + x0 * 4) };
                for _ in 0..4 {
                    let r = (rbits & 0xFFF) as u32;
                    rbits >>= 12;
                    let rmask = _mm_setr_epi32(
                        (0x8080_8000u32 | (r & 7)) as i32,
                        (0x8080_8000u32 | ((r >> 3) & 7)) as i32,
                        (0x8080_8000u32 | ((r >> 6) & 7)) as i32,
                        (0x8080_8000u32 | ((r >> 9) & 7)) as i32,
                    );
                    let row = _mm_or_si128(_mm_shuffle_epi8(rpal, rmask), alpha_ff);
                    unsafe {
                        _mm_storeu_si128(dst as *mut __m128i, row);
                        dst = dst.add(row_bytes);
                    }
                }
            } else {
                let copy_bytes = (w - x0).min(4) * 4;
                let copy_h = (h - y0).min(4);
                let mut tmp = [0u8; 16];
                for y in 0..copy_h {
                    let r = (rbits & 0xFFF) as u32;
                    rbits >>= 12;
                    let rmask = _mm_setr_epi32(
                        (0x8080_8000u32 | (r & 7)) as i32,
                        (0x8080_8000u32 | ((r >> 3) & 7)) as i32,
                        (0x8080_8000u32 | ((r >> 6) & 7)) as i32,
                        (0x8080_8000u32 | ((r >> 9) & 7)) as i32,
                    );
                    let row = _mm_or_si128(_mm_shuffle_epi8(rpal, rmask), alpha_ff);
                    unsafe { _mm_storeu_si128(tmp.as_mut_ptr() as *mut __m128i, row) };
                    let dst_off = (y0 + y) * row_bytes + x0 * 4;
                    rgba[dst_off..dst_off + copy_bytes].copy_from_slice(&tmp[..copy_bytes]);
                }
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn decode_bc5_ssse3(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    use std::arch::x86_64::*;
    let bx_count = w.div_ceil(4);
    let by_count = h.div_ceil(4);
    let row_bytes = w * 4;
    let dptr = rgba.as_mut_ptr();
    let alpha_ff = _mm_set1_epi32(0xFF00_0000u32 as i32);
    let mut off = 0usize;

    for by in 0..by_count {
        let y0 = by * 4;
        let full_y = y0 + 4 <= h;
        for bx in 0..bx_count {
            let block = &src[off..off + 16];
            off += 16;
            let rpal = unsafe { bc3_alpha_palette_ssse3(block[0], block[1]) };
            let gpal = unsafe { bc3_alpha_palette_ssse3(block[8], block[9]) };
            let mut rbits = u64::from_le_bytes(block[..8].try_into().unwrap()) >> 16;
            let mut gbits = u64::from_le_bytes(block[8..16].try_into().unwrap()) >> 16;
            let x0 = bx * 4;
            if full_y && x0 + 4 <= w {
                let mut dst = unsafe { dptr.add(y0 * row_bytes + x0 * 4) };
                for _ in 0..4 {
                    let r = (rbits & 0xFFF) as u32;
                    let g = (gbits & 0xFFF) as u32;
                    rbits >>= 12;
                    gbits >>= 12;
                    let rmask = _mm_setr_epi32(
                        (0x8080_8000u32 | (r & 7)) as i32,
                        (0x8080_8000u32 | ((r >> 3) & 7)) as i32,
                        (0x8080_8000u32 | ((r >> 6) & 7)) as i32,
                        (0x8080_8000u32 | ((r >> 9) & 7)) as i32,
                    );
                    let gmask = _mm_setr_epi32(
                        (0x8080_0080u32 | ((g & 7) << 8)) as i32,
                        (0x8080_0080u32 | (((g >> 3) & 7) << 8)) as i32,
                        (0x8080_0080u32 | (((g >> 6) & 7) << 8)) as i32,
                        (0x8080_0080u32 | (((g >> 9) & 7) << 8)) as i32,
                    );
                    let rg =
                        _mm_or_si128(_mm_shuffle_epi8(rpal, rmask), _mm_shuffle_epi8(gpal, gmask));
                    let row = _mm_or_si128(rg, alpha_ff);
                    unsafe {
                        _mm_storeu_si128(dst as *mut __m128i, row);
                        dst = dst.add(row_bytes);
                    }
                }
            } else {
                let copy_bytes = (w - x0).min(4) * 4;
                let copy_h = (h - y0).min(4);
                let mut tmp = [0u8; 16];
                for y in 0..copy_h {
                    let r = (rbits & 0xFFF) as u32;
                    let g = (gbits & 0xFFF) as u32;
                    rbits >>= 12;
                    gbits >>= 12;
                    let rmask = _mm_setr_epi32(
                        (0x8080_8000u32 | (r & 7)) as i32,
                        (0x8080_8000u32 | ((r >> 3) & 7)) as i32,
                        (0x8080_8000u32 | ((r >> 6) & 7)) as i32,
                        (0x8080_8000u32 | ((r >> 9) & 7)) as i32,
                    );
                    let gmask = _mm_setr_epi32(
                        (0x8080_0080u32 | ((g & 7) << 8)) as i32,
                        (0x8080_0080u32 | (((g >> 3) & 7) << 8)) as i32,
                        (0x8080_0080u32 | (((g >> 6) & 7) << 8)) as i32,
                        (0x8080_0080u32 | (((g >> 9) & 7) << 8)) as i32,
                    );
                    let rg =
                        _mm_or_si128(_mm_shuffle_epi8(rpal, rmask), _mm_shuffle_epi8(gpal, gmask));
                    let row = _mm_or_si128(rg, alpha_ff);
                    unsafe { _mm_storeu_si128(tmp.as_mut_ptr() as *mut __m128i, row) };
                    let dst_off = (y0 + y) * row_bytes + x0 * 4;
                    rgba[dst_off..dst_off + copy_bytes].copy_from_slice(&tmp[..copy_bytes]);
                }
            }
        }
    }
}

fn decode_bc1_scalar(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    let bx_count = w.div_ceil(4);
    let by_count = h.div_ceil(4);
    let row_bytes = w * 4;
    let mut off = 0usize;
    for by in 0..by_count {
        let y0 = by * 4;
        let copy_h = (h - y0).min(4);
        for bx in 0..bx_count {
            let block = &src[off..off + 8];
            off += 8;
            let pal = bc1_palette(block, 255);
            let x0 = bx * 4;
            let copy_w = (w - x0).min(4);
            for y in 0..copy_h {
                let mut idx = block[4 + y] as usize;
                let dst_row = (y0 + y) * row_bytes + x0 * 4;
                for x in 0..copy_w {
                    rgba[dst_row + x * 4..dst_row + x * 4 + 4]
                        .copy_from_slice(&pal[idx & 3].to_le_bytes());
                    idx >>= 2;
                }
            }
        }
    }
}

fn decode_bc2_scalar(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    let bx_count = w.div_ceil(4);
    let by_count = h.div_ceil(4);
    let row_bytes = w * 4;
    let mut off = 0usize;
    for by in 0..by_count {
        let y0 = by * 4;
        let copy_h = (h - y0).min(4);
        for bx in 0..bx_count {
            let block = &src[off..off + 16];
            off += 16;
            let pal = bc1_palette(&block[8..], 0);
            let x0 = bx * 4;
            let copy_w = (w - x0).min(4);
            for y in 0..copy_h {
                let mut idx = block[12 + y] as usize;
                let mut a_bits = u16::from_le_bytes([block[y * 2], block[y * 2 + 1]]);
                let dst_row = (y0 + y) * row_bytes + x0 * 4;
                for x in 0..copy_w {
                    let a = ((a_bits & 0xF) as u32) * 17;
                    let px = pal[idx & 3] | (a << 24);
                    rgba[dst_row + x * 4..dst_row + x * 4 + 4].copy_from_slice(&px.to_le_bytes());
                    idx >>= 2;
                    a_bits >>= 4;
                }
            }
        }
    }
}

fn decode_bc3_scalar(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    let bx_count = w.div_ceil(4);
    let by_count = h.div_ceil(4);
    let row_bytes = w * 4;
    let mut off = 0usize;
    for by in 0..by_count {
        let y0 = by * 4;
        let copy_h = (h - y0).min(4);
        for bx in 0..bx_count {
            let block = &src[off..off + 16];
            off += 16;
            let pal = bc1_palette(&block[8..], 0);
            let apal = bc3_alpha_palette_scalar(block[0], block[1]);
            let mut abits = u64::from_le_bytes(block[..8].try_into().unwrap()) >> 16;
            let x0 = bx * 4;
            let copy_w = (w - x0).min(4);
            for y in 0..copy_h {
                let mut idx = block[12 + y] as usize;
                let mut row_a = (abits & 0xFFF) as usize;
                abits >>= 12;
                let dst_row = (y0 + y) * row_bytes + x0 * 4;
                for x in 0..copy_w {
                    let px = pal[idx & 3] | ((apal[row_a & 7] as u32) << 24);
                    rgba[dst_row + x * 4..dst_row + x * 4 + 4].copy_from_slice(&px.to_le_bytes());
                    idx >>= 2;
                    row_a >>= 3;
                }
            }
        }
    }
}

fn decode_bc4_scalar(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    let bx_count = w.div_ceil(4);
    let by_count = h.div_ceil(4);
    let row_bytes = w * 4;
    let mut off = 0usize;
    for by in 0..by_count {
        let y0 = by * 4;
        let copy_h = (h - y0).min(4);
        for bx in 0..bx_count {
            let block = &src[off..off + 8];
            off += 8;
            let rpal = bc3_alpha_palette_scalar(block[0], block[1]);
            let mut rbits = u64::from_le_bytes(block[..8].try_into().unwrap()) >> 16;
            let x0 = bx * 4;
            let copy_w = (w - x0).min(4);
            for y in 0..copy_h {
                let mut row_r = (rbits & 0xFFF) as usize;
                rbits >>= 12;
                let dst_row = (y0 + y) * row_bytes + x0 * 4;
                for x in 0..copy_w {
                    rgba[dst_row + x * 4] = rpal[row_r & 7];
                    rgba[dst_row + x * 4 + 1] = 0;
                    rgba[dst_row + x * 4 + 2] = 0;
                    rgba[dst_row + x * 4 + 3] = 255;
                    row_r >>= 3;
                }
            }
        }
    }
}

fn decode_bc5_scalar(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    let bx_count = w.div_ceil(4);
    let by_count = h.div_ceil(4);
    let row_bytes = w * 4;
    let mut off = 0usize;
    for by in 0..by_count {
        let y0 = by * 4;
        let copy_h = (h - y0).min(4);
        for bx in 0..bx_count {
            let block = &src[off..off + 16];
            off += 16;
            let rpal = bc3_alpha_palette_scalar(block[0], block[1]);
            let gpal = bc3_alpha_palette_scalar(block[8], block[9]);
            let mut rbits = u64::from_le_bytes(block[..8].try_into().unwrap()) >> 16;
            let mut gbits = u64::from_le_bytes(block[8..16].try_into().unwrap()) >> 16;
            let x0 = bx * 4;
            let copy_w = (w - x0).min(4);
            for y in 0..copy_h {
                let mut row_r = (rbits & 0xFFF) as usize;
                let mut row_g = (gbits & 0xFFF) as usize;
                rbits >>= 12;
                gbits >>= 12;
                let dst_row = (y0 + y) * row_bytes + x0 * 4;
                for x in 0..copy_w {
                    rgba[dst_row + x * 4] = rpal[row_r & 7];
                    rgba[dst_row + x * 4 + 1] = gpal[row_g & 7];
                    rgba[dst_row + x * 4 + 2] = 0;
                    rgba[dst_row + x * 4 + 3] = 255;
                    row_r >>= 3;
                    row_g >>= 3;
                }
            }
        }
    }
}

fn decode_bc1_rgba(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 verified at runtime; caller verified `src` and `rgba` lengths.
        unsafe { decode_bc1_ssse3(src, w, h, rgba) };
        return;
    }
    decode_bc1_scalar(src, w, h, rgba);
}

fn decode_bc2_rgba(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 verified at runtime; caller verified `src` and `rgba` lengths.
        unsafe { decode_bc2_ssse3(src, w, h, rgba) };
        return;
    }
    decode_bc2_scalar(src, w, h, rgba);
}

fn decode_bc3_rgba(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 verified at runtime; caller verified `src` and `rgba` lengths.
        unsafe { decode_bc3_ssse3(src, w, h, rgba) };
        return;
    }
    decode_bc3_scalar(src, w, h, rgba);
}

fn decode_bc4_rgba(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 verified at runtime; caller verified `src` and `rgba` lengths.
        unsafe { decode_bc4_ssse3(src, w, h, rgba) };
        return;
    }
    decode_bc4_scalar(src, w, h, rgba);
}

fn decode_bc5_rgba(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 verified at runtime; caller verified `src` and `rgba` lengths.
        unsafe { decode_bc5_ssse3(src, w, h, rgba) };
        return;
    }
    decode_bc5_scalar(src, w, h, rgba);
}

enum Format {
    Bc(u8),
    Rgba8,
    Bgra8,
}

/// Decode a DDS to RGBA, using the first mip level no larger than `max` px.
pub fn decode_dds(name: &str, dds: &[u8], max: u32) -> Result<Texture> {
    let r = Reader::new(dds);
    ensure!(dds.starts_with(b"DDS "), "not a DDS");
    let height = r.u32_at(12)?;
    let width = r.u32_at(16)?;
    let mips = r.u32_at(28)?.max(1);
    let pf_flags = r.u32_at(80)?;
    let fourcc = r.slice(84, 4)?;
    let mut data_at = 128;
    let format = match fourcc {
        b"DXT1" => Format::Bc(1),
        b"DXT2" | b"DXT3" => Format::Bc(2),
        b"DXT4" | b"DXT5" => Format::Bc(3),
        b"ATI1" | b"BC4U" => Format::Bc(4),
        b"ATI2" | b"BC5U" => Format::Bc(5),
        b"DX10" => {
            data_at = 148;
            match r.u32_at(128)? {
                70..=72 => Format::Bc(1),
                73..=75 => Format::Bc(2),
                76..=78 => Format::Bc(3),
                79..=81 => Format::Bc(4),
                82..=84 => Format::Bc(5),
                94..=96 => Format::Bc(6),
                97..=99 => Format::Bc(7),
                27..=29 => Format::Rgba8,
                87 | 88 | 90 | 91 => Format::Bgra8,
                other => bail!("unsupported DXGI format {other}"),
            }
        }
        _ if pf_flags & 0x40 != 0 && r.u32_at(88)? == 32 => {
            if r.u32_at(92)? == 0xFF {
                Format::Rgba8
            } else {
                Format::Bgra8
            }
        }
        other => bail!(
            "unsupported DDS format {:?}",
            String::from_utf8_lossy(other)
        ),
    };
    let level_size = |w: u32, h: u32| -> usize {
        match format {
            Format::Bc(1) | Format::Bc(4) => (w.div_ceil(4) * h.div_ceil(4) * 8) as usize,
            Format::Bc(_) => (w.div_ceil(4) * h.div_ceil(4) * 16) as usize,
            _ => (w * h * 4) as usize,
        }
    };
    let (mut w, mut h) = (width.max(1), height.max(1));
    let mut offset = data_at;
    let mut level = 0;
    while level + 1 < mips && (w > max || h > max) {
        offset += level_size(w, h);
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        level += 1;
    }
    let size = level_size(w, h);
    let src = dds
        .get(offset..offset + size)
        .context("DDS data truncated")?;
    let (pw, ph) = (w as usize, h as usize);
    let mut rgba = vec![0u8; pw * ph * 4];
    match format {
        Format::Bc(1) => decode_bc1_rgba(src, pw, ph, &mut rgba),
        Format::Bc(2) => decode_bc2_rgba(src, pw, ph, &mut rgba),
        Format::Bc(3) => decode_bc3_rgba(src, pw, ph, &mut rgba),
        Format::Bc(4) => decode_bc4_rgba(src, pw, ph, &mut rgba),
        Format::Bc(5) => decode_bc5_rgba(src, pw, ph, &mut rgba),
        Format::Bc(n) => {
            scratch_streaming(|arena| -> Result<()> {
                let padded = (w.div_ceil(4) * 4 * h.div_ceil(4) * 4) as usize;
                let pixels = arena.alloc_slice_zeroed::<u32>(padded);
                let result = if n == 6 {
                    texture2ddecoder::decode_bc6_unsigned(src, pw, ph, pixels)
                } else {
                    texture2ddecoder::decode_bc7(src, pw, ph, pixels)
                };
                result.map_err(|e| anyhow::anyhow!("decode {name}: {e}"))?;
                swizzle_u32_bgra_to_rgba(&pixels[..pw * ph], &mut rgba);
                Ok(())
            })?;
        }
        Format::Rgba8 => rgba.copy_from_slice(&src[..pw * ph * 4]),
        Format::Bgra8 => swizzle_bgra_to_rgba(&src[..pw * ph * 4], &mut rgba),
    }
    Ok(Texture {
        name: name.to_owned(),
        width: w,
        height: h,
        rgba,
    })
}

/// Every sampler of a MATBIN: `(kind, texture path)`.
pub fn matbin_samplers(data: &[u8]) -> Vec<(String, String)> {
    let r = Reader::new(data);
    let mut out = Vec::new();
    if !data.starts_with(b"MAB\0") {
        return out;
    }
    let (Ok(params), Ok(samplers)) = (r.u32_at(0x1C), r.u32_at(0x20)) else {
        return out;
    };
    let mut at = 0x38 + params as usize * 0x28;
    for _ in 0..(samplers as usize).min(64) {
        let (Ok(k), Ok(p)) = (r.u64_at(at), r.u64_at(at + 8)) else {
            break;
        };
        out.push((
            r.utf16_at(k as usize).unwrap_or_default(),
            r.utf16_at(p as usize).unwrap_or_default(),
        ));
        at += 0x30;
    }
    out
}

/// The albedo texture of an Elden Ring MATBIN (`MAB\0`): the base name of
/// its first `...AlbedoMap` sampler with a path. Layout follows SoulsFormats.
pub fn matbin_albedo(data: &[u8]) -> Option<String> {
    let r = Reader::new(data);
    if !data.starts_with(b"MAB\0") {
        return None;
    }
    let params = r.u32_at(0x1C).ok()? as usize;
    let samplers = r.u32_at(0x20).ok()? as usize;
    let mut at = 0x38 + params * 0x28;
    for _ in 0..samplers.min(64) {
        let k_off = r.u64_at(at).ok()? as usize;
        let p_off = r.u64_at(at + 8).ok()? as usize;
        at += 0x30;
        let Ok(raw_kind) = r.utf16_bytes_at(k_off) else {
            continue;
        };
        if !utf16le_contains_ascii(raw_kind, b"AlbedoMap") {
            continue;
        }
        let Ok(raw_path) = r.utf16_bytes_at(p_off) else {
            continue;
        };
        if raw_path.is_empty() {
            continue;
        }
        let path = decode_utf16le(raw_path);
        let base = path.rsplit(['\\', '/']).next().unwrap_or(&path);
        let base = base
            .rsplit_once('.')
            .map(|(b, _)| b)
            .unwrap_or(base)
            .to_lowercase();
        return Some(base);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_dds_fourcc(fourcc: &[u8; 4], w: u32, h: u32, payload: &[u8]) -> Vec<u8> {
        let mut dds = vec![0u8; 128 + payload.len()];
        dds[0..4].copy_from_slice(b"DDS ");
        dds[12..16].copy_from_slice(&h.to_le_bytes());
        dds[16..20].copy_from_slice(&w.to_le_bytes());
        dds[28..32].copy_from_slice(&1u32.to_le_bytes());
        dds[84..88].copy_from_slice(fourcc);
        dds[128..].copy_from_slice(payload);
        dds
    }

    fn make_dds_dx10(dxgi: u32, w: u32, h: u32, payload: &[u8]) -> Vec<u8> {
        let mut dds = vec![0u8; 148 + payload.len()];
        dds[0..4].copy_from_slice(b"DDS ");
        dds[12..16].copy_from_slice(&h.to_le_bytes());
        dds[16..20].copy_from_slice(&w.to_le_bytes());
        dds[28..32].copy_from_slice(&1u32.to_le_bytes());
        dds[84..88].copy_from_slice(b"DX10");
        dds[128..132].copy_from_slice(&dxgi.to_le_bytes());
        dds[148..].copy_from_slice(payload);
        dds
    }

    fn ref_swizzle(pixels: &[u32], count: usize) -> Vec<u8> {
        let mut out = vec![0u8; count * 4];
        for (i, p) in pixels.iter().take(count).enumerate() {
            let [b, g, r, a] = p.to_le_bytes();
            out[i * 4..i * 4 + 4].copy_from_slice(&[r, g, b, a]);
        }
        out
    }

    fn synthetic_blocks(count: usize, block_size: usize) -> Vec<u8> {
        // Deterministic pseudo-random blocks covering both q0>q1 / q0<=q1 and a0>a1 / a0<=a1.
        let mut out = vec![0u8; count * block_size];
        let mut state = 0x1234_5678u32;
        for (i, byte) in out.iter_mut().enumerate() {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            *byte = (state >> 24) as u8;
            // Force a mix of equal/less/greater endpoints on block boundaries.
            if (i / block_size).is_multiple_of(3) {
                if i.is_multiple_of(block_size) {
                    *byte = 0x10;
                } else if i % block_size == 1 {
                    *byte = 0xF0;
                }
            }
        }
        out
    }

    #[test]
    fn bc1_through_bc5_are_bit_exact_with_texture2ddecoder() {
        for &(w, h) in &[(16u32, 12u32), (7, 5), (3, 3), (20, 8)] {
            let blocks = (w.div_ceil(4) * h.div_ceil(4)) as usize;
            let (pw, ph) = (w as usize, h as usize);
            let padded = (w.div_ceil(4) * 4 * h.div_ceil(4) * 4) as usize;

            // BC1 (with 1-bit punch-through alpha, matching BC1_UNORM / DXT1a)
            let data8 = synthetic_blocks(blocks, 8);
            let mut ref_px = vec![0u32; padded];
            texture2ddecoder::decode_bc1a(&data8, pw, ph, &mut ref_px).unwrap();
            let tex = decode_dds("bc1", &make_dds_fourcc(b"DXT1", w, h, &data8), 1024).unwrap();
            assert_eq!(tex.rgba, ref_swizzle(&ref_px, pw * ph), "BC1 {w}x{h}");

            // BC2
            let data16 = synthetic_blocks(blocks, 16);
            ref_px.fill(0);
            texture2ddecoder::decode_bc2(&data16, pw, ph, &mut ref_px).unwrap();
            let tex = decode_dds("bc2", &make_dds_fourcc(b"DXT3", w, h, &data16), 1024).unwrap();
            assert_eq!(tex.rgba, ref_swizzle(&ref_px, pw * ph), "BC2 {w}x{h}");

            // BC3
            ref_px.fill(0);
            texture2ddecoder::decode_bc3(&data16, pw, ph, &mut ref_px).unwrap();
            let tex = decode_dds("bc3", &make_dds_fourcc(b"DXT5", w, h, &data16), 1024).unwrap();
            assert_eq!(tex.rgba, ref_swizzle(&ref_px, pw * ph), "BC3 {w}x{h}");

            // BC4
            ref_px.fill(0);
            texture2ddecoder::decode_bc4(&data8, pw, ph, &mut ref_px).unwrap();
            let tex = decode_dds("bc4", &make_dds_fourcc(b"ATI1", w, h, &data8), 1024).unwrap();
            assert_eq!(tex.rgba, ref_swizzle(&ref_px, pw * ph), "BC4 {w}x{h}");

            // BC5
            ref_px.fill(0);
            texture2ddecoder::decode_bc5(&data16, pw, ph, &mut ref_px).unwrap();
            let tex = decode_dds("bc5", &make_dds_fourcc(b"ATI2", w, h, &data16), 1024).unwrap();
            assert_eq!(tex.rgba, ref_swizzle(&ref_px, pw * ph), "BC5 {w}x{h}");

            // BC7 (scratch_streaming + SIMD swizzle)
            ref_px.fill(0);
            texture2ddecoder::decode_bc7(&data16, pw, ph, &mut ref_px).unwrap();
            let tex = decode_dds("bc7", &make_dds_dx10(98, w, h, &data16), 1024).unwrap();
            assert_eq!(tex.rgba, ref_swizzle(&ref_px, pw * ph), "BC7 {w}x{h}");
        }
    }

    #[test]
    fn rgba8_and_bgra8_simd_swizzle() {
        // 19x3 = 57 pixels (exercises AVX2 8-px, SSSE3 4-px, and scalar tail).
        let (w, h) = (19u32, 3u32);
        let mut src = Vec::with_capacity((w * h * 4) as usize);
        for i in 0..(w * h) {
            src.extend_from_slice(&[
                (i * 3) as u8,
                (i * 7 + 1) as u8,
                (i * 11 + 2) as u8,
                (i * 13 + 3) as u8,
            ]);
        }
        let rgba_tex = decode_dds("rgba", &make_dds_dx10(28, w, h, &src), 1024).unwrap();
        assert_eq!(rgba_tex.rgba, src);

        let bgra_tex = decode_dds("bgra", &make_dds_dx10(87, w, h, &src), 1024).unwrap();
        let expected: Vec<u8> = src
            .chunks_exact(4)
            .flat_map(|c| [c[2], c[1], c[0], c[3]])
            .collect();
        assert_eq!(bgra_tex.rgba, expected);
    }

    #[test]
    fn texture_sample_wraps_without_division() {
        let tex = Texture {
            name: "t".into(),
            width: 2,
            height: 2,
            rgba: vec![
                10, 0, 0, 255, 20, 0, 0, 255, // row 0
                30, 0, 0, 255, 40, 0, 0, 255, // row 1
            ],
        };
        assert_eq!(tex.sample(0.1, 0.1), [10, 0, 0, 255]);
        assert_eq!(tex.sample(0.75, 0.1), [20, 0, 0, 255]);
        assert_eq!(tex.sample(1.1, 1.75), [30, 0, 0, 255]);
        assert_eq!(tex.sample(-0.25, -0.25), [40, 0, 0, 255]);
        assert_eq!(tex.sample(0.9999999, 0.9999999), [40, 0, 0, 255]);
    }

    #[test]
    fn matbin_albedo_finds_first_albedo_without_decoding_others() {
        let mut data = vec![0u8; 0x38 + 3 * 0x30];
        data[0..4].copy_from_slice(b"MAB\0");
        data[0x1C..0x20].copy_from_slice(&0u32.to_le_bytes()); // 0 params
        data[0x20..0x24].copy_from_slice(&3u32.to_le_bytes()); // 3 samplers

        let mut push_utf16 = |s: &str| -> u64 {
            let off = data.len() as u64;
            for u in s.encode_utf16() {
                data.extend_from_slice(&u.to_le_bytes());
            }
            data.extend_from_slice(&[0, 0]);
            off
        };

        let k0 = push_utf16("g_NormalMap");
        let p0 = push_utf16("N:\\tex\\c2240_n.tif");
        let k1 = push_utf16("g_DiffuseAlbedoMap");
        let p1 = push_utf16("N:\\tex\\C2240_A.tif");
        let k2 = push_utf16("g_AlbedoMap_1");
        let p2 = push_utf16("N:\\tex\\detail_a.tif");

        for (i, (k, p)) in [(k0, p0), (k1, p1), (k2, p2)].into_iter().enumerate() {
            let at = 0x38 + i * 0x30;
            data[at..at + 8].copy_from_slice(&k.to_le_bytes());
            data[at + 8..at + 16].copy_from_slice(&p.to_le_bytes());
        }

        assert_eq!(matbin_albedo(&data).as_deref(), Some("c2240_a"));
    }

    #[test]
    fn tpf_and_tpf_first_read_uncompressed_and_dcx() {
        let mut buf = vec![0u8; 0x10 + 2 * 20];
        buf[0..4].copy_from_slice(b"TPF\0");
        buf[8..12].copy_from_slice(&2u32.to_le_bytes()); // 2 entries
        buf[0x0C] = 0; // PC
        buf[0x0E] = 0; // Shift-JIS / ASCII

        let n0 = buf.len() as u32;
        buf.extend_from_slice(b"first_tex\0");
        let n1 = buf.len() as u32;
        buf.extend_from_slice(b"second_tex\0");
        let d0 = buf.len() as u32;
        buf.extend_from_slice(b"DDS payload0");
        let d1 = buf.len() as u32;
        buf.extend_from_slice(b"DDS payload1!");

        let write_entry = |b: &mut [u8], idx: usize, off: u32, sz: u32, name: u32| {
            let at = 0x10 + idx * 20;
            b[at..at + 4].copy_from_slice(&off.to_le_bytes());
            b[at + 4..at + 8].copy_from_slice(&sz.to_le_bytes());
            b[at + 12..at + 16].copy_from_slice(&name.to_le_bytes());
        };
        write_entry(&mut buf, 0, d0, 12, n0);
        write_entry(&mut buf, 1, d1, 13, n1);

        let all = tpf(&buf).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].0, "first_tex");
        assert_eq!(all[0].1, b"DDS payload0");
        assert_eq!(all[1].0, "second_tex");
        assert_eq!(all[1].1, b"DDS payload1!");

        let first = tpf_first(&buf).unwrap().unwrap();
        assert_eq!(first.0, "first_tex");
        assert_eq!(first.1, b"DDS payload0");

        let packed = veyveytool_formats::dcx::compress_dflt(&buf);
        let first_dcx = tpf_first(&packed).unwrap().unwrap();
        assert_eq!(first_dcx, first);
    }

    #[test]
    fn bc1_punch_through_alpha_decodes_index_3_as_transparent() {
        // q0 <= q1 selects 1-bit punch-through alpha mode in BC1/DXT1:
        // indices 0, 1, 2 are opaque (a=255) and index 3 is transparent black (0,0,0,0).
        let mut block = [0u8; 8];
        // q0 = 0x001F (blue), q1 = 0xF800 (red) -> q0 <= q1
        block[0..2].copy_from_slice(&0x001Fu16.to_le_bytes());
        block[2..4].copy_from_slice(&0xF800u16.to_le_bytes());
        // Row 0: pixels 0,1,2,3 -> indices 0, 1, 2, 3 = 0b11_10_01_00 = 0xE4
        block[4] = 0xE4;
        block[5] = 0xFF; // all transparent
        block[6] = 0x00; // all c0 (opaque)
        block[7] = 0xE4;
        let tex = decode_dds("dxt1a", &make_dds_fourcc(b"DXT1", 4, 4, &block), 64).unwrap();
        assert_eq!(tex.rgba[3], 255, "index 0 must be opaque");
        assert_eq!(tex.rgba[7], 255, "index 1 must be opaque");
        assert_eq!(tex.rgba[11], 255, "index 2 must be opaque");
        assert_eq!(
            &tex.rgba[12..16],
            &[0, 0, 0, 0],
            "index 3 must be transparent black"
        );
        // Row 1 (bytes 16..32) must be fully transparent.
        assert!(tex.rgba[16..32].iter().all(|&b| b == 0));
    }
}
