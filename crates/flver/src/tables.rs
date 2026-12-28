//! The header and record tables shared by the full and the geometry-only parser.
use super::{Budget, Flver, decode_triangles, read_i32_le, vec3};
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use veyveytool_arena::{Arena, ArenaVec};
use veyveytool_formats::reader::Reader;

/// The fixed-size header; the record tables follow it in field order
/// (dummies, materials, bones, meshes, face sets, buffers, layouts, textures).
pub(super) struct Header {
    pub version: u32,
    /// Where the vertex and index bytes start; buffer offsets count from here.
    pub data_offset: usize,
    pub dummies: usize,
    pub materials: usize,
    pub bones: usize,
    pub meshes: usize,
    pub buffers: usize,
    pub bounds: (Vec3, Vec3),
    /// Index bits of face sets that don't store their own.
    index_size: u32,
    pub unicode: bool,
    pub face_sets: usize,
    pub layouts: usize,
    pub textures: usize,
}

impl Header {
    pub const SIZE: usize = 0x80;

    pub fn read(r: &Reader) -> Result<Self> {
        let data = r.data();
        ensure!(Flver::is(data), "not a FLVER file");
        ensure!(
            data.len() >= Self::SIZE,
            "FLVER header is truncated ({} bytes)",
            data.len()
        );
        ensure!(&data[6..8] == b"L\0", "big-endian FLVERs are not supported");
        let count = |at| Ok::<_, anyhow::Error>(r.u32_at(at)? as usize);
        Ok(Self {
            version: r.u32_at(0x08)?,
            data_offset: count(0x0C)?,
            dummies: count(0x14)?,
            materials: count(0x18)?,
            bones: count(0x1C)?,
            meshes: count(0x20)?,
            buffers: count(0x24)?,
            bounds: (vec3(r, 0x28)?, vec3(r, 0x34)?),
            index_size: r.u8_at(0x48)? as u32,
            unicode: r.u8_at(0x49)? != 0,
            face_sets: count(0x50)?,
            layouts: count(0x54)?,
            textures: count(0x58)?,
        })
    }

    /// Reads the face set table at `at` and leaves `at` behind it.
    pub fn read_face_sets<'a>(
        &self,
        r: &Reader,
        at: &mut usize,
        arena: &'a Arena,
    ) -> Result<ArenaVec<'a, FaceSet>> {
        let own_index_size = self.version > 0x20005;
        let stride = if own_index_size { 0x20 } else { 0x10 };
        let mut face_sets = arena.vec_with_capacity(r.table(*at, self.face_sets, stride)?);
        for _ in 0..self.face_sets {
            let stored = if own_index_size {
                r.u32_at(*at + 0x18)?
            } else {
                0
            };
            face_sets.push(FaceSet {
                flags: r.u32_at(*at)?,
                strip: r.u8_at(*at + 4)? != 0,
                count: r.u32_at(*at + 8)? as usize,
                offset: r.u32_at(*at + 0x0C)? as usize,
                index_size: if stored == 0 { self.index_size } else { stored },
            });
            *at += stride;
        }
        Ok(face_sets)
    }

    /// Reads the vertex buffer table at `at`, checking that every buffer's
    /// vertices lie inside the file, and leaves `at` behind it.
    pub fn read_buffers<'a>(
        &self,
        r: &Reader,
        at: &mut usize,
        arena: &'a Arena,
    ) -> Result<ArenaVec<'a, Buffer>> {
        let mut buffers = arena.vec_with_capacity(r.table(*at, self.buffers, 0x20)?);
        for index in 0..self.buffers {
            let buffer = Buffer {
                layout: r.u32_at(*at + 4)? as usize,
                stride: r.u32_at(*at + 8)? as usize,
                count: r.u32_at(*at + 0x0C)? as usize,
                offset: r.u32_at(*at + 0x1C)? as usize,
            };
            ensure!(
                buffer.count == 0 || buffer.stride > 0,
                "vertex buffer {index} has {} vertices of 0 bytes",
                buffer.count
            );
            r.table(
                self.data_offset.saturating_add(buffer.offset),
                buffer.count,
                buffer.stride,
            )
            .with_context(|| format!("vertex buffer {index}"))?;
            buffers.push(buffer);
            *at += 0x20;
        }
        Ok(buffers)
    }

    /// Checks that the indices of every decodable face set lie inside the file.
    pub fn check_indices(&self, r: &Reader, face_sets: &[FaceSet]) -> Result<()> {
        for (index, face_set) in face_sets.iter().enumerate() {
            if let Some(bytes) = face_set.index_bytes() {
                r.table(
                    self.data_offset.saturating_add(face_set.offset),
                    face_set.count,
                    bytes,
                )
                .with_context(|| format!("face set {index}"))?;
            }
        }
        Ok(())
    }
}

/// A mesh's list of `i32` indices into one of the tables.
#[derive(Clone, Copy)]
pub(super) struct IndexList {
    pub offset: usize,
    pub count: usize,
}

impl IndexList {
    /// Reads the `(count, offset)` fields, checks the list lies inside the file
    /// and charges its entries.
    pub fn read(r: &Reader, budget: &Budget, count_at: usize, offset_at: usize) -> Result<Self> {
        let count = r.u32_at(count_at)? as usize;
        let offset = r.u32_at(offset_at)? as usize;
        budget.take(r.table(offset, count, 4)?)?;
        Ok(Self { offset, count })
    }

    /// The indices; a negative one becomes larger than any table.
    #[inline]
    pub fn iter<'d>(&self, data: &'d [u8]) -> impl Iterator<Item = usize> + use<'d> {
        let offset = self.offset;
        (0..self.count).map(move |k| read_i32_le(data, offset + k * 4) as usize)
    }
}

pub(super) struct Buffer {
    pub layout: usize,
    pub stride: usize,
    pub count: usize,
    pub offset: usize,
}

pub(super) struct FaceSet {
    pub flags: u32,
    strip: bool,
    pub count: usize,
    offset: usize,
    index_size: u32,
}

impl FaceSet {
    const EDGE_COMPRESSED: u32 = 0x4000_0000;
    const MOTION_BLUR: u32 = 0x8000_0000;

    /// Whether it has triangles to show that the decoder can read.
    pub fn is_drawable(&self) -> bool {
        self.count >= 3 && self.flags & (Self::EDGE_COMPRESSED | Self::MOTION_BLUR) == 0
    }

    /// 0 is the most detailed level (bits 24..29, below `EDGE_COMPRESSED` and
    /// `MOTION_BLUR`).
    fn lod(&self) -> u32 {
        (self.flags >> 24) & 0x3F
    }

    /// Bytes per index, `None` for sizes the decoder doesn't know.
    fn index_bytes(&self) -> Option<usize> {
        match self.index_size {
            16 => Some(2),
            32 => Some(4),
            _ => None,
        }
    }

    /// Decodes the triangles, dropping those that use a vertex past `vertices`.
    /// [`Header::check_indices`] must have accepted the face set.
    pub fn triangles(&self, data: &[u8], data_offset: usize, vertices: usize) -> Vec<[u32; 3]> {
        let Some(bytes) = self.index_bytes() else {
            return Vec::new();
        };
        let base = data_offset + self.offset;
        decode_triangles(
            &data[base..base + self.count * bytes],
            self.count,
            self.index_size,
            self.strip,
            vertices,
        )
    }
}

/// How face sets are chosen across a FLVER's meshes.
///
/// Elden Ring (and some older) assets store LOD1..LOD4 as separate meshes whose
/// only face sets carry a non-zero LOD flag (`0x0100_0000`..`0x0400_0000`).
/// Selecting per mesh without inspecting the whole model falls back to those
/// LOD meshes and stacks every level of detail on top of LOD0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LodSelection {
    /// Draw only face sets at this exact LOD level, skipping meshes that don't
    /// have one.
    Exact(u32),
    /// Every mesh belongs to the same base LOD; pick each mesh's coarsest
    /// drawable face set so submeshes that only exist at LOD0 stay drawn.
    CoarsestPerMesh,
}

impl LodSelection {
    /// Computes the model-wide LOD selection from each mesh's drawable face sets.
    pub(super) fn plan<'f, M, I>(meshes: M, lowest_lod: bool) -> Self
    where
        M: IntoIterator<Item = I>,
        I: IntoIterator<Item = &'f FaceSet>,
    {
        let mut min_lod = u32::MAX;
        let mut max_mesh_min_lod = 0u32;
        for sets in meshes {
            let mut mesh_min = u32::MAX;
            for face_set in sets {
                let lod = face_set.lod();
                min_lod = min_lod.min(lod);
                mesh_min = mesh_min.min(lod);
            }
            if mesh_min != u32::MAX {
                max_mesh_min_lod = max_mesh_min_lod.max(mesh_min);
            }
        }
        if min_lod == u32::MAX {
            return Self::Exact(0);
        }
        if !lowest_lod {
            Self::Exact(min_lod)
        } else if max_mesh_min_lod > min_lod {
            Self::Exact(max_mesh_min_lod)
        } else {
            Self::CoarsestPerMesh
        }
    }

    pub(super) fn pick<'f>(
        self,
        face_sets: impl Iterator<Item = &'f FaceSet>,
    ) -> Option<&'f FaceSet> {
        match self {
            Self::Exact(target) => {
                let mut matched = None;
                for face_set in face_sets {
                    if face_set.lod() == target {
                        if face_set.flags == 0 {
                            return Some(face_set);
                        }
                        matched.get_or_insert(face_set);
                    }
                }
                matched
            }
            Self::CoarsestPerMesh => lowest_detail(face_sets),
        }
    }
}

/// The first face set of the coarsest level of detail.
pub(super) fn lowest_detail<'f>(
    face_sets: impl Iterator<Item = &'f FaceSet>,
) -> Option<&'f FaceSet> {
    let mut lowest: Option<&FaceSet> = None;
    for face_set in face_sets {
        if lowest.is_none_or(|best| face_set.lod() > best.lod()) {
            lowest = Some(face_set);
        }
    }
    lowest
}

#[cfg(test)]
mod tests {
    use super::{FaceSet, LodSelection, lowest_detail};

    fn sets(flags: &[u32]) -> Vec<FaceSet> {
        flags
            .iter()
            .enumerate()
            .map(|(offset, &flags)| FaceSet {
                flags,
                strip: false,
                count: 3,
                offset,
                index_size: 16,
            })
            .collect()
    }

    fn picked(set: Option<&FaceSet>) -> Option<usize> {
        set.map(|f| f.offset)
    }

    #[test]
    fn detail_level_picks_the_right_face_set() {
        let lods = sets(&[0x0100_0000, 0, 0x0200_0000, 0x0200_0000, 0]);
        let full = LodSelection::plan([lods.iter()], false);
        let low = LodSelection::plan([lods.iter()], true);
        assert_eq!(picked(full.pick(lods.iter())), Some(1));
        assert_eq!(picked(low.pick(lods.iter())), Some(2));
        assert_eq!(picked(lowest_detail(lods.iter())), Some(2));

        // No plain set: the finest available LOD stands in for full detail.
        let flagged = sets(&[0x0200_0000, 0x0100_0000]);
        let full = LodSelection::plan([flagged.iter()], false);
        let low = LodSelection::plan([flagged.iter()], true);
        assert_eq!(picked(full.pick(flagged.iter())), Some(1));
        assert_eq!(picked(low.pick(flagged.iter())), Some(0));

        // LOD 4 does not wrap back to LOD 0.
        let high_lod = sets(&[0, 0x0400_0000]);
        assert_eq!(high_lod[1].lod(), 4);
        assert_eq!(picked(lowest_detail(high_lod.iter())), Some(1));

        // Motion blur and compressed sets aren't drawn.
        let mut mixed = sets(&[0x8000_0000, 0x4000_0000, 0x0100_0000, 0]);
        mixed[3].count = 0;
        let drawable: Vec<bool> = mixed.iter().map(FaceSet::is_drawable).collect();
        assert_eq!(drawable, [false, false, true, false]);

        assert_eq!(picked(LodSelection::Exact(0).pick([].iter())), None);
        assert_eq!(picked(lowest_detail([].iter())), None);
    }

    #[test]
    fn multi_mesh_lods_pick_one_level_without_stacking() {
        // Like Elden Ring fort assets: LOD0/1 on mesh 0, LOD0-only on mesh 1,
        // and a dedicated LOD2 replacement mesh on mesh 2 (plus LOD4 on mesh 3).
        let m0 = sets(&[0, 0x0100_0000]);
        let m1 = sets(&[0]);
        let m2 = sets(&[0x0200_0000]);
        let m3 = sets(&[0x0400_0000]);
        let meshes = [&m0, &m1, &m2, &m3];

        let full = LodSelection::plan(meshes.iter().map(|m| m.iter()), false);
        assert_eq!(full, LodSelection::Exact(0));
        let full_picks: Vec<_> = meshes.iter().map(|m| picked(full.pick(m.iter()))).collect();
        assert_eq!(full_picks, [Some(0), Some(0), None, None]);

        let low = LodSelection::plan(meshes.iter().map(|m| m.iter()), true);
        assert_eq!(low, LodSelection::Exact(4));
        let low_picks: Vec<_> = meshes.iter().map(|m| picked(low.pick(m.iter()))).collect();
        assert_eq!(low_picks, [None, None, None, Some(0)]);

        // Without dedicated higher-LOD meshes, lowest detail stays per-mesh so
        // LOD0-only submeshes are kept alongside multi-LOD ones.
        let base_meshes = [&m0, &m1];
        let low_base = LodSelection::plan(base_meshes.iter().map(|m| m.iter()), true);
        assert_eq!(low_base, LodSelection::CoarsestPerMesh);
        let base_picks: Vec<_> = base_meshes
            .iter()
            .map(|m| picked(low_base.pick(m.iter())))
            .collect();
        assert_eq!(base_picks, [Some(1), Some(0)]);
    }
}
