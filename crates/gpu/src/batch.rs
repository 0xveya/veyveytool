//! One frame's geometry and uniforms for the mesh pass, built without a GPU.
use std::ops::Range;
use std::sync::Arc;
use veyveytool_viewport::glam::{Mat4, Vec3};
use veyveytool_viewport::{
    Camera, GroundZone, Mesh, Scene, Texture, is_cutout, light_dir, skin_into, visible,
};

/// Uniform offsets must be multiples of this on every backend.
pub(super) const UNIFORM_ALIGN: usize = 256;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Vertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Globals {
    vp: [[f32; 4]; 4],
    light: [f32; 4],
}

impl Globals {
    pub fn new(camera: &Camera, width: u32, height: u32) -> Self {
        let light = light_dir(camera);
        Self {
            vp: camera
                .view_proj(width as f32 / height as f32)
                .to_cols_array_2d(),
            light: [light.x, light.y, light.z, 0.0],
        }
    }
}

/// How the fragment shader colors one draw.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Material {
    color: [f32; 4],
    k: f32,
    cutout: f32,
    textured: f32,
    /// Flat color without shading (act zones on the ground).
    unlit: f32,
}

pub(super) struct Draw {
    pub indices: Range<u32>,
    pub material: Material,
    pub texture: Option<Arc<Texture>>,
}

#[derive(Default)]
pub(super) struct Batch {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub draws: Vec<Draw>,
}

impl Batch {
    /// The scene's visible meshes, posed, then its act zones on the ground.
    pub fn new(scene: &Scene) -> Self {
        let Scene {
            rig,
            bones,
            root,
            overlay,
            ..
        } = *scene;
        let skin = rig.skin(bones);
        let mut skinned = Vec::new();
        let mut batch = Self::default();
        for (mesh_index, mesh) in rig.flver.meshes.iter().enumerate() {
            if !visible(mesh, overlay) || mesh.triangles.is_empty() {
                continue;
            }
            let texture = rig
                .textures
                .get(mesh_index)
                .cloned()
                .flatten()
                .filter(|_| overlay.textures);
            skinned.clear();
            batch.push_mesh(
                mesh,
                &skin,
                root,
                &mut skinned,
                (overlay.model, rig.light),
                texture,
            );
        }
        for (layer, zone) in overlay.zones.iter().enumerate() {
            batch.push_zone(zone, layer, zone.tint(overlay));
        }
        batch
    }

    fn push_mesh(
        &mut self,
        mesh: &Mesh,
        skin: &[Mat4],
        root: Mat4,
        skinned: &mut Vec<Vec3>,
        (color, light): ([u8; 3], f32),
        texture: Option<Arc<Texture>>,
    ) {
        skin_into(mesh, skin, root, skinned);
        let base = self.vertices.len() as u32;
        self.vertices
            .extend(skinned.iter().zip(&mesh.vertices).map(|(p, v)| Vertex {
                pos: p.to_array(),
                uv: v.uv,
            }));
        let start = self.indices.len() as u32;
        self.indices
            .extend(mesh.triangles.iter().flatten().map(|i| base + i));
        self.draws.push(Draw {
            indices: start..self.indices.len() as u32,
            material: Material {
                color: opaque(color),
                k: light,
                cutout: f32::from(u8::from(is_cutout(&mesh.material, &mesh.mtd))),
                textured: f32::from(u8::from(texture.is_some())),
                unlit: 0.0,
            },
            texture,
        });
    }

    /// A flat tinted ground sector.
    fn push_zone(&mut self, zone: &GroundZone, layer: usize, tint: [u8; 3]) {
        let base = self.vertices.len() as u32;
        let start = self.indices.len() as u32;
        for triangle in zone.fill(layer) {
            self.vertices.extend(triangle.map(|p| Vertex {
                pos: p.to_array(),
                uv: [0.0; 2],
            }));
        }
        self.indices.extend(base..self.vertices.len() as u32);
        self.draws.push(Draw {
            indices: start..self.indices.len() as u32,
            material: Material {
                color: opaque(tint),
                k: 1.0,
                cutout: 0.0,
                textured: 0.0,
                unlit: 1.0,
            },
            texture: None,
        });
    }

    /// Every draw's [`Material`], [`UNIFORM_ALIGN`] apart; never empty, as a
    /// binding can't be.
    pub fn materials(&self) -> Vec<u8> {
        let mut bytes = vec![0u8; self.draws.len().max(1) * UNIFORM_ALIGN];
        for (slot, draw) in bytes
            .as_chunks_mut::<UNIFORM_ALIGN>()
            .0
            .iter_mut()
            .zip(&self.draws)
        {
            slot[..size_of::<Material>()].copy_from_slice(bytemuck::bytes_of(&draw.material));
        }
        bytes
    }

    /// Fails when a buffer, grown to a power of two, would pass `max` bytes.
    pub fn check_size(&self, max: u64) -> anyhow::Result<()> {
        let vertices = (size_of_val(self.vertices.as_slice()) as u64).next_power_of_two();
        let indices = (size_of_val(self.indices.as_slice()) as u64).next_power_of_two();
        anyhow::ensure!(
            vertices <= max && indices <= max,
            "The model needs {} MiB of GPU buffers; this GPU allows {} MiB",
            vertices.max(indices) >> 20,
            max >> 20
        );
        Ok(())
    }
}

fn opaque(rgb: [u8; 3]) -> [f32; 4] {
    let [r, g, b] = rgb.map(|c| c as f32 / 255.0);
    [r, g, b, 1.0]
}

#[cfg(test)]
mod tests {
    use super::{Batch, Globals, Material, UNIFORM_ALIGN, Vertex};
    use crate::testing::{overlay, pose, quad, rig, texture};
    use std::sync::Arc;
    use veyveytool_viewport::glam::{Mat4, Vec3, Vec4};
    use veyveytool_viewport::{Camera, GroundZone, Mesh, Overlay};

    fn material(batch: &Batch, draw: usize) -> Material {
        batch.draws[draw].material
    }

    #[test]
    fn meshes_share_buffers_and_index_their_own_vertices() {
        let rig = rig(vec![quad("a", 0.0), quad("b", 1.0)]);
        let overlay = overlay();
        let batch = Batch::new(&pose(&rig, &overlay, &Camera::fit(rig.bounds(&[]))));
        assert_eq!(batch.vertices.len(), 8);
        let ranges: Vec<_> = batch.draws.iter().map(|d| d.indices.clone()).collect();
        assert_eq!(ranges, [0..6, 6..12]);
        assert_eq!(batch.indices[..6], [0, 1, 2, 2, 1, 3]);
        assert_eq!(batch.indices[6..], [4, 5, 6, 6, 5, 7]);
        assert_eq!(batch.vertices[4].pos, [-1.0, 0.0, 1.0]);
        assert_eq!(batch.vertices[7].uv, [1.0, 1.0]);
    }

    #[test]
    fn the_root_moves_every_vertex() {
        let rig = rig(vec![quad("a", 0.0)]);
        let overlay = overlay();
        let camera = Camera::fit(rig.bounds(&[]));
        let mut scene = pose(&rig, &overlay, &camera);
        scene.root = Mat4::from_translation(Vec3::new(10.0, 0.0, -2.0));
        assert_eq!(Batch::new(&scene).vertices[0].pos, [9.0, 0.0, -2.0]);
    }

    #[test]
    fn hidden_and_empty_meshes_make_no_draw() {
        let empty = Mesh {
            triangles: Vec::new(),
            ..quad("empty", 0.0)
        };
        let mut rig = rig(vec![
            quad("#03#cloak", 0.0),
            empty,
            quad("fx_glow", 0.0),
            quad("body", 0.0),
        ]);
        // Textures stay with their mesh although earlier ones are skipped.
        rig.textures[3] = Some(Arc::new(texture(2, 2)));
        let camera = Camera::fit((Vec3::ZERO, Vec3::ONE));
        let mut overlay = overlay();
        let batch = Batch::new(&pose(&rig, &overlay, &camera));
        assert_eq!((batch.draws.len(), batch.vertices.len()), (1, 4));
        assert!(batch.draws[0].texture.is_some());
        overlay.masks = vec![3];
        overlay.effects = true;
        assert_eq!(Batch::new(&pose(&rig, &overlay, &camera)).draws.len(), 3);
    }

    #[test]
    fn materials_follow_the_texture_switch_and_cutouts() {
        let mut rig = rig(vec![quad("body", 0.0), quad("hair", 0.0)]);
        rig.textures = vec![Some(Arc::new(texture(2, 2))); 2];
        let camera = Camera::fit((Vec3::ZERO, Vec3::ONE));
        let mut overlay = overlay();
        overlay.model = [255, 0, 51];
        let batch = Batch::new(&pose(&rig, &overlay, &camera));
        let body = material(&batch, 0);
        assert_eq!(body.color, [1.0, 0.0, 0.2, 1.0]);
        assert_eq!((body.textured, body.cutout, body.unlit), (1.0, 0.0, 0.0));
        assert_eq!(material(&batch, 1).cutout, 1.0);
        overlay.textures = false;
        let batch = Batch::new(&pose(&rig, &overlay, &camera));
        assert!(batch.draws.iter().all(|d| d.texture.is_none()));
        assert_eq!(material(&batch, 0).textured, 0.0);
    }

    #[test]
    fn zones_are_unlit_triangles_after_the_meshes() {
        let rig = rig(vec![quad("a", 0.0)]);
        let overlay = Overlay {
            zones: vec![GroundZone {
                from: 1.0,
                to: 3.0,
                start: 0.0,
                end: 90.0,
                strength: 1.0,
            }],
            ..overlay()
        };
        let camera = Camera::fit((Vec3::ZERO, Vec3::ONE));
        let batch = Batch::new(&pose(&rig, &overlay, &camera));
        let zone = &batch.draws[1];
        assert_eq!(zone.material.unlit, 1.0);
        assert_eq!(zone.indices, 6..batch.indices.len() as u32);
        assert_eq!(zone.indices.len(), overlay.zones[0].fill(0).len() * 3);
        for &i in &batch.indices[6..] {
            let [x, y, z] = batch.vertices[i as usize].pos;
            assert!(y < 0.0, "under the grid");
            assert!((0.99..3.01).contains(&x.hypot(z)), "{x} {z}");
        }
    }

    #[test]
    fn material_uniforms_are_aligned_and_never_empty() {
        assert_eq!(Batch::default().materials(), vec![0u8; UNIFORM_ALIGN]);
        let rig = rig(vec![quad("a", 0.0), quad("hair", 0.0)]);
        let overlay = overlay();
        let camera = Camera::fit((Vec3::ZERO, Vec3::ONE));
        let batch = Batch::new(&pose(&rig, &overlay, &camera));
        let bytes = batch.materials();
        assert_eq!(bytes.len(), 2 * UNIFORM_ALIGN);
        for (i, draw) in batch.draws.iter().enumerate() {
            let at = i * UNIFORM_ALIGN;
            // Uniform buffers hold vec4-aligned structs.
            assert_eq!(size_of::<Material>() % 16, 0);
            let read: Material = bytemuck::pod_read_unaligned(&bytes[at..at + 32]);
            assert_eq!(read, draw.material);
        }
    }

    #[test]
    fn a_model_past_the_buffer_limit_is_an_error() {
        let rig = rig(vec![quad("a", 0.0)]);
        let overlay = overlay();
        let camera = Camera::fit((Vec3::ZERO, Vec3::ONE));
        let mut batch = Batch::new(&pose(&rig, &overlay, &camera));
        // 4 vertices of 20 bytes grow to 128.
        batch.check_size(128).unwrap();
        assert!(batch.check_size(127).is_err());
        batch.vertices = vec![
            Vertex {
                pos: [0.0; 3],
                uv: [0.0; 2]
            };
            1 << 17
        ];
        let error = batch.check_size(1 << 20).unwrap_err().to_string();
        assert_eq!(
            error,
            "The model needs 4 MiB of GPU buffers; this GPU allows 1 MiB"
        );
    }

    #[test]
    fn the_camera_target_projects_to_the_middle_of_the_frame() {
        let camera = Camera::fit((Vec3::ZERO, Vec3::splat(2.0)));
        let globals = Globals::new(&camera, 640, 360);
        // The camera works in a Z-mirrored space.
        let target = camera.target * Vec3::new(1.0, 1.0, -1.0);
        let clip: Vec4 = Mat4::from_cols_array_2d(&globals.vp) * target.extend(1.0);
        assert!((clip.x / clip.w).abs() < 1e-4 && (clip.y / clip.w).abs() < 1e-4);
        assert!((0.0..1.0).contains(&(clip.z / clip.w)));
    }
}
