use super::*;

#[cfg(target_arch = "x86_64")]
mod simd;

/// The `W` bytes at `offset` of up to `count` vertices, as many as fit in `buf`.
/// Checking the end once instead of per vertex makes the loops up to 4x faster.
#[inline(always)]
fn attributes<const W: usize>(
    buf: &[u8],
    stride: usize,
    offset: usize,
    count: usize,
) -> impl Iterator<Item = &[u8; W]> {
    let last = buf.len().checked_sub(offset.saturating_add(W));
    let fitting = last.map_or(0, |last| last / stride.max(1) + 1);
    (0..fitting.min(count)).map(move |i| {
        // SAFETY: `i * stride <= last`, so the `W` bytes end inside `buf`, and
        // byte arrays have no alignment.
        unsafe { &*buf.as_ptr().add(i * stride + offset).cast::<[u8; W]>() }
    })
}

/// Hands every vertex the `W` bytes of its attribute at `offset`.
#[inline(always)]
fn each_vertex<const W: usize, T>(
    buf: &[u8],
    stride: usize,
    offset: usize,
    out: &mut [T],
    mut set: impl FnMut(&mut T, &[u8; W]),
) {
    let count = out.len();
    for (item, bytes) in out.iter_mut().zip(attributes(buf, stride, offset, count)) {
        set(item, bytes);
    }
}

fn decode_positions(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    each_vertex(buf, stride, offset, verts, |v, b: &[u8; 12]| {
        v.position = Vec3::new(read_f32_le(b, 0), read_f32_le(b, 4), read_f32_le(b, 8));
    });
}

fn decode_weights_i8(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("sse4.1") {
        // SAFETY: SSE4.1 was just detected.
        return unsafe { simd::weights_i8(buf, stride, offset, verts) };
    }
    each_vertex(buf, stride, offset, verts, |v, b: &[u8; 4]| {
        v.weights = b.map(|w| w as i8 as f32 / 127.0);
    });
}

pub(super) fn decode_weights_u8(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("sse4.1") {
        // SAFETY: SSE4.1 was just detected.
        return unsafe { simd::weights_u8(buf, stride, offset, verts) };
    }
    each_vertex(buf, stride, offset, verts, |v, b: &[u8; 4]| {
        v.weights = b.map(|w| w as f32 / 255.0);
    });
}

pub(super) fn decode_weights_i16(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("sse4.1") {
        // SAFETY: SSE4.1 was just detected.
        return unsafe { simd::weights_i16(buf, stride, offset, verts) };
    }
    each_vertex(buf, stride, offset, verts, |v, b: &[u8; 8]| {
        v.weights = [0, 2, 4, 6].map(|at| read_i16_le(b, at) as f32 / 32767.0);
    });
}

fn decode_bones_u8(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("sse4.1") {
        // SAFETY: SSE4.1 was just detected.
        return unsafe { simd::bones_u8(buf, stride, offset, verts) };
    }
    each_vertex(buf, stride, offset, verts, |v, b: &[u8; 4]| {
        v.bones = b.map(u16::from);
    });
}

fn decode_bones_u16(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    each_vertex(buf, stride, offset, verts, |v, b: &[u8; 8]| {
        v.bones = [0, 2, 4, 6].map(|at| read_u16_le(b, at));
    });
}

fn decode_uv_f32(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
    each_vertex(buf, stride, offset, verts, |v, b: &[u8; 8]| {
        v.uv = [read_f32_le(b, 0), read_f32_le(b, 4)];
    });
}

fn decode_uv_i16(buf: &[u8], stride: usize, offset: usize, scale: f32, verts: &mut [Vertex]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("sse4.1") {
        // SAFETY: SSE4.1 was just detected.
        return unsafe { simd::uv_i16(buf, stride, offset, scale, verts) };
    }
    each_vertex(buf, stride, offset, verts, |v, b: &[u8; 4]| {
        v.uv = [0, 2].map(|at| read_i16_le(b, at) as f32 * scale);
    });
}

/// The fourth component of the normal, which some layouts use as a bone index.
pub(super) fn decode_normal_w(
    buf: &[u8],
    stride: usize,
    offset: usize,
    kind: u32,
    normal_w: &mut [i32],
) {
    match kind {
        0x03 => each_vertex(buf, stride, offset + 12, normal_w, |slot, b: &[u8; 4]| {
            *slot = f32::from_le_bytes(*b) as i32;
        }),
        0x10 | 0x11 | 0x13 | 0x2F => {
            each_vertex(buf, stride, offset + 3, normal_w, |slot, b: &[u8; 1]| {
                *slot = b[0] as i32;
            });
        }
        0x12 => each_vertex(buf, stride, offset, normal_w, |slot, b: &[u8; 1]| {
            *slot = b[0] as i32;
        }),
        0x1A | 0x2E => each_vertex(buf, stride, offset + 6, normal_w, |slot, b: &[u8; 2]| {
            *slot = i16::from_le_bytes(*b) as i32;
        }),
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

/// Triangles of a face set, without any that point past the vertex buffer and,
/// for strips, without degenerate ones.
pub(super) fn decode_triangles(
    idx_bytes: &[u8],
    idx_count: usize,
    index_size: u32,
    strip: bool,
    vert_count: usize,
) -> Vec<[u32; 3]> {
    let mut out = Vec::with_capacity(if strip { idx_count } else { idx_count / 3 });
    match (index_size, strip) {
        (16, false) => {
            let bytes = &idx_bytes[..idx_bytes.len().min(idx_count * 2)];
            list_triangles_u16(bytes, vert_count, &mut out);
        }
        (16, true) => strip_triangles(
            first(idx_bytes.as_chunks::<2>().0, idx_count),
            |b| u16::from_le_bytes(*b) as u32,
            vert_count,
            &mut out,
        ),
        (32, false) => {
            for t in idx_bytes.as_chunks::<12>().0.iter().take(idx_count / 3) {
                let t = [0, 4, 8].map(|at| read_u32_le(t, at));
                push_in_range(t, vert_count, &mut out);
            }
        }
        (32, true) => strip_triangles(
            first(idx_bytes.as_chunks::<4>().0, idx_count),
            |b| u32::from_le_bytes(*b),
            vert_count,
            &mut out,
        ),
        _ => {}
    }
    out
}

#[inline]
fn push_in_range(triangle: [u32; 3], vert_count: usize, out: &mut Vec<[u32; 3]>) {
    if triangle.iter().all(|&i| (i as usize) < vert_count) {
        out.push(triangle);
    }
}

fn list_triangles_u16(idx: &[u8], vert_count: usize, out: &mut Vec<[u32; 3]>) {
    #[cfg(target_arch = "x86_64")]
    let idx = if is_x86_feature_detected!("avx512f") {
        // SAFETY: AVX-512F was just detected.
        unsafe { simd::list_avx512(idx, vert_count, out) }
    } else if is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 was just detected.
        unsafe { simd::list_avx2(idx, vert_count, out) }
    } else {
        idx
    };
    for t in idx.as_chunks::<6>().0 {
        let t = [0, 2, 4].map(|at| read_u16_le(t, at) as u32);
        push_in_range(t, vert_count, out);
    }
}

fn first<T>(items: &[T], count: usize) -> &[T] {
    &items[..items.len().min(count)]
}

fn strip_triangles<T>(
    indices: &[T],
    index: impl Fn(&T) -> u32,
    vert_count: usize,
    out: &mut Vec<[u32; 3]>,
) {
    const RESTART: u32 = 0xFFFF;
    // With this many vertices 0xFFFF is an ordinary index.
    let restarts = vert_count < RESTART as usize;
    let [a, b, rest @ ..] = indices else {
        return;
    };
    let (mut a, mut b) = (index(a), index(b));
    let mut flip = false;
    // Checking 16 indices at once halves the time.
    for block in rest.chunks(16) {
        let highest = block.iter().map(&index).fold(a.max(b), u32::max);
        // Then there is no restart marker either: it is past the last vertex.
        let in_range = (highest as usize) < vert_count;
        for c in block.iter().map(&index) {
            if !in_range && restarts && [a, b, c].contains(&RESTART) {
                flip = false;
            } else {
                if a != b && b != c && a != c {
                    let triangle = if flip { [c, b, a] } else { [a, b, c] };
                    if in_range {
                        out.push(triangle);
                    } else {
                        push_in_range(triangle, vert_count, out);
                    }
                }
                flip = !flip;
            }
            a = b;
            b = c;
        }
    }
}
