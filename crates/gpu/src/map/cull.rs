//! Which instances a frame draws, decided without a GPU.
use super::pack::MeshRange;
use super::{MapInstanceInput, MapRenderStats, MapView, ViewBasis};
use std::ops::Range;
use veyveytool_viewport::glam::{Mat4, Vec3, Vec4};

/// Instances whose bounding sphere covers less than this many pixels (radius)
/// are not drawn.
const MIN_PIXEL_RADIUS: f32 = 1.0;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct InstanceRaw {
    m0: [f32; 4],
    m1: [f32; 4],
    m2: [f32; 4],
    m3: [f32; 4],
    color: [f32; 4],
    flags: [f32; 4],
}

impl InstanceRaw {
    fn new(instance: &MapInstanceInput, has_texture: bool) -> Self {
        let [m0, m1, m2, m3] = instance.transform.to_cols_array_2d();
        Self {
            m0,
            m1,
            m2,
            m3,
            color: instance.color,
            flags: [if has_texture { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
        }
    }
}

/// Extract 6 Gribb-Hartmann frustum planes (`a*x + b*y + c*z + d >= 0` inside)
/// from a column-major projection-view matrix (`wgpu` Z in `[0, 1]`).
#[inline]
fn frustum_planes(vp: Mat4) -> [Vec4; 6] {
    let r0 = vp.row(0);
    let r1 = vp.row(1);
    let r2 = vp.row(2);
    let r3 = vp.row(3);
    [
        r3 + r0, // left
        r3 - r0, // right
        r3 + r1, // bottom
        r3 - r1, // top
        r2,      // near (z >= 0)
        r3 - r2, // far (z <= w)
    ]
}

#[inline]
fn aabb_in_frustum(aabb: (Vec3, Vec3), planes: &[Vec4; 6]) -> bool {
    let (lo, hi) = aabb;
    for p in planes {
        let px = if p.x >= 0.0 { hi.x } else { lo.x };
        let py = if p.y >= 0.0 { hi.y } else { lo.y };
        let pz = if p.z >= 0.0 { hi.z } else { lo.z };
        if p.x * px + p.y * py + p.z * pz + p.w < 0.0 {
            return false;
        }
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Draw,
    Hidden,
    /// Would cover about a pixel: far out, that is most of a legacy dungeon's
    /// clutter.
    TooSmall,
}

pub(super) struct Culler {
    planes: [Vec4; 6],
    layers: u32,
    /// World heights shown.
    clip: (f32, f32),
    eye: Vec3,
    ortho: bool,
    /// At distance 1, or anywhere when orthographic.
    pixels_per_unit: f32,
}

impl Culler {
    pub fn new(view: &MapView, vp: Mat4, basis: &ViewBasis, clip: (f32, f32)) -> Self {
        let camera = view.camera;
        let half_height = if camera.ortho {
            camera.distance * (camera.fov * 0.5).tan()
        } else {
            (camera.fov * 0.5).tan()
        };
        Self {
            planes: frustum_planes(vp),
            layers: view.layers,
            clip,
            eye: basis.eye,
            ortho: camera.ortho,
            pixels_per_unit: view.height as f32 * 0.5 / half_height.max(1e-4),
        }
    }

    fn judge(&self, instance: &MapInstanceInput) -> Verdict {
        if (instance.layer & self.layers) == 0
            || !aabb_in_frustum(instance.world_aabb, &self.planes)
        {
            return Verdict::Hidden;
        }
        let (lo, hi) = instance.world_aabb;
        if lo.y > self.clip.1 || hi.y < self.clip.0 {
            return Verdict::Hidden;
        }
        let radius = (hi - lo).length() * 0.5;
        let depth = if self.ortho {
            1.0
        } else {
            ((lo + hi) * 0.5).distance(self.eye).max(radius).max(1e-3)
        };
        if radius * self.pixels_per_unit / depth < MIN_PIXEL_RADIUS {
            Verdict::TooSmall
        } else {
            Verdict::Draw
        }
    }
}

/// One instanced draw: a mesh and its run in [`Visible::raw`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct InstancedDraw {
    pub mesh: usize,
    pub instances: Range<u32>,
}

/// The instances to draw, grouped by mesh. Kept between frames for its
/// allocations.
#[derive(Default)]
pub(super) struct Visible {
    /// Instance indices by mesh.
    buckets: Vec<Vec<usize>>,
    pub raw: Vec<InstanceRaw>,
    pub draws: Vec<InstancedDraw>,
}

impl Visible {
    pub fn gather(
        &mut self,
        culler: &Culler,
        meshes: &[MeshRange],
        instances: &[MapInstanceInput],
    ) -> MapRenderStats {
        let mut stats = MapRenderStats {
            total_instances: instances.len(),
            ..Default::default()
        };
        self.buckets.resize_with(meshes.len(), Vec::new);
        self.buckets.iter_mut().for_each(Vec::clear);
        for (index, instance) in instances.iter().enumerate() {
            match culler.judge(instance) {
                Verdict::Draw => {
                    if let Some(bucket) = self.buckets.get_mut(instance.mesh) {
                        bucket.push(index);
                    }
                }
                Verdict::TooSmall => stats.culled_small += 1,
                Verdict::Hidden => {}
            }
        }
        self.raw.clear();
        self.draws.clear();
        for (mesh, (bucket, range)) in self.buckets.iter().zip(meshes).enumerate() {
            if bucket.is_empty() || range.index_count == 0 {
                continue;
            }
            let start = self.raw.len() as u32;
            self.raw.extend(
                bucket
                    .iter()
                    .map(|&i| InstanceRaw::new(&instances[i], range.has_texture)),
            );
            stats.visible_instances += bucket.len();
            stats.visible_triangles += range.index_count as usize / 3 * bucket.len();
            self.draws.push(InstancedDraw {
                mesh,
                instances: start..self.raw.len() as u32,
            });
        }
        stats.draw_calls = self.draws.len();
        stats
    }
}

#[cfg(test)]
mod tests {
    use super::{Culler, InstancedDraw, Verdict, Visible, aabb_in_frustum, frustum_planes};
    use crate::map::pack::MeshRange;
    use crate::map::{MapInstanceInput, MapShading, MapView, ViewBasis};
    use veyveytool_viewport::Camera;
    use veyveytool_viewport::glam::{Mat4, Vec3};

    const NO_CLIP: (f32, f32) = (-1e30, 1e30);

    /// 100 m from the origin, looking at it along the game's -Z.
    fn camera() -> Camera {
        Camera {
            yaw: 0.0,
            pitch: 0.0,
            distance: 100.0,
            target: Vec3::ZERO,
            fov: 0.8,
            ortho: false,
        }
    }

    fn culler(camera: &Camera, layers: u32, clip: (f32, f32)) -> Culler {
        let view = MapView {
            camera,
            width: 1000,
            height: 1000,
            layers,
            shading: MapShading::MatCap,
            show_grid: false,
            show_regions: false,
        };
        Culler::new(&view, camera.view_proj(1.0), &ViewBasis::of(camera), clip)
    }

    fn instance(mesh: usize, center: Vec3, half: f32) -> MapInstanceInput {
        MapInstanceInput {
            mesh,
            layer: 1,
            transform: Mat4::from_translation(center),
            world_aabb: (center - Vec3::splat(half), center + Vec3::splat(half)),
            color: [0.1, 0.2, 0.3, 1.0],
        }
    }

    fn mesh(index_count: u32, has_texture: bool) -> MeshRange {
        MeshRange {
            first_index: 0,
            index_count,
            base_vertex: 0,
            has_texture,
        }
    }

    #[test]
    fn the_frustum_agrees_with_projecting_points() {
        let mut camera = camera();
        for (yaw, pitch, ortho) in [(0.0, 0.0, false), (2.1, 0.5, false), (0.7, -0.9, true)] {
            (camera.yaw, camera.pitch, camera.ortho) = (yaw, pitch, ortho);
            let vp = camera.view_proj(1.5);
            let planes = frustum_planes(vp);
            let mut inside = 0;
            for i in 0..2000 {
                let at = |k: i32| ((i * k) % 401) as f32 - 200.0;
                let p = Vec3::new(at(37), at(91), at(153));
                let clip = vp * p.extend(1.0);
                // Points on the border may round either way.
                let margin = [
                    clip.w - clip.x.abs(),
                    clip.w - clip.y.abs(),
                    clip.z,
                    clip.w - clip.z,
                ]
                .into_iter()
                .fold(f32::MAX, f32::min);
                if margin.abs() > 1e-2 {
                    assert_eq!(aabb_in_frustum((p, p), &planes), margin > 0.0, "{p} {clip}");
                    inside += i32::from(margin > 0.0);
                }
            }
            assert!(inside > 20, "{inside}");
        }
    }

    #[test]
    fn a_box_around_the_camera_is_visible() {
        let planes = frustum_planes(camera().view_proj(1.0));
        let huge = Vec3::splat(5000.0);
        assert!(aabb_in_frustum((-huge, huge), &planes));
    }

    #[test]
    fn layers_heights_and_the_view_hide_instances() {
        let camera = camera();
        let at_origin = instance(0, Vec3::ZERO, 1.0);
        let judge = |layers, clip| culler(&camera, layers, clip).judge(&at_origin);
        assert_eq!(judge(1, NO_CLIP), Verdict::Draw);
        assert_eq!(judge(0b110, NO_CLIP), Verdict::Hidden);
        assert_eq!(judge(0, NO_CLIP), Verdict::Hidden);
        // Boxes that only touch the shown heights stay.
        assert_eq!(judge(1, (1.0, 1e30)), Verdict::Draw);
        assert_eq!(judge(1, (1.1, 1e30)), Verdict::Hidden);
        assert_eq!(judge(1, (-1e30, -1.0)), Verdict::Draw);
        assert_eq!(judge(1, (-1e30, -1.1)), Verdict::Hidden);
        let eye = ViewBasis::of(&camera).eye;
        let behind = instance(0, eye * 2.0, 1.0);
        assert_eq!(culler(&camera, 1, NO_CLIP).judge(&behind), Verdict::Hidden);
    }

    #[test]
    fn instances_about_a_pixel_wide_are_too_small() {
        let mut camera = camera();
        // A meter covers 500 / tan(0.4) / 100 = 11.8 px here.
        let judge = |camera: &Camera, radius: f32| {
            let half = radius / 3f32.sqrt();
            culler(camera, 1, NO_CLIP).judge(&instance(0, Vec3::ZERO, half))
        };
        assert_eq!(judge(&camera, 0.08), Verdict::TooSmall);
        assert_eq!(judge(&camera, 0.09), Verdict::Draw);
        camera.ortho = true;
        assert_eq!(judge(&camera, 0.08), Verdict::TooSmall);
        assert_eq!(judge(&camera, 0.09), Verdict::Draw);
        // Zooming in brings them back.
        camera.distance = 80.0;
        assert_eq!(judge(&camera, 0.08), Verdict::Draw);
    }

    #[test]
    fn instances_are_grouped_by_mesh_for_one_draw_each() {
        let camera = camera();
        let culler = culler(&camera, 1, NO_CLIP);
        let meshes = [mesh(6, false), mesh(0, false), mesh(3, true)];
        let x = |x| Vec3::new(x, 0.0, 0.0);
        let instances = [
            instance(2, x(1.0), 1.0),
            instance(0, x(2.0), 1.0),
            instance(1, x(3.0), 1.0),
            instance(9, x(4.0), 1.0),
            instance(2, x(5.0), 1.0),
            instance(0, x(6.0), 0.01),
        ];
        let mut visible = Visible::default();
        let stats = visible.gather(&culler, &meshes, &instances);
        let draw = |mesh, instances| InstancedDraw { mesh, instances };
        assert_eq!(visible.draws, [draw(0, 0..1), draw(2, 1..3)]);
        let xs: Vec<f32> = visible.raw.iter().map(|r| r.m3[0]).collect();
        assert_eq!(xs, [2.0, 1.0, 5.0]);
        let textured: Vec<f32> = visible.raw.iter().map(|r| r.flags[0]).collect();
        assert_eq!(textured, [0.0, 1.0, 1.0]);
        assert_eq!(stats.total_instances, 6);
        assert_eq!((stats.visible_instances, stats.draw_calls), (3, 2));
        assert_eq!((stats.visible_triangles, stats.culled_small), (4, 1));
    }

    #[test]
    fn nothing_of_the_last_frame_or_scene_is_left_over() {
        let camera = camera();
        let culler = culler(&camera, 1, NO_CLIP);
        let meshes = [mesh(3, false), mesh(3, false)];
        let instances = [instance(0, Vec3::ZERO, 1.0), instance(1, Vec3::ZERO, 1.0)];
        let mut visible = Visible::default();
        visible.gather(&culler, &meshes, &instances);
        let stats = visible.gather(&culler, &meshes[..1], &instances[..1]);
        assert_eq!((stats.draw_calls, visible.raw.len()), (1, 1));
        let stats = visible.gather(&culler, &[], &[]);
        assert_eq!((stats.draw_calls, visible.raw.len()), (0, 0));
        assert!(visible.draws.is_empty());
    }
}
