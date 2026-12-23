//! FLVER2 models: the bone hierarchy (bind pose), dummy polys (hitbox and
//! effect anchors) and triangle meshes with per-vertex skin weights. Only what
//! a viewer needs is decoded; materials and UVs are skipped. Layout follows
//! SoulsFormats' FLVER2 reader (GPL-3.0).
#![allow(clippy::needless_range_loop, clippy::chunks_exact_to_as_chunks)]
use anyhow::{Context, Result};
pub use glam::{Mat4, Vec3};
use veyveytool_arena::{Arena, ArenaHashMap, ArenaVec, scratch_small};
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
mod geometry;
mod skinned;
mod tables;

impl Flver {
    pub fn is(data: &[u8]) -> bool {
        data.starts_with(b"FLVER\0")
    }

    pub fn parse(data: &[u8]) -> Result<Self> {
        Self::parse_within(data, MAX_DECODED_ITEMS)
    }

    /// Model-space bind matrices of the bones (parents may come after children).
    pub fn bind_pose(&self) -> Vec<Mat4> {
        scratch_small(|arena| {
            let mut parents = arena.vec_with_capacity(self.bones.len());
            for b in &self.bones {
                parents.push(b.parent);
            }
            world_matrices_in(arena, &parents, |i| self.bones[i].local())
        })
    }

    pub fn triangle_count(&self) -> usize {
        self.meshes.iter().map(|m| m.triangles.len()).sum()
    }
}

/// Resolve local matrices into model space for any parent order.
pub fn world_matrices(parents: &[i16], local: impl Fn(usize) -> Mat4) -> Vec<Mat4> {
    scratch_small(|arena| world_matrices_in(arena, parents, local))
}

fn world_matrices_in(arena: &Arena, parents: &[i16], local: impl Fn(usize) -> Mat4) -> Vec<Mat4> {
    let n = parents.len();
    let mut out = vec![Mat4::IDENTITY; n];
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
    out
}

#[cfg(test)]
mod tests;
