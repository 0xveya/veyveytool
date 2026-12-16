//! FLVER2 models: the bone hierarchy (bind pose), dummy polys (hitbox and
//! effect anchors) and triangle meshes with per-vertex skin weights. Only what
//! a viewer needs is decoded; materials and UVs are skipped. Layout follows
//! SoulsFormats' FLVER2 reader (GPL-3.0).
#![allow(clippy::needless_range_loop, clippy::chunks_exact_to_as_chunks)]
use anyhow::{Context, Result, ensure};
pub use glam::{Mat4, Vec3};
use veyveytool_arena::{Arena, ArenaHashMap, ArenaVec, scratch_parser, scratch_small};
use veyveytool_formats::reader::{Reader, decode_utf16le, find_utf16_nul, shift_jis};

#[derive(Clone, Debug)]
pub struct Bone {
    pub name: String,
    pub translation: Vec3,
    /// Euler angles (radians), applied X, then Z, then Y.
    pub rotation: Vec3,
    pub scale: Vec3,
    pub parent: i16,
}

impl Bone {
    pub fn local(&self) -> Mat4 {
        Mat4::from_translation(self.translation)
            * Mat4::from_rotation_y(self.rotation.y)
            * Mat4::from_rotation_z(self.rotation.z)
            * Mat4::from_rotation_x(self.rotation.x)
            * Mat4::from_scale(self.scale)
    }
}

#[derive(Clone, Debug)]
pub struct Dummy {
    pub position: Vec3,
    pub forward: Vec3,
    /// Its up direction (effects are oriented by forward and up).
    pub upward: Vec3,
    pub reference_id: i16,
    pub parent_bone: i16,
    pub attach_bone: i16,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Vertex {
    pub position: Vec3,
    /// Global bone indices (already mapped through the mesh's bone list).
    pub bones: [u16; 4],
    pub weights: [f32; 4],
    /// First texture coordinate set.
    pub uv: [f32; 2],
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    /// Material name; `#NN#` prefixes name a model mask group.
    pub material: String,
    /// Material definition path (`.mtd`, or Elden Ring's `.matxml` whose
    /// `.matbin` lists the textures).
    pub mtd: String,
    /// `(type, path)` of the material's textures (`g_Diffuse`, `…_a.tif`).
    pub textures: Vec<(String, String)>,
    pub dynamic: bool,
    pub default_bone: i32,
    pub vertices: Vec<Vertex>,
    pub triangles: Vec<[u32; 3]>,
}

#[derive(Clone, Debug, Default)]
pub struct Flver {
    pub version: u32,
    pub bones: Vec<Bone>,
    pub dummies: Vec<Dummy>,
    pub meshes: Vec<Mesh>,
    pub bounds: (Vec3, Vec3),
}

/// Lightweight geometry-only mesh for fast 3D environment / map rendering.
/// Skips bones, skin weights, UVs, materials, and texture string decoding.
#[derive(Clone, Debug, Default)]
pub struct StaticMesh {
    pub positions: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

/// Geometry-only FLVER parse result (positions + triangles + AABB).
#[derive(Clone, Debug, Default)]
pub struct StaticFlver {
    pub bounds: (Vec3, Vec3),
    pub meshes: Vec<StaticMesh>,
}

#[inline(always)]
fn vec3(r: &Reader, at: usize) -> Result<Vec3> {
    Ok(Vec3::new(
        r.f32_at(at)?,
        r.f32_at(at + 4)?,
        r.f32_at(at + 8)?,
    ))
}

#[inline(always)]
fn read_u16_le(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

#[inline(always)]
fn read_i16_le(data: &[u8], at: usize) -> i16 {
    i16::from_le_bytes([data[at], data[at + 1]])
}

#[inline(always)]
fn read_u32_le(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

#[inline(always)]
fn read_i32_le(data: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

#[inline(always)]
fn read_f32_le(data: &[u8], at: usize) -> f32 {
    f32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

#[derive(Clone, Copy)]
struct Member {
    kind: u32,
    semantic: u32,
    offset: usize,
}

/// Bytes the decoder reads for a member (0 for members it ignores).
#[inline]
fn read_width(semantic: u32, kind: u32) -> usize {
    match (semantic, kind) {
        (0, 0x02 | 0x03) => 12,
        (1, 0x10 | 0x13) | (2, 0x11 | 0x2F) => 4,
        (1, 0x16 | 0x1A) | (2, 0x18) => 8,
        (5, 0x01..=0x03) => 8,
        (5, _) => 4,
        (3, 0x03) => 16,
        (3, 0x10 | 0x11 | 0x13 | 0x2F) => 4,
        (3, 0x12) => 1,
        (3, 0x1A | 0x2E) => 8,
        _ => 0,
    }
}

const TANGENT: u32 = 6;

/// A layout's members placed in a vertex of `stride` bytes. Some Dark Souls
/// Remastered layouts list a tangent the stored vertices don't have
/// (SoulsFormats drops it too); members whose reads would cross the vertex
/// end are left out rather than reading the next vertex.
fn place_in<'a>(layout: &[(u32, u32)], stride: usize, arena: &'a Arena) -> ArenaVec<'a, Member> {
    let total_size: usize = layout.iter().map(|&(k, _)| member_size(k)).sum();
    let skip_tangent = if total_size > stride {
        layout.iter().position(|&(_, s)| s == TANGENT)
    } else {
        None
    };
    let mut offset = 0usize;
    let mut members = arena.vec_with_capacity(layout.len());
    for (idx, &(kind, semantic)) in layout.iter().enumerate() {
        if skip_tangent == Some(idx) {
            continue;
        }
        if offset + read_width(semantic, kind) <= stride {
            members.push(Member {
                kind,
                semantic,
                offset,
            });
        }
        offset += member_size(kind);
    }
    members
}

#[cfg(test)]
fn place(layout: &[(u32, u32)], stride: usize) -> Vec<Member> {
    scratch_small(|arena| place_in(layout, stride, arena).to_vec())
}

#[inline]
fn member_size(kind: u32) -> usize {
    match kind {
        0xF0 => 1,
        0x00 | 0x10 | 0x11 | 0x12 | 0x13 | 0x14 | 0x15 | 0x17 | 0x1B | 0x2C | 0x2F => 4,
        0x01 | 0x16 | 0x18 | 0x19 | 0x1A | 0x2D | 0x2E => 8,
        0x02 => 12,
        0x03 => 16,
        _ => 0,
    }
}

impl Mesh {
    /// Model mask group from a `#NN#` material prefix (shown or hidden per
    /// enemy variant by NpcParam).
    pub fn mask(&self) -> Option<u8> {
        let rest = self.material.strip_prefix('#')?;
        let end = rest.find('#')?;
        rest[..end].parse().ok()
    }
}

/// Upper bound on vertices decoded from one model (meshes may share buffers).
pub const MAX_VERTICES: usize = 16 << 20;
/// Upper bound on table entries copied and indices decoded from one model, so
/// tables shared by many meshes or layouts can't multiply allocations.
pub const MAX_DECODED_ITEMS: usize = 64 << 20;

struct Budget(usize);

/// Strings decoded once per offset into a scratch arena; every use charges its
/// bytes to the budget.
struct Strings<'a> {
    unicode: bool,
    arena: &'a Arena,
    decoded: ArenaHashMap<'a, usize, &'a str>,
}

impl<'a> Strings<'a> {
    fn new(unicode: bool, arena: &'a Arena) -> Self {
        Self {
            unicode,
            arena,
            decoded: arena.map(),
        }
    }

    fn get(&mut self, r: &Reader, budget: &mut Budget, at: usize) -> Result<&'a str> {
        let text = if let Some(&cached) = self.decoded.get(&at) {
            cached
        } else {
            // Charge the scan itself, so offsets into an unterminated tail can't
            // repeat a scan to the end of the file for free.
            let rest = r.data().get(at..).unwrap_or_default();
            let terminator = if self.unicode {
                find_utf16_nul(rest)
            } else {
                memchr::memchr(0, rest)
            };
            budget.take(terminator.unwrap_or(rest.len()).max(1))?;
            let interned: &'a str = match terminator {
                None | Some(0) => "",
                Some(len) if self.unicode => {
                    let s = decode_utf16le(&rest[..len]);
                    self.arena.alloc_str(&s)
                }
                Some(len) => {
                    let raw = &rest[..len];
                    if raw.is_ascii() {
                        // SAFETY: `is_ascii()` guarantees valid UTF-8.
                        let ascii = unsafe { std::str::from_utf8_unchecked(raw) };
                        self.arena.alloc_str(ascii)
                    } else {
                        let s = shift_jis(raw);
                        self.arena.alloc_str(&s)
                    }
                }
            };
            self.decoded.insert(at, interned);
            interned
        };
        budget.take(text.len().max(1))?;
        Ok(text)
    }
}

impl Budget {
    #[inline]
    fn take(&mut self, items: usize) -> Result<()> {
        self.0 = self
            .0
            .checked_sub(items)
            .context("model decodes more table entries and indices than allowed")?;
        Ok(())
    }
}

// ---- SIMD + zero-bounds-check vertex member decoders ----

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
fn decode_weights_u8(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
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
fn decode_weights_i16(buf: &[u8], stride: usize, offset: usize, verts: &mut [Vertex]) {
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
fn decode_normal_w(buf: &[u8], stride: usize, offset: usize, kind: u32, normal_w: &mut [i32]) {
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
fn decode_vertex_buffer(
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

fn decode_triangles(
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

impl Flver {
    pub fn is(data: &[u8]) -> bool {
        data.starts_with(b"FLVER\0")
    }

    pub fn parse(data: &[u8]) -> Result<Self> {
        Self::parse_within(data, MAX_DECODED_ITEMS)
    }

    /// Ultra-fast geometry-only FLVER parser for 3D map/environment rendering.
    /// Skips dummies, materials, bones, textures, UVs, and skin weights; only
    /// decodes vertex positions and triangles (picking the lowest-detail LOD
    /// face set when `lowest_lod` is true, or LOD0 otherwise).
    pub fn parse_geometry_only(data: &[u8], lowest_lod: bool) -> Result<StaticFlver> {
        ensure!(Self::is(data), "not a FLVER file");
        ensure!(
            data.len() >= 0x80,
            "FLVER header is truncated ({} bytes)",
            data.len()
        );
        ensure!(&data[6..8] == b"L\0", "big-endian FLVERs are not supported");
        let r = Reader::new(data);
        let version = r.u32_at(0x08)?;
        ensure!(
            version >= 0x20000,
            "only FLVER2 models are supported (got {version:#x})"
        );
        let data_offset = r.u32_at(0x0C)? as usize;
        let dummies_n = r.u32_at(0x14)? as usize;
        let materials_n = r.u32_at(0x18)? as usize;
        let bones_n = r.u32_at(0x1C)? as usize;
        let meshes_n = r.u32_at(0x20)? as usize;
        let buffers_n = r.u32_at(0x24)? as usize;
        let bounds = (vec3(&r, 0x28)?, vec3(&r, 0x34)?);
        let header_index_size = r.u8_at(0x48)? as u32;
        let face_sets_n = r.u32_at(0x50)? as usize;
        let layouts_n = r.u32_at(0x54)? as usize;

        scratch_parser(|arena| {
            let mut budget = Budget(MAX_DECODED_ITEMS);
            // Skip dummies (0x40), materials (0x20), bones (0x80) without touching them.
            let mut at = 0x80usize;
            r.table(at, dummies_n, 0x40)?;
            at += dummies_n * 0x40;
            r.table(at, materials_n, 0x20)?;
            at += materials_n * 0x20;
            r.table(at, bones_n, 0x80)?;
            at += bones_n * 0x80;

            struct RawMesh {
                fs_offset: usize,
                fs_count: usize,
                vb_offset: usize,
                vb_count: usize,
            }
            let mut raw = arena.vec_with_capacity(r.table(at, meshes_n, 0x30)?);
            for _ in 0..meshes_n {
                let fs_count = r.u32_at(at + 0x20)? as usize;
                let fs_offset = r.u32_at(at + 0x24)? as usize;
                let vb_count = r.u32_at(at + 0x28)? as usize;
                let vb_offset = r.u32_at(at + 0x2C)? as usize;
                budget.take(r.table(fs_offset, fs_count, 4)?)?;
                budget.take(r.table(vb_offset, vb_count, 4)?)?;
                raw.push(RawMesh {
                    fs_offset,
                    fs_count,
                    vb_offset,
                    vb_count,
                });
                at += 0x30;
            }
            struct FaceSet {
                flags: u32,
                strip: bool,
                count: usize,
                offset: usize,
                index_size: u32,
            }
            let fs_len = if version > 0x20005 { 0x20 } else { 0x10 };
            let mut face_sets = arena.vec_with_capacity(r.table(at, face_sets_n, fs_len)?);
            for _ in 0..face_sets_n {
                let mut index_size = if version > 0x20005 {
                    r.u32_at(at + 0x18)?
                } else {
                    0
                };
                if index_size == 0 {
                    index_size = header_index_size;
                }
                face_sets.push(FaceSet {
                    flags: r.u32_at(at)?,
                    strip: r.u8_at(at + 4)? != 0,
                    count: r.u32_at(at + 8)? as usize,
                    offset: r.u32_at(at + 0x0C)? as usize,
                    index_size,
                });
                at += fs_len;
            }
            struct Buffer {
                layout: usize,
                size: usize,
                count: usize,
                offset: usize,
            }
            let mut buffers = arena.vec_with_capacity(r.table(at, buffers_n, 0x20)?);
            for index in 0..buffers_n {
                let buffer = Buffer {
                    layout: r.u32_at(at + 4)? as usize,
                    size: r.u32_at(at + 8)? as usize,
                    count: r.u32_at(at + 0x0C)? as usize,
                    offset: r.u32_at(at + 0x1C)? as usize,
                };
                ensure!(
                    buffer.count == 0 || buffer.size > 0,
                    "vertex buffer {index} has {} vertices of 0 bytes",
                    buffer.count
                );
                r.table(
                    data_offset.saturating_add(buffer.offset),
                    buffer.count,
                    buffer.size,
                )?;
                buffers.push(buffer);
                at += 0x20;
            }
            // Find position byte offset for each layout (semantic == 0, kind 0x02 or 0x03).
            let mut layout_pos_off = arena.vec_with_capacity(r.table(at, layouts_n, 0x10)?);
            for _ in 0..layouts_n {
                let n = r.u32_at(at)? as usize;
                let off = r.u32_at(at + 0x0C)? as usize;
                budget.take(r.table(off, n, 0x14)?)?;
                let mut byte_off = 0usize;
                let mut found: Option<usize> = None;
                for i in 0..n {
                    let m = off + i * 0x14;
                    let kind = read_u32_le(data, m + 8);
                    let semantic = read_u32_le(data, m + 0x0C);
                    if semantic == 0 && matches!(kind, 0x02 | 0x03) && found.is_none() {
                        found = Some(byte_off);
                    }
                    byte_off += member_size(kind);
                }
                layout_pos_off.push(found);
                at += 0x10;
            }
            for (index, face_set) in face_sets.iter().enumerate() {
                if let 16 | 32 = face_set.index_size {
                    r.table(
                        data_offset.saturating_add(face_set.offset),
                        face_set.count,
                        face_set.index_size as usize / 8,
                    )
                    .with_context(|| format!("face set {index}"))?;
                }
            }

            let mut decoded_vertices = 0usize;
            let mut meshes = Vec::with_capacity(raw.len());
            for m in raw {
                // Find the vertex buffer holding positions (almost always vb 0).
                let mut pos_buf: Option<(&Buffer, usize)> = None;
                for k in 0..m.vb_count {
                    let b = read_i32_le(data, m.vb_offset + k * 4) as usize;
                    if let Some(buf) = buffers.get(b)
                        && let Some(Some(poff)) = layout_pos_off.get(buf.layout)
                        && *poff + 12 <= buf.size
                    {
                        pos_buf = Some((buf, *poff));
                        break;
                    }
                }
                let Some((buf, poff)) = pos_buf else {
                    continue;
                };
                let count = buf.count;
                if count == 0 {
                    continue;
                }
                decoded_vertices = decoded_vertices.saturating_add(count);
                ensure!(
                    decoded_vertices <= MAX_VERTICES,
                    "meshes decode more than {MAX_VERTICES} vertices"
                );
                budget.take(count)?;

                // Select face set: skip EdgeCompressed (0x4000_0000) and MotionBlur (0x8000_0000).
                let mut chosen: Option<&FaceSet> = None;
                let mut best_lod: u32 = 0;
                for k in 0..m.fs_count {
                    let idx = read_i32_le(data, m.fs_offset + k * 4) as usize;
                    let Some(f) = face_sets.get(idx) else {
                        continue;
                    };
                    if f.count < 3 || (f.flags & 0xC000_0000) != 0 {
                        continue;
                    }
                    if lowest_lod {
                        // LodLevel1 = 0x0100_0000, LodLevel2 = 0x0200_0000.
                        let lod = (f.flags >> 24) & 0x3;
                        if chosen.is_none() || lod > best_lod {
                            chosen = Some(f);
                            best_lod = lod;
                        }
                    } else {
                        if chosen.is_none() {
                            chosen = Some(f);
                        }
                        if f.flags == 0 {
                            chosen = Some(f);
                            break;
                        }
                    }
                }
                let Some(fs) = chosen else {
                    continue;
                };
                budget.take(fs.count)?;
                let base = data_offset + fs.offset;
                let triangles = match fs.index_size {
                    16 => decode_triangles(
                        &data[base..base + fs.count * 2],
                        fs.count,
                        16,
                        fs.strip,
                        count,
                    ),
                    32 => decode_triangles(
                        &data[base..base + fs.count * 4],
                        fs.count,
                        32,
                        fs.strip,
                        count,
                    ),
                    _ => Vec::new(),
                };
                if triangles.is_empty() {
                    continue;
                }

                // Tight position extraction directly into `[f32; 3]`, rejecting exotic/corrupt buffers.
                let mut positions = Vec::with_capacity(count);
                let stride = buf.size;
                let mut p = data_offset + buf.offset + poff;
                let mut valid = true;
                for _ in 0..count {
                    let x = read_f32_le(data, p);
                    let y = read_f32_le(data, p + 4);
                    let z = read_f32_le(data, p + 8);
                    if !(x.is_finite()
                        && y.is_finite()
                        && z.is_finite()
                        && x.abs() < 10_000.0
                        && y.abs() < 10_000.0
                        && z.abs() < 10_000.0)
                    {
                        valid = false;
                        break;
                    }
                    positions.push([x, y, z]);
                    p += stride;
                }
                if !valid {
                    continue;
                }
                meshes.push(StaticMesh {
                    positions,
                    triangles,
                });
            }
            Ok(StaticFlver { bounds, meshes })
        })
    }

    fn parse_within(data: &[u8], items: usize) -> Result<Self> {
        ensure!(Self::is(data), "not a FLVER file");
        ensure!(
            data.len() >= 0x80,
            "FLVER header is truncated ({} bytes)",
            data.len()
        );
        ensure!(&data[6..8] == b"L\0", "big-endian FLVERs are not supported");
        let r = Reader::new(data);
        let version = r.u32_at(0x08)?;
        ensure!(
            version >= 0x20000,
            "FLVER0 (Demon's Souls) is not supported"
        );
        let data_offset = r.u32_at(0x0C)? as usize;
        let dummies_n = r.u32_at(0x14)? as usize;
        let materials_n = r.u32_at(0x18)? as usize;
        let bones_n = r.u32_at(0x1C)? as usize;
        let meshes_n = r.u32_at(0x20)? as usize;
        let buffers_n = r.u32_at(0x24)? as usize;
        let bounds = (vec3(&r, 0x28)?, vec3(&r, 0x34)?);
        let header_index_size = r.u8_at(0x48)? as u32;
        let unicode = r.u8_at(0x49)? != 0;
        let face_sets_n = r.u32_at(0x50)? as usize;
        let layouts_n = r.u32_at(0x54)? as usize;

        scratch_parser(|arena| {
            let mut budget = Budget(items);
            let mut at = 0x80;
            let mut dummies = Vec::with_capacity(r.table(at, dummies_n, 0x40)?);
            for _ in 0..dummies_n {
                dummies.push(Dummy {
                    position: vec3(&r, at)?,
                    forward: vec3(&r, at + 0x10)?,
                    upward: vec3(&r, at + 0x20)?,
                    reference_id: r.i16_at(at + 0x1C)?,
                    parent_bone: r.i16_at(at + 0x1E)?,
                    attach_bone: r.i16_at(at + 0x2C)?,
                });
                at += 0x40;
            }
            let mut strings = Strings::new(unicode, arena);
            let mut materials = arena.vec_with_capacity(r.table(at, materials_n, 0x20)?);
            for _ in 0..materials_n {
                let name = strings.get(&r, &mut budget, r.u32_at(at)? as usize)?;
                let mtd = strings.get(&r, &mut budget, r.u32_at(at + 4)? as usize)?;
                let tex_count = r.u32_at(at + 8)? as usize;
                let tex_index = r.u32_at(at + 12)? as usize;
                materials.push((name, mtd, tex_index, tex_count));
                at += 0x20;
            }
            let mut bones = Vec::with_capacity(r.table(at, bones_n, 0x80)?);
            for _ in 0..bones_n {
                let name = strings.get(&r, &mut budget, r.u32_at(at + 0x0C)? as usize)?;
                bones.push(Bone {
                    name: name.to_owned(),
                    translation: vec3(&r, at)?,
                    rotation: vec3(&r, at + 0x10)?,
                    parent: r.i16_at(at + 0x1C)?,
                    scale: vec3(&r, at + 0x20)?,
                });
                at += 0x80;
            }
            struct RawMesh {
                material: usize,
                dynamic: bool,
                default_bone: i32,
                bone_offset: usize,
                bone_count: usize,
                fs_offset: usize,
                fs_count: usize,
                vb_offset: usize,
                vb_count: usize,
            }
            let mut raw = arena.vec_with_capacity(r.table(at, meshes_n, 0x30)?);
            for _ in 0..meshes_n {
                let bone_count = r.u32_at(at + 0x14)? as usize;
                let bone_offset = r.u32_at(at + 0x1C)? as usize;
                let fs_count = r.u32_at(at + 0x20)? as usize;
                let fs_offset = r.u32_at(at + 0x24)? as usize;
                let vb_count = r.u32_at(at + 0x28)? as usize;
                let vb_offset = r.u32_at(at + 0x2C)? as usize;
                budget.take(r.table(bone_offset, bone_count, 4)?)?;
                budget.take(r.table(fs_offset, fs_count, 4)?)?;
                budget.take(r.table(vb_offset, vb_count, 4)?)?;
                raw.push(RawMesh {
                    material: r.u32_at(at + 4)? as usize,
                    dynamic: r.u8_at(at)? != 0,
                    default_bone: r.i32_at(at + 0x10)?,
                    bone_offset,
                    bone_count,
                    fs_offset,
                    fs_count,
                    vb_offset,
                    vb_count,
                });
                at += 0x30;
            }
            struct FaceSet {
                flags: u32,
                strip: bool,
                count: usize,
                offset: usize,
                index_size: u32,
            }
            let fs_len = if version > 0x20005 { 0x20 } else { 0x10 };
            let mut face_sets = arena.vec_with_capacity(r.table(at, face_sets_n, fs_len)?);
            for _ in 0..face_sets_n {
                let mut index_size = 0;
                if version > 0x20005 {
                    index_size = r.u32_at(at + 0x18)?;
                }
                if index_size == 0 {
                    index_size = header_index_size;
                }
                face_sets.push(FaceSet {
                    flags: r.u32_at(at)?,
                    strip: r.u8_at(at + 4)? != 0,
                    count: r.u32_at(at + 8)? as usize,
                    offset: r.u32_at(at + 0x0C)? as usize,
                    index_size,
                });
                at += fs_len;
            }
            struct Buffer {
                layout: usize,
                size: usize,
                count: usize,
                offset: usize,
            }
            let mut buffers = arena.vec_with_capacity(r.table(at, buffers_n, 0x20)?);
            for index in 0..buffers_n {
                let buffer = Buffer {
                    layout: r.u32_at(at + 4)? as usize,
                    size: r.u32_at(at + 8)? as usize,
                    count: r.u32_at(at + 0x0C)? as usize,
                    offset: r.u32_at(at + 0x1C)? as usize,
                };
                ensure!(
                    buffer.count == 0 || buffer.size > 0,
                    "vertex buffer {index} has {} vertices of 0 bytes",
                    buffer.count
                );
                r.table(
                    data_offset.saturating_add(buffer.offset),
                    buffer.count,
                    buffer.size,
                )
                .with_context(|| format!("vertex buffer {index}"))?;
                buffers.push(buffer);
                at += 0x20;
            }
            let mut layout_spans = arena.vec_with_capacity(r.table(at, layouts_n, 0x10)?);
            let mut layout_members: ArenaVec<(u32, u32)> = arena.vec();
            for _ in 0..layouts_n {
                let n = r.u32_at(at)? as usize;
                let off = r.u32_at(at + 0x0C)? as usize;
                budget.take(r.table(off, n, 0x14)?)?;
                let start = layout_members.len();
                layout_members.reserve(n);
                for i in 0..n {
                    let m = off + i * 0x14;
                    layout_members.push((read_u32_le(data, m + 8), read_u32_le(data, m + 0x0C)));
                }
                layout_spans.push((start, n));
                at += 0x10;
            }
            for (index, buffer) in buffers.iter().enumerate() {
                ensure!(
                    buffer.layout < layout_spans.len(),
                    "vertex buffer {index} uses layout {} of {}",
                    buffer.layout,
                    layout_spans.len()
                );
            }
            for (index, face_set) in face_sets.iter().enumerate() {
                if let 16 | 32 = face_set.index_size {
                    r.table(
                        data_offset.saturating_add(face_set.offset),
                        face_set.count,
                        face_set.index_size as usize / 8,
                    )
                    .with_context(|| format!("face set {index}"))?;
                }
            }
            let mut decoded_vertices = 0usize;
            let mut placed: ArenaHashMap<(usize, usize), &[Member]> = arena.map();
            let textures_n = r.u32_at(0x58)? as usize;
            let mut textures = arena.vec_with_capacity(r.table(at, textures_n, 0x20)?);
            for _ in 0..textures_n {
                let path = strings.get(&r, &mut budget, r.u32_at(at)? as usize)?;
                let kind = strings.get(&r, &mut budget, r.u32_at(at + 4)? as usize)?;
                textures.push((kind, path));
                at += 0x20;
            }
            let inv_uv_factor = if version >= 0x2000F {
                1.0 / 2048.0
            } else {
                1.0 / 1024.0
            };

            let mut meshes = Vec::with_capacity(raw.len());
            let mut resolved_bufs: ArenaVec<(usize, usize, usize, &[Member])> = arena.vec();
            let bones_len = bones.len();
            let per_mesh = version <= 0x20010;

            for m in raw {
                let first_buf = if m.vb_count > 0 {
                    buffers.get(read_i32_le(data, m.vb_offset) as usize)
                } else {
                    None
                };
                let Some(first) = first_buf else {
                    meshes.push(Mesh::default());
                    continue;
                };
                let count = first.count;
                decoded_vertices = decoded_vertices.saturating_add(count);
                ensure!(
                    decoded_vertices <= MAX_VERTICES,
                    "meshes decode more than {MAX_VERTICES} vertices"
                );

                // Resolve layouts, charge budgets, and detect bone-indices semantic upfront.
                resolved_bufs.clear();
                resolved_bufs.reserve(m.vb_count);
                let mut has_indices = false;
                for k in 0..m.vb_count {
                    let b = read_i32_le(data, m.vb_offset + k * 4) as usize;
                    let buf = buffers.get(b).context("vertex buffer index")?;
                    let &(l_start, l_len) = layout_spans
                        .get(buf.layout)
                        .context("buffer layout index")?;
                    let raw_layout = &layout_members[l_start..l_start + l_len];
                    let layout: &[Member] = match placed.get(&(buf.layout, buf.size)) {
                        Some(&existing) => existing,
                        None => {
                            budget.take(raw_layout.len())?;
                            let leaked: &[Member] = place_in(raw_layout, buf.size, arena).leak();
                            placed.insert((buf.layout, buf.size), leaked);
                            leaked
                        }
                    };
                    let n = buf.count.min(count);
                    // Every reference re-reads its vertices, so charge that work too.
                    budget.take(n.saturating_mul(layout.len().max(1)))?;
                    if n > 0
                        && !has_indices
                        && layout
                            .iter()
                            .any(|mem| mem.semantic == 2 && matches!(mem.kind, 0x11 | 0x2F | 0x18))
                    {
                        has_indices = true;
                    }
                    resolved_bufs.push((data_offset + buf.offset, buf.size, n, layout));
                }

                let mut verts = vec![Vertex::default(); count];
                let mut normal_w = if has_indices {
                    None
                } else {
                    Some(arena.alloc_slice_zeroed::<i32>(count))
                };
                let mut uv_filled = 0usize;
                for &(buf_start, stride, n, layout) in &resolved_bufs {
                    if n == 0 {
                        continue;
                    }
                    let buf_data = &data[buf_start..buf_start + n * stride];
                    uv_filled = decode_vertex_buffer(
                        buf_data,
                        stride,
                        n,
                        layout,
                        uv_filled,
                        inv_uv_factor,
                        &mut verts[..n],
                        normal_w.as_deref_mut().map(|nw| &mut nw[..n]),
                    );
                }

                // Vertex bone indices index the mesh's bone table up to Dark
                // Souls II (0x20010); later versions index the skeleton.
                if !has_indices {
                    let nw = normal_w.as_deref().unwrap_or(&[]);
                    for (v, &w) in verts.iter_mut().zip(nw.iter()) {
                        v.bones = [w as u16, 0, 0, 0];
                        v.weights = [1.0, 0.0, 0.0, 0.0];
                    }
                } else if per_mesh {
                    let bone_slice = &data[m.bone_offset..m.bone_offset + m.bone_count * 4];
                    for v in &mut verts {
                        if v.weights == [0.0; 4] {
                            v.weights[0] = 1.0;
                        }
                        for k in 0..4 {
                            let local = v.bones[k] as usize;
                            let global = if local < m.bone_count {
                                read_i32_le(bone_slice, local * 4)
                            } else {
                                -1
                            };
                            if global < 0 || global as usize >= bones_len {
                                v.bones[k] = 0;
                                v.weights[k] = 0.0;
                            } else {
                                v.bones[k] = global as u16;
                            }
                        }
                    }
                } else {
                    for v in &mut verts {
                        if v.weights == [0.0; 4] {
                            v.weights[0] = 1.0;
                        }
                        for k in 0..4 {
                            if (v.bones[k] as usize) >= bones_len {
                                v.bones[k] = 0;
                                v.weights[k] = 0.0;
                            }
                        }
                    }
                }

                // Highest detail face set: skip EdgeCompressed (0x4000_0000) and MotionBlur.
                let mut fs_first: Option<&FaceSet> = None;
                let mut fs_lod0: Option<&FaceSet> = None;
                for k in 0..m.fs_count {
                    let idx = read_i32_le(data, m.fs_offset + k * 4) as usize;
                    if let Some(f) = face_sets.get(idx)
                        && (f.flags & 0x4000_0000) == 0
                    {
                        if fs_first.is_none() {
                            fs_first = Some(f);
                        }
                        if f.flags == 0 {
                            fs_lod0 = Some(f);
                            break;
                        }
                    }
                }
                let triangles = if let Some(fs) = fs_lod0.or(fs_first) {
                    budget.take(fs.count)?;
                    let base = data_offset + fs.offset;
                    match fs.index_size {
                        16 => decode_triangles(
                            &data[base..base + fs.count * 2],
                            fs.count,
                            16,
                            fs.strip,
                            count,
                        ),
                        32 => decode_triangles(
                            &data[base..base + fs.count * 4],
                            fs.count,
                            32,
                            fs.strip,
                            count,
                        ),
                        _ => Vec::new(),
                    }
                } else {
                    Vec::new()
                };

                let (material, mtd, tex_index, tex_count) =
                    materials.get(m.material).copied().unwrap_or(("", "", 0, 0));
                let mesh_textures = textures
                    .get(tex_index..)
                    .map(|t| &t[..tex_count.min(t.len())])
                    .unwrap_or_default();
                // Meshes copy their material's strings and textures: charge those copies.
                budget.take(
                    material.len()
                        + mtd.len()
                        + mesh_textures
                            .iter()
                            .map(|&(kind, path)| 1 + kind.len() + path.len())
                            .sum::<usize>(),
                )?;
                meshes.push(Mesh {
                    material: material.to_owned(),
                    mtd: mtd.to_owned(),
                    textures: mesh_textures
                        .iter()
                        .map(|&(kind, path)| (kind.to_owned(), path.to_owned()))
                        .collect(),
                    dynamic: m.dynamic,
                    default_bone: m.default_bone,
                    vertices: verts,
                    triangles,
                });
            }
            Ok(Self {
                version,
                bones,
                dummies,
                meshes,
                bounds,
            })
        })
    }

    /// Model-space bind matrices of the bones (parents may come after children).
    pub fn bind_pose(&self) -> Vec<Mat4> {
        scratch_small(|arena| {
            let mut parents = arena.vec_with_capacity(self.bones.len());
            for b in &self.bones {
                parents.push(b.parent);
            }
            world_matrices(&parents, |i| self.bones[i].local())
        })
    }

    pub fn triangle_count(&self) -> usize {
        self.meshes.iter().map(|m| m.triangles.len()).sum()
    }
}

/// Resolve local matrices into model space for any parent order.
pub fn world_matrices(parents: &[i16], local: impl Fn(usize) -> Mat4) -> Vec<Mat4> {
    let n = parents.len();
    let mut out = vec![Mat4::IDENTITY; n];
    scratch_small(|arena| {
        let done = arena.alloc_slice_zeroed::<u8>(n);
        let mut chain: ArenaVec<usize> = arena.vec();
        for start in 0..n {
            if done[start] != 0 {
                continue;
            }
            chain.clear();
            let mut i = start;
            while done[i] == 0 && !chain.contains(&i) {
                chain.push(i);
                match usize::try_from(parents[i]).ok().filter(|p| *p < n) {
                    Some(p) => i = p,
                    None => break,
                }
            }
            for &c in chain.iter().rev() {
                let parent = usize::try_from(parents[c])
                    .ok()
                    .filter(|&p| p < n && done[p] != 0)
                    .map(|p| out[p]);
                out[c] = match parent {
                    Some(pm) => pm * local(c),
                    None => local(c),
                };
                done[c] = 1;
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::Flver;

    fn header() -> Vec<u8> {
        let mut data = vec![0u8; 0x80];
        data[..6].copy_from_slice(b"FLVER\0");
        data[6..8].copy_from_slice(b"L\0");
        data[8..12].copy_from_slice(&0x2000Cu32.to_le_bytes());
        data
    }

    #[test]
    fn truncated_header_is_an_error() {
        for len in 6..0x80 {
            let data = &header()[..len];
            assert!(Flver::parse(data).is_err(), "{len} bytes");
        }
    }

    #[test]
    fn huge_counts_are_rejected_before_allocating() {
        for field in [0x14, 0x18, 0x1C, 0x20, 0x24, 0x50, 0x54, 0x58] {
            let mut data = header();
            data[field..field + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            let Err(error) = Flver::parse(&data) else {
                panic!("{field:#x}: accepted")
            };
            let error = error.to_string();
            assert!(error.contains("past the end"), "{field:#x}: {error}");
        }
    }

    #[test]
    fn placement_drops_a_missing_tangent_and_reads_past_the_stride() {
        use super::place;
        // Position (12) + tangent (4) + UV (4) in a 16-byte vertex: the tangent isn't stored.
        let layout = [(0x02, 0), (0x10, 6), (0x15, 5)];
        let members = place(&layout, 16);
        let uv = members.iter().find(|m| m.semantic == 5).unwrap();
        assert_eq!(uv.offset, 12);
        assert!(members.iter().all(|m| m.semantic != 6));
        // A UV whose read would cross into the next vertex is left out.
        assert!(
            place(&[(0x02, 0), (0x15, 5)], 14)
                .iter()
                .all(|m| m.semantic != 5)
        );
    }

    /// One mesh referencing one 100-vertex buffer `refs` times.
    fn shared_buffer(refs: u32) -> Vec<u8> {
        let mut data = header();
        let put = |data: &mut Vec<u8>, at: usize, value: u32| {
            if data.len() < at + 4 {
                data.resize(at + 4, 0);
            }
            data[at..at + 4].copy_from_slice(&value.to_le_bytes());
        };
        let (mesh, buffer, layout, member, table) = (0x80, 0xB0, 0xD0, 0xE0, 0x100);
        let vertices = table + refs as usize * 4;
        put(&mut data, 0x0C, vertices as u32); // data offset
        put(&mut data, 0x20, 1); // meshes
        put(&mut data, 0x24, 1); // buffers
        put(&mut data, 0x54, 1); // layouts
        put(&mut data, mesh + 0x28, refs);
        put(&mut data, mesh + 0x2C, table as u32);
        put(&mut data, buffer + 8, 12); // stride
        put(&mut data, buffer + 0x0C, 100); // vertices
        put(&mut data, layout, 1);
        put(&mut data, layout + 0x0C, member as u32);
        put(&mut data, member + 8, 0x02); // float3 position
        data.resize(vertices + 100 * 12, 0);
        data
    }

    #[test]
    fn repeated_references_to_one_buffer_are_budgeted() {
        let data = shared_buffer(50);
        assert!(Flver::parse_within(&data, 10_000).is_ok());
        let Err(error) = Flver::parse_within(&shared_buffer(500), 10_000) else {
            panic!("500 references x 100 vertices fit a 10k budget")
        };
        assert!(error.to_string().contains("allowed"), "{error}");
    }

    #[test]
    fn materials_sharing_one_long_string_are_budgeted() {
        let mut data = header();
        let materials = 100u32;
        let text = 0x80 + materials as usize * 0x20;
        data[0x18..0x1C].copy_from_slice(&materials.to_le_bytes());
        data.resize(text, 0);
        for i in 0..materials as usize {
            let at = 0x80 + i * 0x20;
            data[at..at + 4].copy_from_slice(&(text as u32).to_le_bytes());
            data[at + 4..at + 8].copy_from_slice(&(text as u32).to_le_bytes());
        }
        data.extend(std::iter::repeat_n(b'a', 200));
        data.push(0);
        assert!(Flver::parse_within(&data, 100_000).is_ok());
        assert!(Flver::parse_within(&data, 10_000).is_err());
    }

    #[test]
    fn scans_of_an_unterminated_string_tail_are_budgeted() {
        // 100 materials whose names start at different offsets of one 4 KiB tail
        // without a terminator: each scan runs to the end of the file.
        let mut data = header();
        let materials = 100usize;
        let tail = 0x80 + materials * 0x20;
        data[0x18..0x1C].copy_from_slice(&(materials as u32).to_le_bytes());
        data.resize(tail, 0);
        for i in 0..materials {
            let at = 0x80 + i * 0x20;
            let name = (tail + i) as u32;
            data[at..at + 4].copy_from_slice(&name.to_le_bytes());
            data[at + 4..at + 8].copy_from_slice(&name.to_le_bytes());
        }
        data.extend(std::iter::repeat_n(b'a', 4096));
        assert!(Flver::parse_within(&data, 1_000_000).is_ok());
        assert!(Flver::parse_within(&data, 100_000).is_err());
    }

    #[test]
    fn empty_model_parses() {
        let flver = Flver::parse(&header()).unwrap();
        assert!(flver.meshes.is_empty() && flver.bones.is_empty());
    }

    #[test]
    fn simd_vertex_and_index_decoders_match_scalar() {
        use super::*;
        // Build 35 vertices with position + i8 weights + u8 bones + i16 UVs (stride 24)
        let n = 35usize;
        let stride = 24usize;
        let mut buf = vec![0u8; n * stride];
        for i in 0..n {
            let base = i * stride;
            buf[base..base + 4].copy_from_slice(&(i as f32 * 1.25).to_le_bytes());
            buf[base + 4..base + 8].copy_from_slice(&(-(i as f32) * 0.5).to_le_bytes());
            buf[base + 8..base + 12].copy_from_slice(&(i as f32 + 3.0).to_le_bytes());
            buf[base + 12] = (i as i8).wrapping_mul(3) as u8;
            buf[base + 13] = (127 - i as i8) as u8;
            buf[base + 14] = (-50 + i as i8) as u8;
            buf[base + 15] = 0;
            buf[base + 16] = i as u8;
            buf[base + 17] = (i + 1) as u8;
            buf[base + 18] = (i + 2) as u8;
            buf[base + 19] = (i + 3) as u8;
            buf[base + 20..base + 22].copy_from_slice(&((i as i16) * 100 - 500).to_le_bytes());
            buf[base + 22..base + 24].copy_from_slice(&((i as i16) * -75 + 200).to_le_bytes());
        }
        let layout = [
            Member {
                kind: 0x02,
                semantic: 0,
                offset: 0,
            },
            Member {
                kind: 0x10,
                semantic: 1,
                offset: 12,
            },
            Member {
                kind: 0x11,
                semantic: 2,
                offset: 16,
            },
            Member {
                kind: 0x15,
                semantic: 5,
                offset: 20,
            },
        ];
        let mut verts = vec![Vertex::default(); n];
        decode_vertex_buffer(&buf, stride, n, &layout, 0, 1.0 / 2048.0, &mut verts, None);
        for i in 0..n {
            let base = i * stride;
            assert_eq!(
                verts[i].position,
                Vec3::new(i as f32 * 1.25, -(i as f32) * 0.5, i as f32 + 3.0)
            );
            for k in 0..4 {
                assert_eq!(
                    verts[i].weights[k].to_bits(),
                    (buf[base + 12 + k] as i8 as f32 / 127.0).to_bits()
                );
                assert_eq!(verts[i].bones[k], buf[base + 16 + k] as u16);
            }
            assert_eq!(
                verts[i].uv[0].to_bits(),
                (((i as i16) * 100 - 500) as f32 / 2048.0).to_bits()
            );
            assert_eq!(
                verts[i].uv[1].to_bits(),
                (((i as i16) * -75 + 200) as f32 / 2048.0).to_bits()
            );
        }

        // Test 16-bit strip with restart (0xFFFF), degenerate, and out-of-range indices
        let strip_idx: Vec<u16> = vec![
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 0xFFFF, 2, 3, 4, 4,
            5, 6, 99, 7, 8, 9,
        ];
        let strip_bytes: Vec<u8> = strip_idx.iter().flat_map(|v| v.to_le_bytes()).collect();
        let got = decode_triangles(&strip_bytes, strip_idx.len(), 16, true, 20);
        // Reference scalar
        let mut expected = Vec::new();
        let mut flip = false;
        for w in strip_idx.windows(3) {
            if w.contains(&0xFFFF) {
                flip = false;
                continue;
            }
            if w[0] != w[1] && w[1] != w[2] && w[0] != w[2] {
                expected.push(if flip {
                    [w[2] as u32, w[1] as u32, w[0] as u32]
                } else {
                    [w[0] as u32, w[1] as u32, w[2] as u32]
                });
            }
            flip = !flip;
        }
        expected.retain(|t| t.iter().all(|&i| (i as usize) < 20));
        assert_eq!(got, expected);

        // Test 16-bit list (> 8 triangles to hit AVX2 bulk + tail)
        let list_idx: Vec<u16> = (0..30u16)
            .map(|v| if v == 25 { 99 } else { v % 20 })
            .collect();
        let list_bytes: Vec<u8> = list_idx.iter().flat_map(|v| v.to_le_bytes()).collect();
        let got_list = decode_triangles(&list_bytes, list_idx.len(), 16, false, 20);
        let expected_list: Vec<[u32; 3]> = list_idx
            .chunks_exact(3)
            .map(|c| [c[0] as u32, c[1] as u32, c[2] as u32])
            .filter(|t| t.iter().all(|&i| (i as usize) < 20))
            .collect();
        assert_eq!(got_list, expected_list);

        // Test u8 weights, i16 weights, u16 bones, f32 UV, normal_w
        let mut verts2 = vec![Vertex::default(); 5];
        let mut w_u8_buf = vec![0u8; 5 * 4];
        for i in 0..5 {
            w_u8_buf[i * 4..i * 4 + 4].copy_from_slice(&[i as u8 * 50, 255, 0, 128]);
        }
        decode_weights_u8(&w_u8_buf, 4, 0, &mut verts2);
        for i in 0..5 {
            assert_eq!(
                verts2[i].weights[0].to_bits(),
                ((i as u8 * 50) as f32 / 255.0).to_bits()
            );
            assert_eq!(verts2[i].weights[1], 1.0);
        }

        let mut w_i16_buf = vec![0u8; 5 * 8];
        for i in 0..5 {
            let vals: [i16; 4] = [i as i16 * 1000, -16384, 32767, 0];
            for k in 0..4 {
                w_i16_buf[i * 8 + k * 2..i * 8 + k * 2 + 2].copy_from_slice(&vals[k].to_le_bytes());
            }
        }
        decode_weights_i16(&w_i16_buf, 8, 0, &mut verts2);
        for i in 0..5 {
            assert_eq!(
                verts2[i].weights[0].to_bits(),
                ((i as i16 * 1000) as f32 / 32767.0).to_bits()
            );
            assert_eq!(verts2[i].weights[2], 1.0);
        }

        let mut nw = vec![0i32; 5];
        decode_normal_w(&w_u8_buf, 4, 0, 0x10, &mut nw);
        assert_eq!(nw, vec![128; 5]);
    }

    #[test]
    fn world_matrices_handles_out_of_order_and_cycles() {
        use super::*;
        // Bone 0 has parent 2, bone 1 has parent 0, bone 2 has no parent, bone 3<->4 cycle
        let parents = [2, 0, -1, 4, 3];
        let locals = [
            Mat4::from_translation(Vec3::new(1.0, 0.0, 0.0)),
            Mat4::from_translation(Vec3::new(0.0, 2.0, 0.0)),
            Mat4::from_translation(Vec3::new(0.0, 0.0, 3.0)),
            Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0)),
            Mat4::from_translation(Vec3::new(0.0, 20.0, 0.0)),
        ];
        let world = world_matrices(&parents, |i| locals[i]);
        assert_eq!(world[2], locals[2]);
        assert_eq!(world[0], locals[2] * locals[0]);
        assert_eq!(world[1], locals[2] * locals[0] * locals[1]);
        // Cycle: starts at 3 -> pushes [3, 4], reverses -> 4 has parent 3 (not done -> None), then 3 has parent 4 (done)
        assert_eq!(world[4], locals[4]);
        assert_eq!(world[3], locals[4] * locals[3]);
    }
}
