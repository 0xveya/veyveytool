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
pub(super) fn swizzle_bgra_to_rgba(src: &[u8], dst: &mut [u8]) {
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
pub(super) fn swizzle_u32_bgra_to_rgba(pixels: &[u32], dst: &mut [u8]) {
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

pub(super) fn decode_bc1_rgba(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 verified at runtime; caller verified `src` and `rgba` lengths.
        unsafe { decode_bc1_ssse3(src, w, h, rgba) };
        return;
    }
    decode_bc1_scalar(src, w, h, rgba);
}

pub(super) fn decode_bc2_rgba(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 verified at runtime; caller verified `src` and `rgba` lengths.
        unsafe { decode_bc2_ssse3(src, w, h, rgba) };
        return;
    }
    decode_bc2_scalar(src, w, h, rgba);
}

pub(super) fn decode_bc3_rgba(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 verified at runtime; caller verified `src` and `rgba` lengths.
        unsafe { decode_bc3_ssse3(src, w, h, rgba) };
        return;
    }
    decode_bc3_scalar(src, w, h, rgba);
}

pub(super) fn decode_bc4_rgba(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 verified at runtime; caller verified `src` and `rgba` lengths.
        unsafe { decode_bc4_ssse3(src, w, h, rgba) };
        return;
    }
    decode_bc4_scalar(src, w, h, rgba);
}

pub(super) fn decode_bc5_rgba(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 verified at runtime; caller verified `src` and `rgba` lengths.
        unsafe { decode_bc5_ssse3(src, w, h, rgba) };
        return;
    }
    decode_bc5_scalar(src, w, h, rgba);
}
