//! FLVER2 models: the bone hierarchy (bind pose), dummy polys (hitbox and
//! effect anchors) and triangle meshes with per-vertex skin weights. Only what
//! a viewer needs is decoded; materials and UVs are skipped. Layout follows
//! SoulsFormats' FLVER2 reader (GPL-3.0).
#![allow(clippy::needless_range_loop, clippy::chunks_exact_to_as_chunks)]
use anyhow::{Context, Result, ensure};
pub use glam::{Mat4, Vec3};
use veyveytool_formats::reader::Reader;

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

fn vec3(r: &Reader, at: usize) -> Result<Vec3> {
    Ok(Vec3::new(
        r.f32_at(at)?,
        r.f32_at(at + 4)?,
        r.f32_at(at + 8)?,
    ))
}

struct Member {
    kind: u32,
    semantic: u32,
    offset: usize,
}

/// Bytes the decoder reads for a member (0 for members it ignores).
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
fn place(layout: &[(u32, u32)], stride: usize) -> Vec<Member> {
    let size = |members: &[(u32, u32)]| members.iter().map(|(k, _)| member_size(*k)).sum::<usize>();
    let mut layout = layout.to_vec();
    if size(&layout) > stride
        && let Some(tangent) = layout.iter().position(|(_, s)| *s == TANGENT)
    {
        layout.remove(tangent);
    }
    let mut offset = 0;
    let mut members = Vec::with_capacity(layout.len());
    for (kind, semantic) in layout {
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

fn member_size(kind: u32) -> usize {
    match kind {
        0xF0 => 1,
        0x10 | 0x11 | 0x12 | 0x13 | 0x15 | 0x2F => 4,
        0x01 | 0x16 | 0x18 | 0x1A | 0x2E => 8,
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

/// Strings decoded once per offset; every use charges its bytes to the budget.
struct Strings {
    unicode: bool,
    decoded: std::collections::HashMap<usize, String>,
}

impl Strings {
    fn get(&mut self, r: &Reader, budget: &mut Budget, at: usize) -> Result<String> {
        if !self.decoded.contains_key(&at) {
            // Charge the scan itself, so offsets into an unterminated tail can't
            // repeat a scan to the end of the file for free.
            let rest = r.data().get(at..).unwrap_or_default();
            let terminator = if self.unicode {
                rest.chunks_exact(2)
                    .position(|c| c == [0, 0])
                    .map(|i| i * 2)
            } else {
                rest.iter().position(|b| *b == 0)
            };
            budget.take(terminator.unwrap_or(rest.len()).max(1))?;
            let text = match terminator {
                None => String::new(),
                Some(_) if self.unicode => r.utf16_at(at).unwrap_or_default(),
                Some(_) => r.sjis_at(at).unwrap_or_default(),
            };
            self.decoded.insert(at, text);
        }
        let text = &self.decoded[&at];
        budget.take(text.len().max(1))?;
        Ok(text.clone())
    }
}

impl Budget {
    fn take(&mut self, items: usize) -> Result<()> {
        self.0 = self
            .0
            .checked_sub(items)
            .context("model decodes more table entries and indices than allowed")?;
        Ok(())
    }
}

impl Flver {
    pub fn is(data: &[u8]) -> bool {
        data.starts_with(b"FLVER\0")
    }

    pub fn parse(data: &[u8]) -> Result<Self> {
        Self::parse_within(data, MAX_DECODED_ITEMS)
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
        let mut strings = Strings {
            unicode,
            decoded: Default::default(),
        };
        let mut materials = Vec::with_capacity(r.table(at, materials_n, 0x20)?);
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
                name,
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
            bone_indices: Vec<i32>,
            face_sets: Vec<usize>,
            buffers: Vec<usize>,
        }
        let mut raw = Vec::with_capacity(r.table(at, meshes_n, 0x30)?);
        for _ in 0..meshes_n {
            let mut ints = |off: usize, n: usize| -> Result<Vec<i32>> {
                budget.take(r.table(off, n, 4)?)?;
                (0..n).map(|i| r.i32_at(off + i * 4)).collect()
            };
            let bone_count = r.u32_at(at + 0x14)? as usize;
            let bone_offset = r.u32_at(at + 0x1C)? as usize;
            let fs_count = r.u32_at(at + 0x20)? as usize;
            let fs_offset = r.u32_at(at + 0x24)? as usize;
            let vb_count = r.u32_at(at + 0x28)? as usize;
            let vb_offset = r.u32_at(at + 0x2C)? as usize;
            raw.push(RawMesh {
                material: r.u32_at(at + 4)? as usize,
                dynamic: r.u8_at(at)? != 0,
                default_bone: r.i32_at(at + 0x10)?,
                bone_indices: ints(bone_offset, bone_count)?,
                face_sets: ints(fs_offset, fs_count)?
                    .into_iter()
                    .map(|i| i as usize)
                    .collect(),
                buffers: ints(vb_offset, vb_count)?
                    .into_iter()
                    .map(|i| i as usize)
                    .collect(),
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
        let mut face_sets = Vec::with_capacity(r.table(at, face_sets_n, fs_len)?);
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
        let mut buffers = Vec::with_capacity(r.table(at, buffers_n, 0x20)?);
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
        let mut layouts = Vec::with_capacity(r.table(at, layouts_n, 0x10)?);
        for _ in 0..layouts_n {
            let n = r.u32_at(at)? as usize;
            let off = r.u32_at(at + 0x0C)? as usize;
            budget.take(r.table(off, n, 0x14)?)?;
            let mut members = Vec::with_capacity(n);
            for i in 0..n {
                let m = off + i * 0x14;
                members.push((r.u32_at(m + 8)?, r.u32_at(m + 0x0C)?));
            }
            layouts.push(members);
            at += 0x10;
        }
        for (index, buffer) in buffers.iter().enumerate() {
            ensure!(
                buffer.layout < layouts.len(),
                "vertex buffer {index} uses layout {} of {}",
                buffer.layout,
                layouts.len()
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
        let mut placed: std::collections::HashMap<(usize, usize), Vec<Member>> = Default::default();
        let textures_n = r.u32_at(0x58)? as usize;
        let mut textures = Vec::with_capacity(r.table(at, textures_n, 0x20)?);
        for _ in 0..textures_n {
            let path = strings.get(&r, &mut budget, r.u32_at(at)? as usize)?;
            let kind = strings.get(&r, &mut budget, r.u32_at(at + 4)? as usize)?;
            textures.push((kind, path));
            at += 0x20;
        }
        let uv_factor = if version >= 0x2000F { 2048.0 } else { 1024.0 };

        let mut meshes = Vec::with_capacity(raw.len());
        for m in raw {
            let Some(first) = m.buffers.first().and_then(|b| buffers.get(*b)) else {
                meshes.push(Mesh::default());
                continue;
            };
            let count = first.count;
            decoded_vertices = decoded_vertices.saturating_add(count);
            ensure!(
                decoded_vertices <= MAX_VERTICES,
                "meshes decode more than {MAX_VERTICES} vertices"
            );
            let mut verts = vec![Vertex::default(); count];
            let mut normal_w = vec![0i32; count];
            let mut has_indices = false;
            let mut has_uv = vec![false; count];
            for b in &m.buffers {
                let buf = buffers.get(*b).context("vertex buffer index")?;
                let raw_layout = layouts.get(buf.layout).context("buffer layout index")?;
                let layout = match placed.entry((buf.layout, buf.size)) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => {
                        budget.take(raw_layout.len())?;
                        e.insert(place(raw_layout, buf.size))
                    }
                };
                // Every reference re-reads its vertices, so charge that work too.
                budget.take(buf.count.min(count).saturating_mul(layout.len().max(1)))?;
                for (i, v) in verts.iter_mut().enumerate().take(buf.count.min(count)) {
                    let base = data_offset + buf.offset + i * buf.size;
                    for mem in layout.iter() {
                        let p = base + mem.offset;
                        match (mem.semantic, mem.kind) {
                            (0, 0x02 | 0x03) => v.position = vec3(&r, p)?,
                            (1, 0x10) => {
                                for k in 0..4 {
                                    v.weights[k] = r.u8_at(p + k)? as i8 as f32 / 127.0;
                                }
                            }
                            (1, 0x13) => {
                                for k in 0..4 {
                                    v.weights[k] = r.u8_at(p + k)? as f32 / 255.0;
                                }
                            }
                            (1, 0x16 | 0x1A) => {
                                for k in 0..4 {
                                    v.weights[k] = r.i16_at(p + k * 2)? as f32 / 32767.0;
                                }
                            }
                            (2, 0x11 | 0x2F) => {
                                has_indices = true;
                                for k in 0..4 {
                                    v.bones[k] = r.u8_at(p + k)? as u16;
                                }
                            }
                            (2, 0x18) => {
                                has_indices = true;
                                for k in 0..4 {
                                    v.bones[k] = r.u16_at(p + k * 2)?;
                                }
                            }
                            (5, _) if !has_uv[i] => {
                                has_uv[i] = true;
                                v.uv = match mem.kind {
                                    0x01..=0x03 => [r.f32_at(p)?, r.f32_at(p + 4)?],
                                    _ => [
                                        r.i16_at(p)? as f32 / uv_factor,
                                        r.i16_at(p + 2)? as f32 / uv_factor,
                                    ],
                                };
                            }
                            (3, 0x03) => normal_w[i] = r.f32_at(p + 12)? as i32,
                            (3, 0x10 | 0x11 | 0x13 | 0x2F) => normal_w[i] = r.u8_at(p + 3)? as i32,
                            (3, 0x12) => normal_w[i] = r.u8_at(p)? as i32,
                            (3, 0x1A | 0x2E) => normal_w[i] = r.i16_at(p + 6)? as i32,
                            _ => {}
                        }
                    }
                }
            }
            // Vertex bone indices index the mesh's bone table up to Dark
            // Souls II (0x20010); later versions index the skeleton.
            let per_mesh = version <= 0x20010;
            for (v, w) in verts.iter_mut().zip(&normal_w) {
                if !has_indices {
                    v.bones = [*w as u16, 0, 0, 0];
                    v.weights = [1.0, 0.0, 0.0, 0.0];
                    continue;
                }
                if v.weights.iter().all(|w| *w == 0.0) {
                    v.weights[0] = 1.0;
                }
                for k in 0..4 {
                    let local = v.bones[k] as usize;
                    let global = if per_mesh {
                        m.bone_indices.get(local).copied().unwrap_or(-1)
                    } else {
                        local as i32
                    };
                    if global < 0 || global as usize >= bones.len() {
                        v.bones[k] = 0;
                        v.weights[k] = 0.0;
                    } else {
                        v.bones[k] = global as u16;
                    }
                }
            }
            // Highest detail face set: no LOD / motion blur flags.
            let fs = m
                .face_sets
                .iter()
                .filter_map(|i| face_sets.get(*i))
                .find(|f| f.flags == 0)
                .or_else(|| m.face_sets.first().and_then(|i| face_sets.get(*i)));
            let mut triangles = Vec::new();
            if let Some(fs) = fs {
                budget.take(fs.count)?;
                let base = data_offset + fs.offset;
                let indices: Vec<u32> = match fs.index_size {
                    16 => (0..fs.count)
                        .map(|i| r.u16_at(base + i * 2).map(|v| v as u32))
                        .collect::<Result<_>>()?,
                    32 => (0..fs.count)
                        .map(|i| r.u32_at(base + i * 4))
                        .collect::<Result<_>>()?,
                    _ => Vec::new(),
                };
                let restart = count < 0xFFFF;
                if fs.strip {
                    let mut flip = false;
                    for w in indices.windows(3) {
                        if restart && w.contains(&0xFFFF) {
                            flip = false;
                            continue;
                        }
                        if w[0] != w[1] && w[1] != w[2] && w[0] != w[2] {
                            triangles.push(if flip {
                                [w[2], w[1], w[0]]
                            } else {
                                [w[0], w[1], w[2]]
                            });
                        }
                        flip = !flip;
                    }
                } else {
                    for t in indices.chunks_exact(3) {
                        triangles.push([t[0], t[1], t[2]]);
                    }
                }
                triangles.retain(|t| t.iter().all(|i| (*i as usize) < count));
            }
            let (material, mtd, tex_index, tex_count) =
                materials.get(m.material).cloned().unwrap_or_default();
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
                        .map(|(kind, path)| 1 + kind.len() + path.len())
                        .sum::<usize>(),
            )?;
            meshes.push(Mesh {
                material,
                mtd,
                textures: mesh_textures.to_vec(),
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
    }

    /// Model-space bind matrices of the bones (parents may come after children).
    pub fn bind_pose(&self) -> Vec<Mat4> {
        world_matrices(
            &self.bones.iter().map(|b| b.parent).collect::<Vec<_>>(),
            |i| self.bones[i].local(),
        )
    }

    pub fn triangle_count(&self) -> usize {
        self.meshes.iter().map(|m| m.triangles.len()).sum()
    }
}

/// Resolve local matrices into model space for any parent order.
#[veyveytool_arena::scratch]
pub fn world_matrices(parents: &[i16], local: impl Fn(usize) -> Mat4) -> Vec<Mat4> {
    let n = parents.len();
    #[scratch]
    let mut out = vec![None::<Mat4>; n];
    #[scratch]
    let mut chain = Vec::new();
    for start in 0..n {
        chain.clear();
        let mut i = start;
        while out[i].is_none() && !chain.contains(&i) {
            chain.push(i);
            match usize::try_from(parents[i]).ok().filter(|p| *p < n) {
                Some(p) => i = p,
                None => break,
            }
        }
        for &c in chain.iter().rev() {
            let parent = usize::try_from(parents[c])
                .ok()
                .filter(|p| *p < n)
                .and_then(|p| out[p]);
            out[c] = Some(match parent {
                Some(pm) => pm * local(c),
                None => local(c),
            });
        }
    }
    out.into_iter()
        .map(|m| m.unwrap_or(Mat4::IDENTITY))
        .collect()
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
}
