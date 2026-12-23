//! Vertex and index kernels that measured faster than what the compiler makes
//! of the plain loops: 1.1x for weights, 2x for UVs, 4x for bone indices and
//! triangle lists.
use super::*;
use glam::Vec4;
use std::arch::x86_64::*;

fn low4(bytes: &[u8; 4]) -> i32 {
    i32::from_le_bytes(*bytes)
}

#[target_feature(enable = "sse4.1")]
pub(super) fn weights_i8(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    let div = _mm_set1_ps(127.0);
    let count = verts.len();
    for (v, b) in verts.iter_mut().zip(attributes(buf, stride, offset, count)) {
        let ints = _mm_cvtepi8_epi32(_mm_cvtsi32_si128(low4(b)));
        v.weights = Vec4::from(_mm_div_ps(_mm_cvtepi32_ps(ints), div)).to_array();
    }
}

#[target_feature(enable = "sse4.1")]
pub(super) fn weights_u8(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    let div = _mm_set1_ps(255.0);
    let count = verts.len();
    for (v, b) in verts.iter_mut().zip(attributes(buf, stride, offset, count)) {
        let ints = _mm_cvtepu8_epi32(_mm_cvtsi32_si128(low4(b)));
        v.weights = Vec4::from(_mm_div_ps(_mm_cvtepi32_ps(ints), div)).to_array();
    }
}

#[target_feature(enable = "sse4.1")]
pub(super) fn weights_i16(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    let div = _mm_set1_ps(32767.0);
    let count = verts.len();
    for (v, b) in verts.iter_mut().zip(attributes(buf, stride, offset, count)) {
        let ints = _mm_cvtepi16_epi32(_mm_cvtsi64_si128(i64::from_le_bytes(*b)));
        v.weights = Vec4::from(_mm_div_ps(_mm_cvtepi32_ps(ints), div)).to_array();
    }
}

#[target_feature(enable = "sse4.1")]
pub(super) fn bones_u8(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    let count = verts.len();
    for (v, b) in verts.iter_mut().zip(attributes(buf, stride, offset, count)) {
        let wide = _mm_cvtsi128_si64(_mm_cvtepu8_epi16(_mm_cvtsi32_si128(low4(b)))) as u64;
        v.bones = [0, 16, 32, 48].map(|shift| (wide >> shift) as u16);
    }
}

#[target_feature(enable = "sse4.1")]
pub(super) fn uv_i16(buf: &[u8], stride: usize, offset: usize, scale: f32, verts: &mut [Vertex]) {
    let scale = _mm_set1_ps(scale);
    let count = verts.len();
    for (v, b) in verts.iter_mut().zip(attributes(buf, stride, offset, count)) {
        let ints = _mm_cvtepi16_epi32(_mm_cvtsi32_si128(low4(b)));
        let [x, y, ..] = Vec4::from(_mm_mul_ps(_mm_cvtepi32_ps(ints), scale)).to_array();
        v.uv = [x, y];
    }
}

/// Appends the triangles of whole 8-triangle blocks and returns the rest.
#[target_feature(enable = "avx2")]
pub(super) fn list_avx2<'a>(idx: &'a [u8], vert_count: usize, out: &mut Vec<[u32; 3]>) -> &'a [u8] {
    let limit = _mm256_set1_epi32(vert_count.min(0x1_0000) as i32);
    let (blocks, rest) = idx.as_chunks::<48>();
    for block in blocks {
        let at = block.as_ptr().cast::<__m128i>();
        // SAFETY: a block is three times 16 bytes.
        let (a, b, c) = unsafe {
            (
                _mm256_cvtepu16_epi32(_mm_loadu_si128(at)),
                _mm256_cvtepu16_epi32(_mm_loadu_si128(at.add(1))),
                _mm256_cvtepu16_epi32(_mm_loadu_si128(at.add(2))),
            )
        };
        let in_range = _mm256_and_si256(
            _mm256_and_si256(_mm256_cmpgt_epi32(limit, a), _mm256_cmpgt_epi32(limit, b)),
            _mm256_cmpgt_epi32(limit, c),
        );
        // SAFETY: both types are 24 integers without padding.
        let triangles = unsafe { std::mem::transmute::<[__m256i; 3], [[u32; 3]; 8]>([a, b, c]) };
        if _mm256_movemask_epi8(in_range) == -1 {
            out.extend_from_slice(&triangles);
        } else {
            for triangle in triangles {
                push_in_range(triangle, vert_count, out);
            }
        }
    }
    rest
}

/// Appends the triangles of whole 16-triangle blocks and returns the rest.
#[target_feature(enable = "avx512f")]
pub(super) fn list_avx512<'a>(
    idx: &'a [u8],
    vert_count: usize,
    out: &mut Vec<[u32; 3]>,
) -> &'a [u8] {
    let limit = _mm512_set1_epi32(vert_count.min(0x1_0000) as i32);
    let (blocks, rest) = idx.as_chunks::<96>();
    for block in blocks {
        let at = block.as_ptr().cast::<__m256i>();
        // SAFETY: a block is three times 32 bytes.
        let (a, b, c) = unsafe {
            (
                _mm512_cvtepu16_epi32(_mm256_loadu_si256(at)),
                _mm512_cvtepu16_epi32(_mm256_loadu_si256(at.add(1))),
                _mm512_cvtepu16_epi32(_mm256_loadu_si256(at.add(2))),
            )
        };
        let in_range = _mm512_cmpgt_epi32_mask(limit, a)
            & _mm512_cmpgt_epi32_mask(limit, b)
            & _mm512_cmpgt_epi32_mask(limit, c);
        // SAFETY: both types are 48 integers without padding.
        let triangles = unsafe { std::mem::transmute::<[__m512i; 3], [[u32; 3]; 16]>([a, b, c]) };
        if in_range == u16::MAX {
            out.extend_from_slice(&triangles);
        } else {
            for triangle in triangles {
                push_in_range(triangle, vert_count, out);
            }
        }
    }
    rest
}
