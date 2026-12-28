//! Geometry-only parsing for 3D map and environment rendering.
use super::tables::{Buffer, FaceSet, Header, IndexList, LodSelection};
use super::{
    Budget, Flver, MAX_DECODED_ITEMS, MAX_VERTICES, StaticFlver, StaticMesh, member_size,
    read_f32_le, read_u32_le,
};
use anyhow::{Result, ensure};
use veyveytool_arena::{Arena, ArenaVec, scratch_parser};
use veyveytool_formats::reader::Reader;

impl Flver {
    /// Ultra-fast geometry-only FLVER parser for 3D map/environment rendering.
    /// Skips dummies, materials, bones, textures, UVs, and skin weights; only
    /// decodes vertex positions and triangles (picking the lowest-detail LOD
    /// face set when `lowest_lod` is true, or LOD0 otherwise).
    pub fn parse_geometry_only(data: &[u8], lowest_lod: bool) -> Result<StaticFlver> {
        let r = Reader::new(data);
        let header = Header::read(&r)?;
        let version = header.version;
        ensure!(
            version >= 0x20000,
            "only FLVER2 models are supported (got {version:#x})"
        );
        scratch_parser(|arena| {
            let budget = Budget::new(MAX_DECODED_ITEMS);
            let mut at = Header::SIZE;
            // Dummies, materials and bones are skipped without touching them.
            for (count, stride) in [
                (header.dummies, 0x40),
                (header.materials, 0x20),
                (header.bones, 0x80),
            ] {
                at += r.table(at, count, stride)? * stride;
            }
            let mut entries = arena.vec_with_capacity(r.table(at, header.meshes, 0x30)?);
            for _ in 0..header.meshes {
                entries.push(MeshEntry {
                    face_sets: IndexList::read(&r, &budget, at + 0x20, at + 0x24)?,
                    buffers: IndexList::read(&r, &budget, at + 0x28, at + 0x2C)?,
                });
                at += 0x30;
            }
            let face_sets = header.read_face_sets(&r, &mut at, arena)?;
            let buffers = header.read_buffers(&r, &mut at, arena)?;
            let position_offsets = read_position_offsets(&r, &budget, at, header.layouts, arena)?;
            header.check_indices(&r, &face_sets)?;

            let lod = LodSelection::plan(
                entries.iter().map(|entry| {
                    entry
                        .face_sets
                        .iter(data)
                        .filter_map(|index| face_sets.get(index))
                        .filter(|f| f.is_drawable())
                }),
                lowest_lod,
            );

            let mut decoder = Decoder {
                data,
                data_offset: header.data_offset,
                face_sets: &face_sets,
                buffers: &buffers,
                position_offsets: &position_offsets,
                lod,
                budget,
                decoded_vertices: 0,
            };
            let mut meshes = Vec::with_capacity(entries.len());
            for entry in entries {
                meshes.extend(decoder.mesh(&entry)?);
            }
            Ok(StaticFlver {
                bounds: header.bounds,
                meshes,
            })
        })
    }
}

struct MeshEntry {
    face_sets: IndexList,
    buffers: IndexList,
}

/// Byte offset of the position in each layout's vertices, `None` without one.
fn read_position_offsets<'a>(
    r: &Reader,
    budget: &Budget,
    mut at: usize,
    layouts: usize,
    arena: &'a Arena,
) -> Result<ArenaVec<'a, Option<usize>>> {
    let data = r.data();
    let mut offsets = arena.vec_with_capacity(r.table(at, layouts, 0x10)?);
    for _ in 0..layouts {
        let members = r.u32_at(at)? as usize;
        let table = r.u32_at(at + 0x0C)? as usize;
        budget.take(r.table(table, members, 0x14)?)?;
        let mut offset = 0usize;
        let mut position = None;
        for i in 0..members {
            let member = table + i * 0x14;
            let kind = read_u32_le(data, member + 8);
            let semantic = read_u32_le(data, member + 0x0C);
            if semantic == 0 && matches!(kind, 0x02 | 0x03) {
                position = Some(offset);
                break;
            }
            offset += member_size(kind);
        }
        offsets.push(position);
        at += 0x10;
    }
    Ok(offsets)
}

struct Decoder<'a> {
    data: &'a [u8],
    data_offset: usize,
    face_sets: &'a [FaceSet],
    buffers: &'a [Buffer],
    position_offsets: &'a [Option<usize>],
    lod: LodSelection,
    budget: Budget,
    decoded_vertices: usize,
}

impl<'a> Decoder<'a> {
    /// Decodes one mesh, `None` when it has nothing to draw.
    fn mesh(&mut self, entry: &MeshEntry) -> Result<Option<StaticMesh>> {
        let Some(face_set) = self.face_set(&entry.face_sets) else {
            return Ok(None);
        };
        let Some((buffer, position_offset)) = self.position_buffer(&entry.buffers) else {
            return Ok(None);
        };
        let count = buffer.count;
        if count == 0 {
            return Ok(None);
        }
        self.decoded_vertices = self.decoded_vertices.saturating_add(count);
        ensure!(
            self.decoded_vertices <= MAX_VERTICES,
            "meshes decode more than {MAX_VERTICES} vertices"
        );
        self.budget.take(count)?;
        self.budget.take(face_set.count)?;
        let triangles = face_set.triangles(self.data, self.data_offset, count);
        if triangles.is_empty() {
            return Ok(None);
        }
        let start = self.data_offset + buffer.offset + position_offset;
        Ok(
            read_positions(self.data, start, buffer.stride, count).map(|positions| StaticMesh {
                positions,
                triangles,
            }),
        )
    }

    /// The first vertex buffer holding positions and where they are in it.
    fn position_buffer(&self, buffers: &IndexList) -> Option<(&'a Buffer, usize)> {
        buffers.iter(self.data).find_map(|index| {
            let buffer = self.buffers.get(index)?;
            let offset = (*self.position_offsets.get(buffer.layout)?)?;
            (offset + 12 <= buffer.stride).then_some((buffer, offset))
        })
    }

    fn face_set(&self, face_sets: &IndexList) -> Option<&'a FaceSet> {
        let drawable = face_sets
            .iter(self.data)
            .filter_map(|index| self.face_sets.get(index))
            .filter(|f| f.is_drawable());
        self.lod.pick(drawable)
    }
}

/// Reads `count` positions, or `None` if one is not a plausible map coordinate
/// (exotic or corrupt buffers).
fn read_positions(data: &[u8], start: usize, stride: usize, count: usize) -> Option<Vec<[f32; 3]>> {
    let mut positions = Vec::with_capacity(count);
    let mut p = start;
    for _ in 0..count {
        let position = [
            read_f32_le(data, p),
            read_f32_le(data, p + 4),
            read_f32_le(data, p + 8),
        ];
        // NaN and infinities fail the comparison too.
        if !position.iter().all(|c| c.abs() < 10_000.0) {
            return None;
        }
        positions.push(position);
        p += stride;
    }
    Some(positions)
}
