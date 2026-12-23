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
    pub fn read(
        r: &Reader,
        budget: &mut Budget,
        count_at: usize,
        offset_at: usize,
    ) -> Result<Self> {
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

    /// 0 is the most detailed level.
    fn lod(&self) -> u32 {
        (self.flags >> 24) & 0x3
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

/// The first face set without any flag (the plain full-detail one), else the
/// first of all.
pub(super) fn full_detail<'f>(face_sets: impl Iterator<Item = &'f FaceSet>) -> Option<&'f FaceSet> {
    let mut first = None;
    for face_set in face_sets {
        if face_set.flags == 0 {
            return Some(face_set);
        }
        first.get_or_insert(face_set);
    }
    first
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
    use super::{FaceSet, full_detail, lowest_detail};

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
        assert_eq!(picked(full_detail(lods.iter())), Some(1));
        assert_eq!(picked(lowest_detail(lods.iter())), Some(2));

        // No plain set: the first one stands in for full detail.
        let flagged = sets(&[0x0200_0000, 0x0100_0000]);
        assert_eq!(picked(full_detail(flagged.iter())), Some(0));
        assert_eq!(picked(lowest_detail(flagged.iter())), Some(0));

        // Motion blur and compressed sets aren't drawn.
        let mut mixed = sets(&[0x8000_0000, 0x4000_0000, 0x0100_0000, 0]);
        mixed[3].count = 0;
        let drawable: Vec<bool> = mixed.iter().map(FaceSet::is_drawable).collect();
        assert_eq!(drawable, [false, false, true, false]);

        assert_eq!(picked(full_detail([].iter())), None);
        assert_eq!(picked(lowest_detail([].iter())), None);
    }
}
