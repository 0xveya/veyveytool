use super::*;

#[inline]
fn decode_positions(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    let mut base = offset;
    for v in verts.iter_mut() {
        // SAFETY: caller verified `buf.len() >= verts.len() * stride` and `offset + 12 <= stride`.
        #[cfg(target_endian = "little")]
        unsafe {
            let p = buf.as_ptr().add(base) as *const f32;
            v.position = Vec3::new(
                p.read_unaligned(),
                p.add(1).read_unaligned(),
                p.add(2).read_unaligned(),
            );
        }
        #[cfg(not(target_endian = "little"))]
        {
            v.position = Vec3::new(
                read_f32_le(buf, base),
                read_f32_le(buf, base + 4),
                read_f32_le(buf, base + 8),
            );
        }
        base += stride;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.1")]
unsafe fn decode_weights_i8_sse41(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    use std::arch::x86_64::*;
    let div = _mm_set1_ps(127.0);
    let ptr = buf.as_ptr();
    let mut base = offset;
    for v in verts.iter_mut() {
        let raw = unsafe { std::ptr::read_unaligned(ptr.add(base) as *const i32) };
        let ints = _mm_cvtepi8_epi32(_mm_cvtsi32_si128(raw));
        let floats = _mm_div_ps(_mm_cvtepi32_ps(ints), div);
        unsafe { _mm_storeu_ps(v.weights.as_mut_ptr(), floats) };
        base += stride;
    }
}

#[inline]
fn decode_weights_i8(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("sse4.1") {
        // SAFETY: SSE4.1 verified at runtime; bounds checked by caller.
        unsafe { decode_weights_i8_sse41(buf, stride, offset, verts) };
        return;
    }
    let mut base = offset;
    for v in verts.iter_mut() {
        v.weights = [
            buf[base] as i8 as f32 / 127.0,
            buf[base + 1] as i8 as f32 / 127.0,
            buf[base + 2] as i8 as f32 / 127.0,
            buf[base + 3] as i8 as f32 / 127.0,
        ];
        base += stride;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.1")]
unsafe fn decode_weights_u8_sse41(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    use std::arch::x86_64::*;
    let div = _mm_set1_ps(255.0);
    let ptr = buf.as_ptr();
    let mut base = offset;
    for v in verts.iter_mut() {
        let raw = unsafe { std::ptr::read_unaligned(ptr.add(base) as *const i32) };
        let ints = _mm_cvtepu8_epi32(_mm_cvtsi32_si128(raw));
        let floats = _mm_div_ps(_mm_cvtepi32_ps(ints), div);
        unsafe { _mm_storeu_ps(v.weights.as_mut_ptr(), floats) };
        base += stride;
    }
}

#[inline]
pub(super) fn decode_weights_u8(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("sse4.1") {
        // SAFETY: SSE4.1 verified at runtime; bounds checked by caller.
        unsafe { decode_weights_u8_sse41(buf, stride, offset, verts) };
        return;
    }
    let mut base = offset;
    for v in verts.iter_mut() {
        v.weights = [
            buf[base] as f32 / 255.0,
            buf[base + 1] as f32 / 255.0,
            buf[base + 2] as f32 / 255.0,
            buf[base + 3] as f32 / 255.0,
        ];
        base += stride;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.1")]
unsafe fn decode_weights_i16_sse41(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    use std::arch::x86_64::*;
    let div = _mm_set1_ps(32767.0);
    let ptr = buf.as_ptr();
    let mut base = offset;
    for v in verts.iter_mut() {
        let raw = unsafe { _mm_loadl_epi64(ptr.add(base) as *const __m128i) };
        let ints = _mm_cvtepi16_epi32(raw);
        let floats = _mm_div_ps(_mm_cvtepi32_ps(ints), div);
        unsafe { _mm_storeu_ps(v.weights.as_mut_ptr(), floats) };
        base += stride;
    }
}

#[inline]
pub(super) fn decode_weights_i16(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("sse4.1") {
        // SAFETY: SSE4.1 verified at runtime; bounds checked by caller.
        unsafe { decode_weights_i16_sse41(buf, stride, offset, verts) };
        return;
    }
    let mut base = offset;
    for v in verts.iter_mut() {
        v.weights = [
            read_i16_le(buf, base) as f32 / 32767.0,
            read_i16_le(buf, base + 2) as f32 / 32767.0,
            read_i16_le(buf, base + 4) as f32 / 32767.0,
            read_i16_le(buf, base + 6) as f32 / 32767.0,
        ];
        base += stride;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.1")]
unsafe fn decode_bones_u8_sse41(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    use std::arch::x86_64::*;
    let ptr = buf.as_ptr();
    let mut base = offset;
    for v in verts.iter_mut() {
        let raw = unsafe { std::ptr::read_unaligned(ptr.add(base) as *const i32) };
        let wide = _mm_cvtepu8_epi16(_mm_cvtsi32_si128(raw));
        unsafe { _mm_storel_epi64(v.bones.as_mut_ptr() as *mut __m128i, wide) };
        base += stride;
    }
}

#[inline]
fn decode_bones_u8(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("sse4.1") {
        // SAFETY: SSE4.1 verified at runtime; bounds checked by caller.
        unsafe { decode_bones_u8_sse41(buf, stride, offset, verts) };
        return;
    }
    let mut base = offset;
    for v in verts.iter_mut() {
        v.bones = [
            buf[base] as u16,
            buf[base + 1] as u16,
            buf[base + 2] as u16,
            buf[base + 3] as u16,
        ];
        base += stride;
    }
}

#[inline]
fn decode_bones_u16(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    let mut base = offset;
    for v in verts.iter_mut() {
        #[cfg(target_endian = "little")]
        unsafe {
            let p = buf.as_ptr().add(base) as *const [u16; 4];
            v.bones = p.read_unaligned();
        }
        #[cfg(not(target_endian = "little"))]
        {
            v.bones = [
                read_u16_le(buf, base),
                read_u16_le(buf, base + 2),
                read_u16_le(buf, base + 4),
                read_u16_le(buf, base + 6),
            ];
        }
        base += stride;
    }
}

#[inline]
fn decode_uv_f32(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    let mut base = offset;
    for v in verts.iter_mut() {
        #[cfg(target_endian = "little")]
        unsafe {
            let p = buf.as_ptr().add(base) as *const [f32; 2];
            v.uv = p.read_unaligned();
        }
        #[cfg(not(target_endian = "little"))]
        {
            v.uv = [read_f32_le(buf, base), read_f32_le(buf, base + 4)];
        }
        base += stride;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.1")]
unsafe fn decode_uv_i16_sse41(
    buf: &[u8],
    stride: usize,
    offset: usize,
    inv_uv_factor: f32,
    verts: &mut [Vertex],
) {
    use std::arch::x86_64::*;
    // `uv_factor` is 1024.0 or 2048.0 (exact powers of two), so multiplying by
    // `inv_uv_factor` is bit-identical to dividing by `uv_factor`.
    let scale = _mm_set1_ps(inv_uv_factor);
    let ptr = buf.as_ptr();
    let mut base = offset;
    let mut i = 0usize;
    let n = verts.len();
    while i + 2 <= n {
        let a = unsafe { std::ptr::read_unaligned(ptr.add(base) as *const u32) };
        let b = unsafe { std::ptr::read_unaligned(ptr.add(base + stride) as *const u32) };
        let packed = (a as u64) | ((b as u64) << 32);
        let ints = _mm_cvtepi16_epi32(_mm_cvtsi64_si128(packed as i64));
        let floats = _mm_mul_ps(_mm_cvtepi32_ps(ints), scale);
        let lo = _mm_cvtsi128_si64(_mm_castps_si128(floats)) as u64;
        let hi = _mm_extract_epi64::<1>(_mm_castps_si128(floats)) as u64;
        unsafe {
            std::ptr::write_unaligned(verts[i].uv.as_mut_ptr() as *mut u64, lo);
            std::ptr::write_unaligned(verts[i + 1].uv.as_mut_ptr() as *mut u64, hi);
        }
        base += stride * 2;
        i += 2;
    }
    if i < n {
        verts[i].uv = [
            read_i16_le(buf, base) as f32 * inv_uv_factor,
            read_i16_le(buf, base + 2) as f32 * inv_uv_factor,
        ];
    }
}

#[inline]
fn decode_uv_i16(
    buf: &[u8],
    stride: usize,
    offset: usize,
    inv_uv_factor: f32,
    verts: &mut [Vertex],
) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("sse4.1") {
        // SAFETY: SSE4.1 verified at runtime; bounds checked by caller.
        unsafe { decode_uv_i16_sse41(buf, stride, offset, inv_uv_factor, verts) };
        return;
    }
    let mut base = offset;
    for v in verts.iter_mut() {
        v.uv = [
            read_i16_le(buf, base) as f32 * inv_uv_factor,
            read_i16_le(buf, base + 2) as f32 * inv_uv_factor,
        ];
        base += stride;
    }
}

#[inline]
pub(super) fn decode_normal_w(
    buf: &[u8],
    stride: usize,
    offset: usize,
    kind: u32,
    normal_w: &mut [i32],
) {
    let mut base = offset;
    match kind {
        0x03 => {
            for slot in normal_w.iter_mut() {
                *slot = read_f32_le(buf, base + 12) as i32;
                base += stride;
            }
        }
        0x10 | 0x11 | 0x13 | 0x2F => {
            for slot in normal_w.iter_mut() {
                *slot = buf[base + 3] as i32;
                base += stride;
            }
        }
        0x12 => {
            for slot in normal_w.iter_mut() {
                *slot = buf[base] as i32;
                base += stride;
            }
        }
        0x1A | 0x2E => {
            for slot in normal_w.iter_mut() {
                *slot = read_i16_le(buf, base + 6) as i32;
                base += stride;
            }
        }
        _ => {}
    }
}

/// Decodes one vertex buffer into `verts[..n]` (and optionally `normal_w[..n]`)
/// in L1-cache-friendly blocks with `match (semantic, kind)` hoisted out of the
/// per-vertex loop.
#[allow(clippy::too_many_arguments)]
pub(super) fn decode_vertex_buffer(
    buf_data: &[u8],
    stride: usize,
    n: usize,
    layout: &[Member],
    uv_filled: usize,
    inv_uv_factor: f32,
    verts: &mut [Vertex],
    mut normal_w: Option<&mut [i32]>,
) -> usize {
    const BLOCK: usize = 256;
    let first_uv = if uv_filled < n {
        layout.iter().position(|m| m.semantic == 5)
    } else {
        None
    };

    let mut start = 0usize;
    while start < n {
        let end = (start + BLOCK).min(n);
        let block_buf = &buf_data[start * stride..end * stride];
        let block_verts = &mut verts[start..end];
        for (mem_idx, mem) in layout.iter().enumerate() {
            match (mem.semantic, mem.kind) {
                (0, 0x02 | 0x03) => decode_positions(block_buf, stride, mem.offset, block_verts),
                (1, 0x10) => decode_weights_i8(block_buf, stride, mem.offset, block_verts),
                (1, 0x13) => decode_weights_u8(block_buf, stride, mem.offset, block_verts),
                (1, 0x16 | 0x1A) => decode_weights_i16(block_buf, stride, mem.offset, block_verts),
                (2, 0x11 | 0x2F) => decode_bones_u8(block_buf, stride, mem.offset, block_verts),
                (2, 0x18) => decode_bones_u16(block_buf, stride, mem.offset, block_verts),
                (5, kind) if first_uv == Some(mem_idx) && end > uv_filled => {
                    let local_start = uv_filled.saturating_sub(start);
                    let uv_buf = &block_buf[local_start * stride..];
                    let uv_verts = &mut block_verts[local_start..];
                    match kind {
                        0x01..=0x03 => decode_uv_f32(uv_buf, stride, mem.offset, uv_verts),
                        _ => decode_uv_i16(uv_buf, stride, mem.offset, inv_uv_factor, uv_verts),
                    }
                }
                (3, kind) => {
                    if let Some(nw) = normal_w.as_deref_mut() {
                        decode_normal_w(block_buf, stride, mem.offset, kind, &mut nw[start..end]);
                    }
                }
                _ => {}
            }
        }
        start = end;
    }

    if first_uv.is_some() {
        uv_filled.max(n)
    } else {
        uv_filled
    }
}

// ---- SIMD + zero-temp-Vec index/triangle decoders ----

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn decode_tris_list_u16_avx2(
    idx_bytes: &[u8],
    idx_count: usize,
    vert_count: usize,
    triangles: &mut Vec<[u32; 3]>,
) {
    use std::arch::x86_64::*;
    let tri_total = idx_count / 3;
    let ptr = idx_bytes.as_ptr();
    let mut t = 0usize;

    if vert_count > 0xFFFF {
        // Every u16 is guaranteed < vert_count: widen 8 triangles (24 u16) per iteration.
        let bulk = tri_total / 8 * 8;
        let base_len = triangles.len();
        triangles.reserve(bulk);
        let mut dst = unsafe { triangles.as_mut_ptr().add(base_len) as *mut u32 };
        while t < bulk {
            let p = unsafe { ptr.add(t * 6) };
            let a = _mm256_cvtepu16_epi32(unsafe { _mm_loadu_si128(p as *const __m128i) });
            let b = _mm256_cvtepu16_epi32(unsafe { _mm_loadu_si128(p.add(16) as *const __m128i) });
            let c = _mm256_cvtepu16_epi32(unsafe { _mm_loadu_si128(p.add(32) as *const __m128i) });
            unsafe {
                _mm256_storeu_si256(dst as *mut __m256i, a);
                _mm256_storeu_si256(dst.add(8) as *mut __m256i, b);
                _mm256_storeu_si256(dst.add(16) as *mut __m256i, c);
                dst = dst.add(24);
            }
            t += 8;
        }
        // SAFETY: `bulk` initialized `[u32; 3]` elements were written into reserved capacity.
        unsafe { triangles.set_len(base_len + bulk) };
    } else if vert_count > 0 {
        let limit_i32 = _mm256_set1_epi32(vert_count as i32);
        while t + 8 <= tri_total {
            let p = unsafe { ptr.add(t * 6) };
            let a = _mm256_cvtepu16_epi32(unsafe { _mm_loadu_si128(p as *const __m128i) });
            let b = _mm256_cvtepu16_epi32(unsafe { _mm_loadu_si128(p.add(16) as *const __m128i) });
            let c = _mm256_cvtepu16_epi32(unsafe { _mm_loadu_si128(p.add(32) as *const __m128i) });
            // Since u16 values in i32 lanes are in 0..=65535 and limit_i32 <= 65535, signed `>`
            // checks `limit_i32 > val`, i.e., `val < vert_count`.
            let ok_a = _mm256_cmpgt_epi32(limit_i32, a);
            let ok_b = _mm256_cmpgt_epi32(limit_i32, b);
            let ok_c = _mm256_cmpgt_epi32(limit_i32, c);
            let all_ok = _mm256_and_si256(_mm256_and_si256(ok_a, ok_b), ok_c);
            if _mm256_movemask_epi8(all_ok) == -1i32 {
                let len = triangles.len();
                triangles.reserve(8);
                let dst = unsafe { triangles.as_mut_ptr().add(len) as *mut u32 };
                unsafe {
                    _mm256_storeu_si256(dst as *mut __m256i, a);
                    _mm256_storeu_si256(dst.add(8) as *mut __m256i, b);
                    _mm256_storeu_si256(dst.add(16) as *mut __m256i, c);
                    triangles.set_len(len + 8);
                }
            } else {
                for k in 0..8 {
                    let off = (t + k) * 6;
                    let i0 = read_u16_le(idx_bytes, off) as u32;
                    let i1 = read_u16_le(idx_bytes, off + 2) as u32;
                    let i2 = read_u16_le(idx_bytes, off + 4) as u32;
                    if (i0 as usize) < vert_count
                        && (i1 as usize) < vert_count
                        && (i2 as usize) < vert_count
                    {
                        triangles.push([i0, i1, i2]);
                    }
                }
            }
            t += 8;
        }
    }

    while t < tri_total {
        let off = t * 6;
        let i0 = read_u16_le(idx_bytes, off) as u32;
        let i1 = read_u16_le(idx_bytes, off + 2) as u32;
        let i2 = read_u16_le(idx_bytes, off + 4) as u32;
        if (i0 as usize) < vert_count && (i1 as usize) < vert_count && (i2 as usize) < vert_count {
            triangles.push([i0, i1, i2]);
        }
        t += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn decode_tris_strip_u16_avx2(
    idx_bytes: &[u8],
    idx_count: usize,
    vert_count: usize,
    triangles: &mut Vec<[u32; 3]>,
) {
    use std::arch::x86_64::*;
    if idx_count < 3 {
        return;
    }
    let restart = vert_count < 0xFFFF;
    let mut i0 = read_u16_le(idx_bytes, 0) as u32;
    let mut i1 = read_u16_le(idx_bytes, 2) as u32;
    let mut flip = false;

    let ptr = idx_bytes.as_ptr();
    let restart_vec = _mm256_set1_epi16(-1i16);
    let limit_i32 = _mm256_set1_epi32(vert_count.min(0x10000) as i32);
    let mut idx = 2usize;
    let mut wide = [0u32; 16];

    while idx + 16 <= idx_count {
        let raw16 = unsafe { _mm256_loadu_si256(ptr.add(idx * 2) as *const __m256i) };
        let lo = _mm256_cvtepu16_epi32(_mm256_castsi256_si128(raw16));
        let hi = _mm256_cvtepu16_epi32(_mm256_extracti128_si256::<1>(raw16));
        unsafe {
            _mm256_storeu_si256(wide.as_mut_ptr() as *mut __m256i, lo);
            _mm256_storeu_si256(wide.as_mut_ptr().add(8) as *mut __m256i, hi);
        }

        let has_restart =
            restart && _mm256_movemask_epi8(_mm256_cmpeq_epi16(raw16, restart_vec)) != 0;
        let all_in_bounds = if vert_count > 0xFFFF {
            true
        } else {
            let ok = _mm256_and_si256(
                _mm256_cmpgt_epi32(limit_i32, lo),
                _mm256_cmpgt_epi32(limit_i32, hi),
            );
            _mm256_movemask_epi8(ok) == -1i32
        };

        let prev_clean = (i0 as usize) < vert_count
            && (i1 as usize) < vert_count
            && (!restart || (i0 != 0xFFFF && i1 != 0xFFFF));

        if !has_restart && all_in_bounds && prev_clean {
            for &i2 in &wide {
                if i0 != i1 && i1 != i2 && i0 != i2 {
                    triangles.push(if flip { [i2, i1, i0] } else { [i0, i1, i2] });
                }
                flip = !flip;
                i0 = i1;
                i1 = i2;
            }
        } else {
            for &i2 in &wide {
                if restart && (i0 == 0xFFFF || i1 == 0xFFFF || i2 == 0xFFFF) {
                    flip = false;
                } else {
                    if i0 != i1
                        && i1 != i2
                        && i0 != i2
                        && (i0 as usize) < vert_count
                        && (i1 as usize) < vert_count
                        && (i2 as usize) < vert_count
                    {
                        triangles.push(if flip { [i2, i1, i0] } else { [i0, i1, i2] });
                    }
                    flip = !flip;
                }
                i0 = i1;
                i1 = i2;
            }
        }
        idx += 16;
    }

    while idx < idx_count {
        let i2 = read_u16_le(idx_bytes, idx * 2) as u32;
        if restart && (i0 == 0xFFFF || i1 == 0xFFFF || i2 == 0xFFFF) {
            flip = false;
        } else {
            if i0 != i1
                && i1 != i2
                && i0 != i2
                && (i0 as usize) < vert_count
                && (i1 as usize) < vert_count
                && (i2 as usize) < vert_count
            {
                triangles.push(if flip { [i2, i1, i0] } else { [i0, i1, i2] });
            }
            flip = !flip;
        }
        i0 = i1;
        i1 = i2;
        idx += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
unsafe fn decode_tris_list_u16_avx512(
    idx_bytes: &[u8],
    idx_count: usize,
    vert_count: usize,
    triangles: &mut Vec<[u32; 3]>,
) {
    use std::arch::x86_64::*;
    let tri_total = idx_count / 3;
    let ptr = idx_bytes.as_ptr();
    let mut t = 0usize;
    if vert_count > 0xFFFF {
        let bulk = tri_total & !15;
        let base_len = triangles.len();
        triangles.reserve(bulk);
        let mut dst = unsafe { triangles.as_mut_ptr().add(base_len) as *mut u32 };
        // 16 triangles = 48 u16 indices = 96 bytes = 3 x 16-wide u16->u32 widens!
        while t + 16 <= tri_total {
            let p = unsafe { ptr.add(t * 6) };
            let a = _mm512_cvtepu16_epi32(unsafe { _mm256_loadu_si256(p as *const __m256i) });
            let b =
                _mm512_cvtepu16_epi32(unsafe { _mm256_loadu_si256(p.add(32) as *const __m256i) });
            let c =
                _mm512_cvtepu16_epi32(unsafe { _mm256_loadu_si256(p.add(64) as *const __m256i) });
            unsafe {
                _mm512_storeu_si512(dst as *mut __m512i, a);
                _mm512_storeu_si512(dst.add(16) as *mut __m512i, b);
                _mm512_storeu_si512(dst.add(32) as *mut __m512i, c);
                dst = dst.add(48);
            }
            t += 16;
        }
        // SAFETY: `bulk` initialized `[u32; 3]` elements were written into reserved capacity.
        unsafe { triangles.set_len(base_len + bulk) };
    } else if vert_count > 0 {
        let limit = _mm512_set1_epi32(vert_count as i32);
        while t + 16 <= tri_total {
            let p = unsafe { ptr.add(t * 6) };
            let a = _mm512_cvtepu16_epi32(unsafe { _mm256_loadu_si256(p as *const __m256i) });
            let b =
                _mm512_cvtepu16_epi32(unsafe { _mm256_loadu_si256(p.add(32) as *const __m256i) });
            let c =
                _mm512_cvtepu16_epi32(unsafe { _mm256_loadu_si256(p.add(64) as *const __m256i) });
            let ok = _mm512_cmpgt_epi32_mask(limit, a)
                & _mm512_cmpgt_epi32_mask(limit, b)
                & _mm512_cmpgt_epi32_mask(limit, c);
            if ok == 0xFFFF {
                let len = triangles.len();
                triangles.reserve(16);
                let dst = unsafe { triangles.as_mut_ptr().add(len) as *mut u32 };
                unsafe {
                    _mm512_storeu_si512(dst as *mut __m512i, a);
                    _mm512_storeu_si512(dst.add(16) as *mut __m512i, b);
                    _mm512_storeu_si512(dst.add(32) as *mut __m512i, c);
                    triangles.set_len(len + 16);
                }
            } else {
                for k in 0..16 {
                    let off = (t + k) * 6;
                    let i0 = read_u16_le(idx_bytes, off) as u32;
                    let i1 = read_u16_le(idx_bytes, off + 2) as u32;
                    let i2 = read_u16_le(idx_bytes, off + 4) as u32;
                    if (i0 as usize) < vert_count
                        && (i1 as usize) < vert_count
                        && (i2 as usize) < vert_count
                    {
                        triangles.push([i0, i1, i2]);
                    }
                }
            }
            t += 16;
        }
    }
    if t < tri_total {
        let rem_idx = idx_count - t * 3;
        unsafe {
            decode_tris_list_u16_avx2(&idx_bytes[t * 6..], rem_idx, vert_count, triangles);
        }
    }
}

pub(super) fn decode_triangles(
    idx_bytes: &[u8],
    idx_count: usize,
    index_size: u32,
    strip: bool,
    vert_count: usize,
) -> Vec<[u32; 3]> {
    match index_size {
        16 => {
            if strip {
                let mut triangles = Vec::with_capacity(idx_count.saturating_sub(2));
                #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
                {
                    // SAFETY: AVX2 enabled at compile time.
                    unsafe {
                        decode_tris_strip_u16_avx2(idx_bytes, idx_count, vert_count, &mut triangles)
                    };
                    return triangles;
                }
                #[cfg(all(target_arch = "x86_64", not(target_feature = "avx2")))]
                if is_x86_feature_detected!("avx2") {
                    // SAFETY: AVX2 verified at runtime; `idx_bytes.len() >= idx_count * 2`.
                    unsafe {
                        decode_tris_strip_u16_avx2(idx_bytes, idx_count, vert_count, &mut triangles)
                    };
                    return triangles;
                }
                #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
                {
                    if idx_count >= 3 {
                        let restart = vert_count < 0xFFFF;
                        let mut i0 = read_u16_le(idx_bytes, 0) as u32;
                        let mut i1 = read_u16_le(idx_bytes, 2) as u32;
                        let mut flip = false;
                        for idx in 2..idx_count {
                            let i2 = read_u16_le(idx_bytes, idx * 2) as u32;
                            if restart && (i0 == 0xFFFF || i1 == 0xFFFF || i2 == 0xFFFF) {
                                flip = false;
                            } else {
                                if i0 != i1
                                    && i1 != i2
                                    && i0 != i2
                                    && (i0 as usize) < vert_count
                                    && (i1 as usize) < vert_count
                                    && (i2 as usize) < vert_count
                                {
                                    triangles.push(if flip { [i2, i1, i0] } else { [i0, i1, i2] });
                                }
                                flip = !flip;
                            }
                            i0 = i1;
                            i1 = i2;
                        }
                    }
                    triangles
                }
            } else {
                let tri_total = idx_count / 3;
                let mut triangles = Vec::with_capacity(tri_total);
                #[cfg(all(target_arch = "x86_64", target_feature = "avx512f"))]
                {
                    // SAFETY: AVX-512F enabled at compile time.
                    unsafe {
                        decode_tris_list_u16_avx512(
                            idx_bytes,
                            idx_count,
                            vert_count,
                            &mut triangles,
                        )
                    };
                    return triangles;
                }
                #[cfg(all(
                    target_arch = "x86_64",
                    not(target_feature = "avx512f"),
                    target_feature = "avx2"
                ))]
                {
                    if tri_total >= 16 && is_x86_feature_detected!("avx512f") {
                        // SAFETY: AVX-512F verified at runtime.
                        unsafe {
                            decode_tris_list_u16_avx512(
                                idx_bytes,
                                idx_count,
                                vert_count,
                                &mut triangles,
                            )
                        };
                        return triangles;
                    }
                    // SAFETY: AVX2 enabled at compile time.
                    unsafe {
                        decode_tris_list_u16_avx2(idx_bytes, idx_count, vert_count, &mut triangles)
                    };
                    return triangles;
                }
                #[cfg(all(
                    target_arch = "x86_64",
                    not(target_feature = "avx512f"),
                    not(target_feature = "avx2")
                ))]
                {
                    if tri_total >= 16 && is_x86_feature_detected!("avx512f") {
                        // SAFETY: AVX-512F verified at runtime.
                        unsafe {
                            decode_tris_list_u16_avx512(
                                idx_bytes,
                                idx_count,
                                vert_count,
                                &mut triangles,
                            )
                        };
                        return triangles;
                    }
                    if is_x86_feature_detected!("avx2") {
                        // SAFETY: AVX2 verified at runtime; `idx_bytes.len() >= idx_count * 2`.
                        unsafe {
                            decode_tris_list_u16_avx2(
                                idx_bytes,
                                idx_count,
                                vert_count,
                                &mut triangles,
                            )
                        };
                        return triangles;
                    }
                }
                #[cfg(not(all(
                    target_arch = "x86_64",
                    any(target_feature = "avx512f", target_feature = "avx2")
                )))]
                {
                    for t in 0..tri_total {
                        let off = t * 6;
                        let i0 = read_u16_le(idx_bytes, off) as u32;
                        let i1 = read_u16_le(idx_bytes, off + 2) as u32;
                        let i2 = read_u16_le(idx_bytes, off + 4) as u32;
                        if (i0 as usize) < vert_count
                            && (i1 as usize) < vert_count
                            && (i2 as usize) < vert_count
                        {
                            triangles.push([i0, i1, i2]);
                        }
                    }
                    triangles
                }
            }
        }
        32 => {
            if strip {
                let mut triangles = Vec::with_capacity(idx_count.saturating_sub(2));
                if idx_count >= 3 {
                    let restart = vert_count < 0xFFFF;
                    let mut i0 = read_u32_le(idx_bytes, 0);
                    let mut i1 = read_u32_le(idx_bytes, 4);
                    let mut flip = false;
                    for idx in 2..idx_count {
                        let i2 = read_u32_le(idx_bytes, idx * 4);
                        if restart && (i0 == 0xFFFF || i1 == 0xFFFF || i2 == 0xFFFF) {
                            flip = false;
                        } else {
                            if i0 != i1
                                && i1 != i2
                                && i0 != i2
                                && (i0 as usize) < vert_count
                                && (i1 as usize) < vert_count
                                && (i2 as usize) < vert_count
                            {
                                triangles.push(if flip { [i2, i1, i0] } else { [i0, i1, i2] });
                            }
                            flip = !flip;
                        }
                        i0 = i1;
                        i1 = i2;
                    }
                }
                triangles
            } else {
                let tri_total = idx_count / 3;
                let mut triangles = Vec::with_capacity(tri_total);
                for t in 0..tri_total {
                    let off = t * 12;
                    let i0 = read_u32_le(idx_bytes, off);
                    let i1 = read_u32_le(idx_bytes, off + 4);
                    let i2 = read_u32_le(idx_bytes, off + 8);
                    if (i0 as usize) < vert_count
                        && (i1 as usize) < vert_count
                        && (i2 as usize) < vert_count
                    {
                        triangles.push([i0, i1, i2]);
                    }
                }
                triangles
            }
        }
        _ => Vec::new(),
    }
}
