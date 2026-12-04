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

impl Flver {
    pub fn is(data: &[u8]) -> bool {
        data.starts_with(b"FLVER\0")
    }

    pub fn parse(data: &[u8]) -> Result<Self> {
        ensure!(Self::is(data), "not a FLVER file");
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

        let mut at = 0x80;
        let mut dummies = Vec::with_capacity(dummies_n);
        for _ in 0..dummies_n {
            dummies.push(Dummy {
                position: vec3(&r, at)?,
                forward: vec3(&r, at + 0x10)?,
                reference_id: r.i16_at(at + 0x1C)?,
                parent_bone: r.i16_at(at + 0x1E)?,
                attach_bone: r.i16_at(at + 0x2C)?,
            });
            at += 0x40;
        }
        let text = |off: usize| -> String {
            if unicode {
                r.utf16_at(off).unwrap_or_default()
            } else {
                r.sjis_at(off).unwrap_or_default()
            }
        };
        let mut materials = Vec::with_capacity(materials_n);
        for _ in 0..materials_n {
            let name = text(r.u32_at(at)? as usize);
            let mtd = text(r.u32_at(at + 4)? as usize);
            let tex_count = r.u32_at(at + 8)? as usize;
            let tex_index = r.u32_at(at + 12)? as usize;
            materials.push((name, mtd, tex_index, tex_count));
            at += 0x20;
        }
        let mut bones = Vec::with_capacity(bones_n);
        for _ in 0..bones_n {
            let name_at = r.u32_at(at + 0x0C)? as usize;
            let name = if unicode {
                r.utf16_at(name_at).unwrap_or_default()
            } else {
                r.sjis_at(name_at).unwrap_or_default()
            };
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
        let mut raw = Vec::with_capacity(meshes_n);
        for _ in 0..meshes_n {
            let ints = |off: usize, n: usize| -> Result<Vec<i32>> {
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
        let mut face_sets = Vec::with_capacity(face_sets_n);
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
        let mut buffers = Vec::with_capacity(buffers_n);
        for _ in 0..buffers_n {
            buffers.push(Buffer {
                layout: r.u32_at(at + 4)? as usize,
                size: r.u32_at(at + 8)? as usize,
                count: r.u32_at(at + 0x0C)? as usize,
                offset: r.u32_at(at + 0x1C)? as usize,
            });
            at += 0x20;
        }
        let mut layouts = Vec::with_capacity(layouts_n);
        for _ in 0..layouts_n {
            let n = r.u32_at(at)? as usize;
            let off = r.u32_at(at + 0x0C)? as usize;
            let mut members = Vec::with_capacity(n);
            let mut struct_off = 0;
            for i in 0..n {
                let m = off + i * 0x14;
                let kind = r.u32_at(m + 8)?;
                members.push(Member {
                    kind,
                    semantic: r.u32_at(m + 0x0C)?,
                    offset: struct_off,
                });
                struct_off += member_size(kind);
            }
            layouts.push(members);
            at += 0x10;
        }
        let textures_n = r.u32_at(0x58)? as usize;
        let mut textures = Vec::with_capacity(textures_n);
        for _ in 0..textures_n {
            let path = text(r.u32_at(at)? as usize);
            let kind = text(r.u32_at(at + 4)? as usize);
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
            let mut verts = vec![Vertex::default(); count];
            let mut normal_w = vec![0i32; count];
            let mut has_indices = false;
            let mut has_uv = vec![false; count];
            for b in &m.buffers {
                let buf = buffers.get(*b).context("vertex buffer index")?;
                let layout = layouts.get(buf.layout).context("buffer layout index")?;
                for (i, v) in verts.iter_mut().enumerate().take(buf.count.min(count)) {
                    let base = data_offset + buf.offset + i * buf.size;
                    for mem in layout {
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
            meshes.push(Mesh {
                material,
                mtd,
                textures: textures
                    .iter()
                    .skip(tex_index)
                    .take(tex_count)
                    .cloned()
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
pub fn world_matrices(parents: &[i16], local: impl Fn(usize) -> Mat4) -> Vec<Mat4> {
    let n = parents.len();
    let mut out: Vec<Option<Mat4>> = vec![None; n];
    for start in 0..n {
        let mut chain = Vec::new();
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
