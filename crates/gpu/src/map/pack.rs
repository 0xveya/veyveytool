//! All of a map's meshes in one vertex and one index buffer.
use super::MapMeshInput;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct MapVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
}

/// Where a mesh lies in the shared buffers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MeshRange {
    pub first_index: u32,
    pub index_count: u32,
    pub base_vertex: i32,
    pub has_texture: bool,
}

impl MeshRange {
    pub fn indices(&self) -> std::ops::Range<u32> {
        self.first_index..self.first_index + self.index_count
    }
}

pub(super) struct PackedMeshes {
    pub vertices: Vec<MapVertex>,
    pub indices: Vec<u32>,
    pub ranges: Vec<MeshRange>,
}

impl PackedMeshes {
    /// The buffers are never empty, as a GPU buffer can't be.
    pub fn new(meshes: &[MapMeshInput]) -> Self {
        const UNUSED: u32 = u32::MAX;
        let total_indices: usize = meshes.iter().map(|m| m.triangles.len() * 3).sum();
        let mut vertices = Vec::new();
        let mut packed_as = Vec::new();
        let mut indices = Vec::with_capacity(total_indices.max(3));
        let mut ranges = Vec::with_capacity(meshes.len());
        for mesh in meshes {
            ranges.push(MeshRange {
                first_index: indices.len() as u32,
                index_count: mesh.triangles.len() as u32 * 3,
                base_vertex: vertices.len() as i32,
                has_texture: mesh.texture.is_some(),
            });
            // Models keep the vertices of every detail level; only those the
            // triangles use are worth GPU memory.
            let base = vertices.len();
            packed_as.clear();
            packed_as.resize(mesh.positions.len(), UNUSED);
            indices.extend(mesh.triangles.as_flattened().iter().map(|&vertex| {
                let i = vertex as usize;
                if packed_as[i] == UNUSED {
                    packed_as[i] = (vertices.len() - base) as u32;
                    vertices.push(MapVertex {
                        pos: mesh.positions[i],
                        uv: mesh.uvs.get(i).copied().unwrap_or_default(),
                    });
                }
                packed_as[i]
            }));
        }
        if vertices.is_empty() {
            vertices.push(MapVertex {
                pos: [0.0; 3],
                uv: [0.0; 2],
            });
        }
        if indices.is_empty() {
            indices.extend_from_slice(&[0, 0, 0]);
        }
        Self {
            vertices,
            indices,
            ranges,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MapVertex, PackedMeshes};
    use crate::map::MapMeshInput;
    use crate::testing::texture;
    use std::sync::Arc;

    #[test]
    fn meshes_lie_back_to_back_with_their_own_indices() {
        let positions = [[1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [3.0, 0.0, 0.0]];
        let texture = Arc::new(texture(1, 1));
        let mesh = |triangles, uvs, texture| MapMeshInput {
            positions: &positions,
            uvs,
            triangles,
            texture,
        };
        let packed = PackedMeshes::new(&[
            mesh(&[[0, 1, 2], [2, 1, 0]], &[[0.5, 0.25]], None),
            mesh(&[], &[], None),
            mesh(&[[2, 0, 2]], &[], Some(&texture)),
        ]);
        let places: Vec<_> = packed
            .ranges
            .iter()
            .map(|r| (r.indices(), r.base_vertex, r.has_texture))
            .collect();
        assert_eq!(
            places,
            [(0..6, 0, false), (6..6, 3, false), (6..9, 3, true)]
        );
        // Indices stay relative to the mesh's base vertex.
        assert_eq!(packed.indices, [0, 1, 2, 2, 1, 0, 0, 1, 0]);
        // Only the vertices in use are kept, in the order they are first used.
        let x: Vec<_> = packed.vertices.iter().map(|v| v.pos[0]).collect();
        assert_eq!(x, [1.0, 2.0, 3.0, 3.0, 1.0]);
        // Missing texture coordinates are zero, not another mesh's.
        assert_eq!(packed.vertices[0].uv, [0.5, 0.25]);
        assert_eq!(packed.vertices[1].uv, [0.0, 0.0]);
    }

    #[test]
    fn an_empty_map_still_has_buffers() {
        let packed = PackedMeshes::new(&[]);
        let origin = MapVertex {
            pos: [0.0; 3],
            uv: [0.0; 2],
        };
        assert_eq!(packed.vertices, [origin]);
        assert_eq!(packed.indices, [0, 0, 0]);
        assert!(packed.ranges.is_empty());
    }
}
