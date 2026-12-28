//! One hand-built model through both parsers.
use super::super::{Flver, Mesh, StaticMesh};

/// A quad: one mesh, buffer and layout, two face sets (level 1, then full
/// detail), three bones and a material with one texture.
struct Model {
    version: u32,
    /// `(kind, semantic)`.
    layout: Vec<(u32, u32)>,
    /// Bytes after each vertex's position.
    tails: [[u8; 8]; 4],
    positions: [[f32; 3]; 4],
    /// The mesh's bone table.
    bones: Vec<i32>,
    face_flags: [u32; 2],
    buffer_layout: u32,
}

const QUAD: [[f32; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [1.0, 1.0, 0.0],
];
const POSITION: (u32, u32) = (0x02, 0);
const WEIGHTS_I8: (u32, u32) = (0x10, 1);
const BONES_U8: (u32, u32) = (0x11, 2);
const NORMAL_U8: (u32, u32) = (0x11, 3);

impl Model {
    /// Every vertex uses bone table entries 0 and 1 with weights 1 and 127.
    fn skinned(version: u32) -> Self {
        Self {
            version,
            layout: vec![POSITION, WEIGHTS_I8, BONES_U8],
            tails: [[1, 127, 0, 0, 0, 1, 7, 0]; 4],
            positions: QUAD,
            bones: vec![2, 1],
            face_flags: [0x0100_0000, 0],
            buffer_layout: 0,
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let word = |v: usize| (v as u32).to_le_bytes();
        let face_len = if self.version > 0x20005 { 0x20 } else { 0x10 };
        let material = 0x80;
        let bones = material + 0x20;
        let mesh = bones + 3 * 0x80;
        let faces = mesh + 0x30;
        let buffer = faces + 2 * face_len;
        let layout = buffer + 0x20;
        let texture = layout + 0x10;
        let members = texture + 0x20;
        let bone_table = members + self.layout.len() * 0x14;
        let face_table = bone_table + self.bones.len() * 4;
        let buffer_table = face_table + 8;
        let strings = buffer_table + 4;
        let names: [&[u8]; 4] = [
            b"#02#Skin\0",
            b"skin.mtd\0",
            b"skin_a.tif\0",
            b"g_Diffuse\0",
        ];
        let mut string_at = [strings; 4];
        for i in 1..4 {
            string_at[i] = string_at[i - 1] + names[i - 1].len();
        }
        let data_offset = string_at[3] + names[3].len();
        let indices = 4 * 20;

        let mut out = vec![0u8; data_offset];
        let mut put = |at: usize, bytes: &[u8]| {
            if out.len() < at + bytes.len() {
                out.resize(at + bytes.len(), 0);
            }
            out[at..at + bytes.len()].copy_from_slice(bytes);
        };
        put(0, b"FLVER\0L\0");
        for (at, value) in [
            (0x08, self.version as usize),
            (0x0C, data_offset),
            (0x18, 1),
            (0x1C, 3),
            (0x20, 1),
            (0x24, 1),
            (0x48, 16),
            (0x50, 2),
            (0x54, 1),
            (0x58, 1),
            (material, string_at[0]),
            (material + 4, string_at[1]),
            (material + 8, 1),
            (mesh + 0x10, 2),
            (mesh + 0x14, self.bones.len()),
            (mesh + 0x1C, bone_table),
            (mesh + 0x20, 2),
            (mesh + 0x24, face_table),
            (mesh + 0x28, 1),
            (mesh + 0x2C, buffer_table),
            (faces, self.face_flags[0] as usize),
            (faces + 8, 3),
            (faces + 0x0C, indices),
            (faces + face_len, self.face_flags[1] as usize),
            (faces + face_len + 8, 6),
            (faces + face_len + 0x0C, indices + 6),
            (buffer + 4, self.buffer_layout as usize),
            (buffer + 8, 20),
            (buffer + 0x0C, 4),
            (layout, self.layout.len()),
            (layout + 0x0C, members),
            (texture, string_at[2]),
            (texture + 4, string_at[3]),
            (face_table + 4, 1),
        ] {
            put(at, &word(value));
        }
        for (i, &(kind, semantic)) in self.layout.iter().enumerate() {
            put(members + i * 0x14 + 8, &kind.to_le_bytes());
            put(members + i * 0x14 + 0x0C, &semantic.to_le_bytes());
        }
        for (i, bone) in self.bones.iter().enumerate() {
            put(bone_table + i * 4, &bone.to_le_bytes());
        }
        for (at, name) in string_at.into_iter().zip(names) {
            put(at, name);
        }
        for (i, (position, tail)) in self.positions.iter().zip(&self.tails).enumerate() {
            let at = data_offset + i * 20;
            for (k, c) in position.iter().enumerate() {
                put(at + k * 4, &c.to_le_bytes());
            }
            put(at + 12, tail);
        }
        for (i, index) in [0u16, 1, 2, 0, 1, 2, 2, 1, 3].iter().enumerate() {
            put(data_offset + indices + i * 2, &index.to_le_bytes());
        }
        out
    }

    fn mesh(&self) -> Mesh {
        Flver::parse(&self.bytes()).unwrap().meshes.remove(0)
    }

    fn static_meshes(&self, lowest_lod: bool) -> Vec<StaticMesh> {
        Flver::parse_geometry_only(&self.bytes(), lowest_lod)
            .unwrap()
            .meshes
    }
}

#[test]
fn both_parsers_read_the_same_geometry() {
    // 0x20005 stores the short face set records without an index size.
    for version in [0x20005, 0x2000C, 0x20014] {
        let model = Model::skinned(version);
        let full = model.mesh();
        let positions: Vec<_> = full
            .vertices
            .iter()
            .map(|v| v.position.to_array())
            .collect();
        assert_eq!(positions, QUAD, "{version:#x}");
        assert_eq!(full.triangles, [[0, 1, 2], [2, 1, 3]], "{version:#x}");

        let geometry = model.static_meshes(false).remove(0);
        assert_eq!(geometry.positions, QUAD, "{version:#x}");
        assert_eq!(geometry.triangles, full.triangles, "{version:#x}");
        let coarse = model.static_meshes(true).remove(0);
        assert_eq!(coarse.triangles, [[0, 1, 2]], "{version:#x}");
    }
}

#[test]
fn materials_carry_their_strings_and_textures() {
    let mesh = Model::skinned(0x2000C).mesh();
    assert_eq!(mesh.material, "#02#Skin");
    assert_eq!(mesh.mask(), Some(2));
    assert_eq!(mesh.mtd, "skin.mtd");
    assert_eq!(
        mesh.textures,
        [("g_Diffuse".to_string(), "skin_a.tif".to_string())]
    );
    assert_eq!(mesh.default_bone, 2);
}

#[test]
fn bone_indices_go_through_the_mesh_table_only_in_old_versions() {
    // Third index 7 is outside the table and the skeleton.
    let old = Model::skinned(0x20010).mesh().vertices[0];
    assert_eq!(old.bones, [2, 1, 0, 2]);
    assert_eq!(old.weights, [1.0 / 127.0, 1.0, 0.0, 0.0]);
    let new = Model::skinned(0x20013).mesh().vertices[0];
    assert_eq!(new.bones, [0, 1, 0, 0]);
    assert_eq!(new.weights, [1.0 / 127.0, 1.0, 0.0, 0.0]);

    // Table entries outside the skeleton drop the bone and its weight.
    let mut broken = Model::skinned(0x2000C);
    broken.bones = vec![-1, 3];
    let vertex = broken.mesh().vertices[0];
    assert_eq!(vertex.bones, [0; 4]);
    assert_eq!(vertex.weights, [0.0; 4]);
}

#[test]
fn unweighted_vertices_follow_their_first_bone() {
    let mut model = Model::skinned(0x2000C);
    model.tails[3] = [0, 0, 0, 0, 1, 0, 0, 0];
    let vertex = model.mesh().vertices[3];
    assert_eq!(vertex.bones[0], 1);
    assert_eq!(vertex.weights, [1.0, 0.0, 0.0, 0.0]);
}

#[test]
fn rigid_meshes_take_their_bone_from_the_normal() {
    let mut model = Model::skinned(0x2000C);
    model.layout = vec![POSITION, NORMAL_U8];
    for (i, tail) in model.tails.iter_mut().enumerate() {
        *tail = [9, 9, 9, i as u8, 0, 0, 0, 0];
    }
    for (i, vertex) in model.mesh().vertices.iter().enumerate() {
        assert_eq!(vertex.bones, [i as u16, 0, 0, 0]);
        assert_eq!(vertex.weights, [1.0, 0.0, 0.0, 0.0]);
    }
}

#[test]
fn geometry_only_skips_meshes_it_cannot_draw() {
    for bad in [f32::NAN, f32::NEG_INFINITY, 20_000.0] {
        let mut model = Model::skinned(0x2000C);
        model.positions[2][1] = bad;
        assert!(model.static_meshes(false).is_empty(), "{bad}");
    }
    let mut edge_compressed = Model::skinned(0x2000C);
    edge_compressed.face_flags = [0x4000_0000; 2];
    assert!(edge_compressed.static_meshes(false).is_empty());
    assert!(edge_compressed.mesh().triangles.is_empty());
    let mut no_position = Model::skinned(0x2000C);
    no_position.layout.remove(0);
    assert!(no_position.static_meshes(false).is_empty());
}

#[test]
fn a_buffer_with_an_unknown_layout_fails_only_the_full_parse() {
    let mut model = Model::skinned(0x2000C);
    model.buffer_layout = 5;
    let error = Flver::parse(&model.bytes()).unwrap_err().to_string();
    assert_eq!(error, "vertex buffer 0 uses layout 5 of 1");
    assert!(model.static_meshes(false).is_empty());
}

#[test]
fn records_pointing_past_the_end_are_errors() {
    let bytes = Model::skinned(0x2000C).bytes();
    for len in 0x80..bytes.len() {
        assert!(Flver::parse(&bytes[..len]).is_err(), "{len}");
        assert!(
            Flver::parse_geometry_only(&bytes[..len], true).is_err(),
            "{len}"
        );
    }
}

#[test]
fn separate_lod_meshes_do_not_stack_in_either_parser() {
    // Two meshes sharing one quad buffer: mesh 0 has LOD0 (2 tris), mesh 1 has
    // only LOD2 (1 tri), as Elden Ring fort/asset FLVERs store LODs.
    let word = |v: usize| (v as u32).to_le_bytes();
    let version = 0x2001Au32;
    let face_len = 0x20usize;
    let mesh0 = 0x80;
    let mesh1 = mesh0 + 0x30;
    let face0 = mesh1 + 0x30;
    let face1 = face0 + face_len;
    let buffer = face1 + face_len;
    let layout = buffer + 0x20;
    let member = layout + 0x10;
    let face_table0 = member + 0x14;
    let face_table1 = face_table0 + 4;
    let buffer_table = face_table1 + 4;
    let data_offset = buffer_table + 4;
    let indices = 4 * 12;

    let mut out = vec![0u8; data_offset + indices + 9 * 2];
    let mut put = |at: usize, bytes: &[u8]| out[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, b"FLVER\0L\0");
    for (at, value) in [
        (0x08, version as usize),
        (0x0C, data_offset),
        (0x20, 2), // meshes
        (0x24, 1), // buffers
        (0x48, 16),
        (0x50, 2), // face sets
        (0x54, 1), // layouts
        // mesh 0 -> face_set 0 (LOD0), buffer 0
        (mesh0 + 0x20, 1),
        (mesh0 + 0x24, face_table0),
        (mesh0 + 0x28, 1),
        (mesh0 + 0x2C, buffer_table),
        // mesh 1 -> face_set 1 (LOD2), buffer 0
        (mesh1 + 0x20, 1),
        (mesh1 + 0x24, face_table1),
        (mesh1 + 0x28, 1),
        (mesh1 + 0x2C, buffer_table),
        // face_set 0: LOD0, 6 indices (2 tris)
        (face0, 0),
        (face0 + 8, 6),
        (face0 + 0x0C, indices),
        // face_set 1: LOD2, 3 indices (1 tri)
        (face1, 0x0200_0000),
        (face1 + 8, 3),
        (face1 + 0x0C, indices + 12),
        // buffer 0: stride 12, 4 verts
        (buffer + 8, 12),
        (buffer + 0x0C, 4),
        // layout 0: 1 member (float3 position)
        (layout, 1),
        (layout + 0x0C, member),
        (member + 8, 0x02),
        (face_table0, 0),
        (face_table1, 1),
        (buffer_table, 0),
    ] {
        put(at, &word(value));
    }
    for (i, pos) in QUAD.iter().enumerate() {
        for (k, c) in pos.iter().enumerate() {
            put(data_offset + i * 12 + k * 4, &c.to_le_bytes());
        }
    }
    for (i, idx) in [0u16, 1, 2, 2, 1, 3, 0, 1, 3].iter().enumerate() {
        put(data_offset + indices + i * 2, &idx.to_le_bytes());
    }

    let full = Flver::parse(&out).unwrap();
    assert_eq!(full.meshes[0].triangles, [[0, 1, 2], [2, 1, 3]]);
    assert!(full.meshes[1].triangles.is_empty());

    let hi = Flver::parse_geometry_only(&out, false).unwrap();
    assert_eq!(hi.meshes.len(), 1);
    assert_eq!(hi.meshes[0].triangles, [[0, 1, 2], [2, 1, 3]]);

    let lo = Flver::parse_geometry_only(&out, true).unwrap();
    assert_eq!(lo.meshes.len(), 1);
    assert_eq!(lo.meshes[0].triangles, [[0, 1, 3]]);
}
