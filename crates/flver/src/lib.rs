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

mod decode;
use decode::*;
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
mod tests;
