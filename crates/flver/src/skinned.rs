//! Full parsing: skeleton, dummy polys, materials and skinned meshes.
use super::tables::{Buffer, FaceSet, Header, IndexList, LodSelection};
use super::{
    Bone, Budget, Dummy, Flver, MAX_VERTICES, Member, Mesh, Strings, Vertex, decode_vertex_buffer,
    place_in, read_i32_le, read_u32_le, vec3,
};
use anyhow::{Context, Result, ensure};
use veyveytool_arena::{Arena, ArenaHashMap, ArenaVec, scratch_parser};
use veyveytool_formats::reader::Reader;

impl Flver {
    pub(super) fn parse_within(data: &[u8], items: usize) -> Result<Self> {
        let r = Reader::new(data);
        let header = Header::read(&r)?;
        ensure!(
            header.version >= 0x20000,
            "FLVER0 (Demon's Souls) is not supported"
        );
        scratch_parser(|arena| {
            let mut tables = Tables {
                r: &r,
                header: &header,
                arena,
                budget: Budget::new(items),
                strings: Strings::new(header.unicode, arena),
                at: Header::SIZE,
            };
            let dummies = tables.dummies()?;
            let materials = tables.materials()?;
            let bones = tables.bones()?;
            let entries = tables.meshes()?;
            let face_sets = header.read_face_sets(&r, &mut tables.at, arena)?;
            let buffers = header.read_buffers(&r, &mut tables.at, arena)?;
            let layouts = tables.layouts()?;
            layouts.check(&buffers)?;
            header.check_indices(&r, &face_sets)?;
            let textures = tables.textures()?;

            let lod = LodSelection::plan(
                entries.iter().map(|entry| {
                    entry
                        .face_sets
                        .iter(data)
                        .filter_map(|index| face_sets.get(index))
                        .filter(|f| f.is_drawable())
                }),
                false,
            );

            let mut decoder = Decoder {
                data,
                header: &header,
                arena,
                budget: tables.budget,
                materials: &materials,
                textures: &textures,
                face_sets: &face_sets,
                buffers: &buffers,
                layouts,
                bones: bones.len(),
                lod,
                streams: arena.vec(),
                decoded_vertices: 0,
            };
            let mut meshes = Vec::with_capacity(entries.len());
            for entry in entries {
                meshes.push(decoder.mesh(&entry)?);
            }
            Ok(Self {
                version: header.version,
                bones,
                dummies,
                meshes,
                bounds: header.bounds,
            })
        })
    }
}

struct Material<'a> {
    name: &'a str,
    mtd: &'a str,
    first_texture: usize,
    textures: usize,
}

struct MeshEntry {
    material: usize,
    dynamic: bool,
    default_bone: i32,
    bones: IndexList,
    face_sets: IndexList,
    buffers: IndexList,
}

/// Reads the record tables in file order; `at` is the next table.
struct Tables<'r, 'a> {
    r: &'r Reader<'r>,
    header: &'r Header,
    arena: &'a Arena,
    budget: Budget,
    strings: Strings<'a>,
    at: usize,
}

impl<'a> Tables<'_, 'a> {
    /// The string whose offset is stored at `at`.
    fn string(&mut self, at: usize) -> Result<&'a str> {
        let offset = self.r.u32_at(at)? as usize;
        self.strings.get(self.r, &self.budget, offset)
    }

    fn dummies(&mut self) -> Result<Vec<Dummy>> {
        let r = self.r;
        let mut dummies = Vec::with_capacity(r.table(self.at, self.header.dummies, 0x40)?);
        for _ in 0..self.header.dummies {
            let at = self.at;
            dummies.push(Dummy {
                position: vec3(r, at)?,
                forward: vec3(r, at + 0x10)?,
                upward: vec3(r, at + 0x20)?,
                reference_id: r.i16_at(at + 0x1C)?,
                parent_bone: r.i16_at(at + 0x1E)?,
                attach_bone: r.i16_at(at + 0x2C)?,
            });
            self.at += 0x40;
        }
        Ok(dummies)
    }

    fn materials(&mut self) -> Result<ArenaVec<'a, Material<'a>>> {
        let r = self.r;
        let mut materials =
            self.arena
                .vec_with_capacity(r.table(self.at, self.header.materials, 0x20)?);
        for _ in 0..self.header.materials {
            let at = self.at;
            materials.push(Material {
                name: self.string(at)?,
                mtd: self.string(at + 4)?,
                textures: r.u32_at(at + 8)? as usize,
                first_texture: r.u32_at(at + 12)? as usize,
            });
            self.at += 0x20;
        }
        Ok(materials)
    }

    fn bones(&mut self) -> Result<Vec<Bone>> {
        let r = self.r;
        let mut bones = Vec::with_capacity(r.table(self.at, self.header.bones, 0x80)?);
        for _ in 0..self.header.bones {
            let at = self.at;
            bones.push(Bone {
                name: self.string(at + 0x0C)?.to_owned(),
                translation: vec3(r, at)?,
                rotation: vec3(r, at + 0x10)?,
                parent: r.i16_at(at + 0x1C)?,
                scale: vec3(r, at + 0x20)?,
            });
            self.at += 0x80;
        }
        Ok(bones)
    }

    fn meshes(&mut self) -> Result<ArenaVec<'a, MeshEntry>> {
        let r = self.r;
        let mut entries =
            self.arena
                .vec_with_capacity(r.table(self.at, self.header.meshes, 0x30)?);
        for _ in 0..self.header.meshes {
            let at = self.at;
            entries.push(MeshEntry {
                material: r.u32_at(at + 4)? as usize,
                dynamic: r.u8_at(at)? != 0,
                default_bone: r.i32_at(at + 0x10)?,
                bones: IndexList::read(r, &self.budget, at + 0x14, at + 0x1C)?,
                face_sets: IndexList::read(r, &self.budget, at + 0x20, at + 0x24)?,
                buffers: IndexList::read(r, &self.budget, at + 0x28, at + 0x2C)?,
            });
            self.at += 0x30;
        }
        Ok(entries)
    }

    fn layouts(&mut self) -> Result<Layouts<'a>> {
        let r = self.r;
        let data = r.data();
        let count = r.table(self.at, self.header.layouts, 0x10)?;
        let mut layouts = Layouts {
            arena: self.arena,
            spans: self.arena.vec_with_capacity(count),
            members: self.arena.vec(),
            placed: self.arena.map(),
        };
        for _ in 0..count {
            let members = r.u32_at(self.at)? as usize;
            let table = r.u32_at(self.at + 0x0C)? as usize;
            self.budget.take(r.table(table, members, 0x14)?)?;
            layouts.spans.push((layouts.members.len(), members));
            layouts.members.reserve(members);
            for i in 0..members {
                let member = table + i * 0x14;
                layouts.members.push((
                    read_u32_le(data, member + 8),
                    read_u32_le(data, member + 0x0C),
                ));
            }
            self.at += 0x10;
        }
        Ok(layouts)
    }

    /// `(type, path)` of every texture.
    fn textures(&mut self) -> Result<ArenaVec<'a, (&'a str, &'a str)>> {
        let count = self.r.table(self.at, self.header.textures, 0x20)?;
        let mut textures = self.arena.vec_with_capacity(count);
        for _ in 0..count {
            let path = self.string(self.at)?;
            let kind = self.string(self.at + 4)?;
            textures.push((kind, path));
            self.at += 0x20;
        }
        Ok(textures)
    }
}

/// Vertex layouts and their members' offsets per vertex size.
struct Layouts<'a> {
    arena: &'a Arena,
    /// `(first member, member count)` of each layout.
    spans: ArenaVec<'a, (usize, usize)>,
    /// `(kind, semantic)` of all layouts' members.
    members: ArenaVec<'a, (u32, u32)>,
    placed: ArenaHashMap<'a, (usize, usize), &'a [Member]>,
}

impl<'a> Layouts<'a> {
    fn check(&self, buffers: &[Buffer]) -> Result<()> {
        for (index, buffer) in buffers.iter().enumerate() {
            ensure!(
                buffer.layout < self.spans.len(),
                "vertex buffer {index} uses layout {} of {}",
                buffer.layout,
                self.spans.len()
            );
        }
        Ok(())
    }

    /// The members of `buffer`'s vertices, worked out once per layout and size.
    fn place(&mut self, budget: &Budget, buffer: &Buffer) -> Result<&'a [Member]> {
        let &(start, count) = self
            .spans
            .get(buffer.layout)
            .context("buffer layout index")?;
        let key = (buffer.layout, buffer.stride);
        if let Some(&members) = self.placed.get(&key) {
            return Ok(members);
        }
        budget.take(count)?;
        let layout = &self.members[start..start + count];
        let members: &[Member] = place_in(layout, buffer.stride, self.arena).leak();
        self.placed.insert(key, members);
        Ok(members)
    }
}

/// One vertex buffer of the mesh being decoded.
struct Stream<'a> {
    start: usize,
    stride: usize,
    count: usize,
    layout: &'a [Member],
}

struct Decoder<'d, 'a> {
    data: &'d [u8],
    header: &'d Header,
    arena: &'a Arena,
    budget: Budget,
    materials: &'d [Material<'a>],
    textures: &'d [(&'a str, &'a str)],
    face_sets: &'d [FaceSet],
    buffers: &'d [Buffer],
    layouts: Layouts<'a>,
    /// Bones in the skeleton.
    bones: usize,
    lod: LodSelection,
    streams: ArenaVec<'a, Stream<'a>>,
    decoded_vertices: usize,
}

impl Decoder<'_, '_> {
    fn mesh(&mut self, entry: &MeshEntry) -> Result<Mesh> {
        let first = entry.buffers.iter(self.data).next();
        let Some(first) = first.and_then(|index| self.buffers.get(index)) else {
            return Ok(Mesh::default());
        };
        let count = first.count;
        self.decoded_vertices = self.decoded_vertices.saturating_add(count);
        ensure!(
            self.decoded_vertices <= MAX_VERTICES,
            "meshes decode more than {MAX_VERTICES} vertices"
        );
        let has_bone_indices = self.collect_streams(&entry.buffers, count)?;
        let vertices = self.vertices(count, has_bone_indices, &entry.bones);
        let triangles = self.triangles(&entry.face_sets, count)?;
        let mut mesh = self.material(entry.material)?;
        mesh.dynamic = entry.dynamic;
        mesh.default_bone = entry.default_bone;
        mesh.vertices = vertices;
        mesh.triangles = triangles;
        Ok(mesh)
    }

    /// Fills `streams` with the mesh's buffers, charging the work to decode
    /// them, and returns whether any of them stores bone indices.
    fn collect_streams(&mut self, buffers: &IndexList, vertices: usize) -> Result<bool> {
        self.streams.clear();
        self.streams.reserve(buffers.count);
        let mut has_bone_indices = false;
        for index in buffers.iter(self.data) {
            let buffer = self.buffers.get(index).context("vertex buffer index")?;
            let layout = self.layouts.place(&self.budget, buffer)?;
            let count = buffer.count.min(vertices);
            // Every reference re-reads its vertices, so charge that work too.
            self.budget
                .take(count.saturating_mul(layout.len().max(1)))?;
            has_bone_indices |= count > 0
                && layout
                    .iter()
                    .any(|m| m.semantic == 2 && matches!(m.kind, 0x11 | 0x2F | 0x18));
            self.streams.push(Stream {
                start: self.header.data_offset + buffer.offset,
                stride: buffer.stride,
                count,
                layout,
            });
        }
        Ok(has_bone_indices)
    }

    fn vertices(&self, count: usize, has_bone_indices: bool, bones: &IndexList) -> Vec<Vertex> {
        let inv_uv_factor = if self.header.version >= 0x2000F {
            1.0 / 2048.0
        } else {
            1.0 / 1024.0
        };
        let mut vertices = vec![Vertex::default(); count];
        // Without bone indices the normal's `w` holds the vertex's one bone.
        let mut normal_w = if has_bone_indices {
            None
        } else {
            Some(self.arena.alloc_slice_zeroed::<i32>(count))
        };
        let mut uv_filled = 0usize;
        for stream in self.streams.iter().filter(|s| s.count > 0) {
            let n = stream.count;
            uv_filled = decode_vertex_buffer(
                &self.data[stream.start..stream.start + n * stream.stride],
                stream.stride,
                n,
                stream.layout,
                uv_filled,
                inv_uv_factor,
                &mut vertices[..n],
                normal_w.as_deref_mut().map(|w| &mut w[..n]),
            );
        }

        let skeleton = self.bones;
        if let Some(normal_w) = normal_w {
            for (v, &w) in vertices.iter_mut().zip(normal_w.iter()) {
                v.bones = [w as u16, 0, 0, 0];
                v.weights = [1.0, 0.0, 0.0, 0.0];
            }
        } else if self.header.version <= 0x20010 {
            // Vertex bone indices index the mesh's bone table up to Dark Souls
            // II (0x20010); later versions index the skeleton.
            let table = &self.data[bones.offset..bones.offset + bones.count * 4];
            resolve_bones(&mut vertices, |local| {
                let local = local as usize;
                if local >= bones.count {
                    return None;
                }
                let global = usize::try_from(read_i32_le(table, local * 4)).ok()?;
                (global < skeleton).then_some(global as u16)
            });
        } else {
            resolve_bones(&mut vertices, |bone| {
                ((bone as usize) < skeleton).then_some(bone)
            });
        }
        vertices
    }

    fn triangles(&mut self, face_sets: &IndexList, vertices: usize) -> Result<Vec<[u32; 3]>> {
        let decodable = face_sets
            .iter(self.data)
            .filter_map(|index| self.face_sets.get(index))
            .filter(|f| f.is_drawable());
        let Some(face_set) = self.lod.pick(decodable) else {
            return Ok(Vec::new());
        };
        self.budget.take(face_set.count)?;
        Ok(face_set.triangles(self.data, self.header.data_offset, vertices))
    }

    /// A mesh with only its material's strings and textures filled in.
    fn material(&mut self, index: usize) -> Result<Mesh> {
        let Some(material) = self.materials.get(index) else {
            return Ok(Mesh::default());
        };
        let textures = self
            .textures
            .get(material.first_texture..)
            .map(|t| &t[..material.textures.min(t.len())])
            .unwrap_or_default();
        // Meshes copy their material's strings and textures: charge those copies.
        self.budget.take(
            material.name.len()
                + material.mtd.len()
                + textures
                    .iter()
                    .map(|&(kind, path)| 1 + kind.len() + path.len())
                    .sum::<usize>(),
        )?;
        Ok(Mesh {
            material: material.name.to_owned(),
            mtd: material.mtd.to_owned(),
            textures: textures
                .iter()
                .map(|&(kind, path)| (kind.to_owned(), path.to_owned()))
                .collect(),
            ..Mesh::default()
        })
    }
}

/// Turns the stored bone indices into skeleton indices with `global`. Bones it
/// doesn't know lose their weight; vertices without any weight follow their
/// first bone.
#[inline]
fn resolve_bones(vertices: &mut [Vertex], global: impl Fn(u16) -> Option<u16>) {
    for v in vertices {
        if v.weights == [0.0; 4] {
            v.weights[0] = 1.0;
        }
        for (bone, weight) in v.bones.iter_mut().zip(&mut v.weights) {
            match global(*bone) {
                Some(index) => *bone = index,
                None => {
                    *bone = 0;
                    *weight = 0.0;
                }
            }
        }
    }
}
