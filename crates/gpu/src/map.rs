//! Instanced 3D map/environment renderer on `wgpu` (with CPU fallback).
//!
//! Unique map meshes are uploaded ONCE into a shared vertex/index buffer.
//! Every frame, CPU frustum culling + layer bitmask filtering packs only
//! visible instances into one dynamic instance buffer and renders each unique
//! mesh with a single instanced draw call.
use super::NoAdapter;
use super::errors::DeviceErrors;
use super::readback::{copy_out, padded_row, unpad};
use anyhow::{Context, Result};
use std::sync::Arc;
use veyveytool_viewport::glam::{Mat4, Vec3};
use veyveytool_viewport::{Camera, Texture};

mod cull;
use cull::{Culler, InstanceRaw, Visible};
mod lines;
pub use lines::{build_grid_lines, push_wire_box, push_wire_sphere};
mod pack;
use pack::MeshRange;
mod pipelines;
use pipelines::{MapGlobals, MapPipelines, Mode};
mod upload;
use upload::upload_texture;

/// Visual shading mode for the 3D Map Viewer (inspired by Blender's viewport
/// shading modes for separating foreground and background architecture).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MapShading {
    /// Blender-style studio clay MatCap with rim lighting and atmospheric depth separation.
    #[default]
    MatCap,
    /// Full-resolution albedo textures (falling back to MatCap on untextured meshes).
    Textured,
    /// Foreground-to-background depth ramp with surface bevels for vertical dungeons.
    Depth,
    /// Hidden-line wireframe: solid dark depth pre-pass occludes back geometry so edges stay clean.
    Wireframe,
}

impl MapShading {
    pub const ALL: [Self; 4] = [Self::MatCap, Self::Textured, Self::Depth, Self::Wireframe];

    pub const fn label(self) -> &'static str {
        match self {
            Self::MatCap => "MatCap",
            Self::Textured => "Textured",
            Self::Depth => "Depth",
            Self::Wireframe => "Wireframe",
        }
    }
}

/// Section-cut height that never discards anything.
const NO_CLIP: f32 = 1.0e30;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LineVertex {
    pub pos: [f32; 3],
    pub color: [f32; 4],
}

/// Input mesh description handed to [`MapGpu::upload_scene`].
pub struct MapMeshInput<'a> {
    pub positions: &'a [[f32; 3]],
    pub uvs: &'a [[f32; 2]],
    pub triangles: &'a [[u32; 3]],
    pub texture: Option<&'a Arc<Texture>>,
}

/// Input placed instance handed to [`MapGpu::upload_scene`].
#[derive(Clone, Debug)]
pub struct MapInstanceInput {
    pub mesh: usize,
    pub layer: u32,
    pub transform: Mat4,
    pub world_aabb: (Vec3, Vec3),
    pub color: [f32; 4],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MapRenderStats {
    pub total_instances: usize,
    pub visible_instances: usize,
    pub draw_calls: usize,
    pub visible_triangles: usize,
    /// Instances skipped because they would cover about a pixel.
    pub culled_small: usize,
    pub frame_ms: f64,
    pub gpu: bool,
}

/// One frame of the uploaded scene.
#[derive(Clone, Copy, Debug)]
pub struct MapView<'a> {
    pub camera: &'a Camera,
    pub width: u32,
    pub height: u32,
    /// Bitmask of the [`MapInstanceInput::layer`]s shown.
    pub layers: u32,
    pub shading: MapShading,
    pub show_grid: bool,
    pub show_regions: bool,
}

/// The camera's position and axes in game space (the camera itself works in a
/// Z-mirrored one), for culling, MatCap and fog.
struct ViewBasis {
    eye: Vec3,
    right: Vec3,
    up: Vec3,
}

impl ViewBasis {
    fn of(camera: &Camera) -> Self {
        let mirror = Vec3::new(1.0, 1.0, -1.0);
        let eye = camera.eye();
        let forward = (camera.target - eye).normalize_or_zero();
        let right = forward.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(forward).normalize_or_zero();
        Self {
            eye: eye * mirror,
            right: right * mirror,
            up: up * mirror,
        }
    }
}

struct Targets {
    width: u32,
    height: u32,
    color: wgpu::Texture,
    depth: wgpu::Texture,
    color_read: wgpu::Buffer,
}

/// Line vertices and how many.
type LineBuffer = (wgpu::Buffer, u32);

struct UploadedScene {
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    meshes: Vec<MeshRange>,
    /// By mesh; `None` binds the blank texture.
    textures: Vec<Option<wgpu::BindGroup>>,
    instances: Vec<MapInstanceInput>,
    grid: Option<LineBuffer>,
    regions: Option<LineBuffer>,
}

/// Instanced GPU renderer for full/simplified 3D Souls maps.
pub struct MapGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipelines: MapPipelines,
    blank_bg: wgpu::BindGroup,
    targets: Option<Targets>,
    /// The instance buffer and how many it holds.
    instance_buf: Option<(wgpu::Buffer, usize)>,
    scene: Option<UploadedScene>,
    adapter: String,
    visible: Visible,
    /// World heights shown.
    clip: (f32, f32),
    errors: DeviceErrors,
}

impl MapGpu {
    pub fn new() -> Result<Self> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .context(NoAdapter)?;
        let info = adapter.get_info();
        let supports_wire = adapter
            .features()
            .contains(wgpu::Features::POLYGON_MODE_LINE);
        let required_features = if supports_wire {
            wgpu::Features::POLYGON_MODE_LINE
        } else {
            wgpu::Features::empty()
        };
        let limits = adapter.limits();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("veyveytool 3D map"),
            required_features,
            required_limits: limits,
            ..Default::default()
        }))
        .context("Open GPU device for 3D map")?;

        let errors = DeviceErrors::of(&device);
        let pipelines = MapPipelines::new(&device);
        let blank_tex = Texture {
            name: String::new(),
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 255],
        };
        let blank_bg = upload_texture(&device, &queue, &pipelines, &blank_tex);

        Ok(Self {
            device,
            queue,
            pipelines,
            blank_bg,
            targets: None,
            instance_buf: None,
            scene: None,
            adapter: format!("{} ({:?})", info.name, info.backend),
            visible: Visible::default(),
            clip: (-NO_CLIP, NO_CLIP),
            errors,
        })
    }

    /// Hide all map geometry above this world height (a Blender-style section
    /// cut for looking into interiors from above); `None` shows everything.
    pub fn set_clip_above(&mut self, y: Option<f32>) {
        self.clip.1 = y.filter(|y| y.is_finite()).unwrap_or(NO_CLIP);
    }

    /// Hide geometry below `below` and/or above `above` (`None` disables either side).
    pub fn set_clip_range(&mut self, below: Option<f32>, above: Option<f32>) {
        let below = below.filter(|y| y.is_finite()).unwrap_or(-NO_CLIP);
        let above = above.filter(|y| y.is_finite()).unwrap_or(NO_CLIP);
        self.clip = (below, above);
    }

    pub fn adapter(&self) -> &str {
        &self.adapter
    }

    pub fn supports_wireframe(&self) -> bool {
        self.pipelines.wire.is_some()
    }

    fn ensure_targets(&mut self, width: u32, height: u32) {
        let need = self
            .targets
            .as_ref()
            .is_none_or(|t| t.width != width || t.height != height);
        if !need {
            return;
        }
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let color = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("map_color"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("map_depth"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let color_read = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("map_color_read"),
            size: u64::from(padded_row(width)) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        self.targets = Some(Targets {
            width,
            height,
            color,
            depth,
            color_read,
        });
    }

    /// Render the currently uploaded map scene into a tightly packed BGRA8 buffer.
    /// After an error, such as too little GPU memory for the scene, open a new
    /// `MapGpu`.
    pub fn render(&mut self, view: &MapView) -> Result<(Vec<u8>, MapRenderStats)> {
        let t0 = std::time::Instant::now();
        let view = MapView {
            width: view.width.max(1),
            height: view.height.max(1),
            ..*view
        };
        self.ensure_targets(view.width, view.height);

        let vp = view
            .camera
            .view_proj(view.width as f32 / view.height as f32);
        let basis = ViewBasis::of(view.camera);
        let mode = Mode::of(view.shading, self.supports_wireframe());
        let globals = MapGlobals::new(&view, vp, &basis, self.clip, mode);
        self.pipelines.globals.write(&self.queue, &globals);
        if mode == Mode::WireSolid {
            self.pipelines
                .wire_globals
                .write(&self.queue, &globals.with_mode(Mode::WireEdge));
        }

        let mut stats = match &self.scene {
            Some(scene) => {
                let culler = Culler::new(&view, vp, &basis, self.clip);
                self.visible
                    .gather(&culler, &scene.meshes, &scene.instances)
            }
            None => MapRenderStats::default(),
        };
        self.upload_instances();

        let targets = self.targets.as_ref().expect("targets initialized");
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("map3d_encoder"),
            });
        if let Some(scene) = &self.scene {
            let mut pass = targets.clear_pass(&mut encoder);
            self.draw_meshes(&mut pass, scene, mode);
            self.draw_lines(&mut pass, scene, &view);
        } else {
            targets.clear_pass(&mut encoder);
        }
        copy_out(
            &mut encoder,
            &targets.color,
            wgpu::TextureAspect::All,
            &targets.color_read,
        );
        self.queue.submit(Some(encoder.finish()));
        let bgra = self.read_color(targets)?;
        stats.gpu = true;
        stats.frame_ms = t0.elapsed().as_secs_f64() * 1000.0;
        Ok((bgra, stats))
    }

    /// Writes the visible instances, growing their buffer when needed.
    fn upload_instances(&mut self) {
        let raw = &self.visible.raw;
        let need = raw.len().max(1);
        if self
            .instance_buf
            .as_ref()
            .is_none_or(|(_, capacity)| *capacity < need)
        {
            let capacity = need.next_power_of_two().max(256);
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("map_instances"),
                size: (capacity * size_of::<InstanceRaw>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.instance_buf = Some((buffer, capacity));
        }
        if !raw.is_empty()
            && let Some((buffer, _)) = &self.instance_buf
        {
            self.queue
                .write_buffer(buffer, 0, bytemuck::cast_slice(raw));
        }
    }

    fn draw_meshes(&self, pass: &mut wgpu::RenderPass, scene: &UploadedScene, mode: Mode) {
        let Some((instances, _)) = &self.instance_buf else {
            return;
        };
        if self.visible.draws.is_empty() {
            return;
        }
        let pipelines = &self.pipelines;
        let wireframe = mode == Mode::WireSolid;
        pass.set_pipeline(if wireframe {
            &pipelines.occlude
        } else {
            &pipelines.solid
        });
        pass.set_bind_group(0, &pipelines.globals.group, &[]);
        pass.set_vertex_buffer(0, scene.vbuf.slice(..));
        pass.set_vertex_buffer(1, instances.slice(..));
        pass.set_index_buffer(scene.ibuf.slice(..), wgpu::IndexFormat::Uint32);
        for draw in &self.visible.draws {
            let texture = scene.textures[draw.mesh].as_ref();
            pass.set_bind_group(1, texture.unwrap_or(&self.blank_bg), &[]);
            let mesh = &scene.meshes[draw.mesh];
            pass.draw_indexed(mesh.indices(), mesh.base_vertex, draw.instances.clone());
        }
        // Pass 2 of hidden-line wireframe: draw crisp edges ONLY on visible front faces!
        if wireframe && let Some(wire) = &pipelines.wire {
            pass.set_pipeline(wire);
            pass.set_bind_group(0, &pipelines.wire_globals.group, &[]);
            pass.set_bind_group(1, &self.blank_bg, &[]);
            for draw in &self.visible.draws {
                let mesh = &scene.meshes[draw.mesh];
                pass.draw_indexed(mesh.indices(), mesh.base_vertex, draw.instances.clone());
            }
        }
    }

    fn draw_lines(&self, pass: &mut wgpu::RenderPass, scene: &UploadedScene, view: &MapView) {
        let grid = scene.grid.as_ref().filter(|_| view.show_grid);
        let regions = scene.regions.as_ref().filter(|_| view.show_regions);
        for (buffer, count) in [grid, regions].into_iter().flatten() {
            pass.set_pipeline(&self.pipelines.line);
            pass.set_bind_group(0, &self.pipelines.globals.group, &[]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..*count, 0..1);
        }
    }

    /// Waits for the submitted copy and unpacks it.
    fn read_color(&self, targets: &Targets) -> Result<Vec<u8>> {
        let slice = targets.color_read.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        self.errors.check()?;
        rx.recv()
            .context("GPU readback channel closed")?
            .context("Map GPU color buffer")?;
        let mapped = slice
            .get_mapped_range()
            .context("Read mapped GPU color buffer")?;
        let bgra = unpad(&mapped, targets.width, targets.height);
        drop(mapped);
        targets.color_read.unmap();
        Ok(bgra)
    }
}

impl Targets {
    fn clear_pass<'e>(&self, encoder: &'e mut wgpu::CommandEncoder) -> wgpu::RenderPass<'e> {
        let color_view = self.color.create_view(&Default::default());
        let depth_view = self.depth.create_view(&Default::default());
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("map3d_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.075,
                        g: 0.082,
                        b: 0.098,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MapGpu, MapInstanceInput, MapMeshInput, MapShading, MapView, ViewBasis, build_grid_lines,
    };
    use crate::testing::{or_skip, texture};
    use std::sync::Arc;
    use veyveytool_viewport::Camera;
    use veyveytool_viewport::glam::{Mat4, Vec3};

    /// Straight down on the origin, 20 m up, 45 px a side.
    fn above(camera: &mut Camera) -> MapView<'_> {
        camera.set_view(veyveytool_viewport::View::Top);
        (camera.target, camera.distance) = (Vec3::ZERO, 20.0);
        MapView {
            camera,
            width: 45,
            height: 45,
            layers: 1,
            shading: MapShading::MatCap,
            show_grid: false,
            show_regions: false,
        }
    }

    fn center(bgra: &[u8]) -> [u8; 3] {
        let at = (22 * 45 + 22) * 4;
        bgra[at..at + 3].try_into().unwrap()
    }

    /// A 2 m floor tile, once at the origin (layer 1) and once 5 m below it
    /// (layer 2).
    fn upload_floor(gpu: &mut MapGpu) {
        let floor = [
            [-1.0, 0.0, -1.0],
            [1.0, 0.0, -1.0],
            [1.0, 0.0, 1.0],
            [-1.0, 0.0, 1.0],
        ];
        let texture = Arc::new(texture(1, 1));
        let mesh = MapMeshInput {
            positions: &floor,
            uvs: &[[0.0; 2]; 4],
            triangles: &[[0, 1, 2], [0, 2, 3]],
            texture: Some(&texture),
        };
        let at = |y: f32, layer| MapInstanceInput {
            mesh: 0,
            layer,
            transform: Mat4::from_translation(Vec3::Y * y),
            world_aabb: (Vec3::new(-1.0, y, -1.0), Vec3::new(1.0, y, 1.0)),
            color: [0.8, 0.2, 0.2, 1.0],
        };
        let grid = build_grid_lines((Vec3::splat(-1.0), Vec3::ONE));
        gpu.upload_scene(&[mesh], vec![at(0.0, 1), at(-5.0, 2)], &grid, &[]);
    }

    #[test]
    fn the_view_basis_is_right_handed_in_game_space() {
        let mut camera = Camera::fit((Vec3::ZERO, Vec3::splat(3.0)));
        (camera.yaw, camera.pitch) = (0.6, 0.4);
        let basis = ViewBasis::of(&camera);
        let vp = camera.view_proj(1.0);
        let screen = |p: Vec3| vp.project_point3(p);
        let ahead = camera.target * Vec3::new(1.0, 1.0, -1.0);
        let middle = screen(ahead);
        // A step along each axis moves the point that way on screen.
        let right = screen(ahead + basis.right) - middle;
        let up = screen(ahead + basis.up) - middle;
        assert!(right.x > 0.01 && right.y.abs() < 1e-3, "{right}");
        assert!(up.y > 0.01 && up.x.abs() < 1e-3, "{up}");
        assert!((basis.eye.distance(ahead) - camera.distance).abs() < 1e-3);
    }

    #[test]
    fn a_frame_before_any_scene_is_plain_background() {
        let Some(mut gpu) = or_skip(MapGpu::new) else {
            return;
        };
        let mut camera = Camera::fit((Vec3::ZERO, Vec3::ONE));
        let mut view = above(&mut camera);
        view.show_grid = true;
        let (bgra, stats) = gpu.render(&view).unwrap();
        assert_eq!(bgra.len(), 45 * 45 * 4);
        assert_eq!(bgra, bgra[..4].repeat(45 * 45));
        assert_eq!(
            (stats.total_instances, stats.draw_calls, stats.gpu),
            (0, 0, true)
        );
        // An unlaid-out pane asks for no pixels.
        (view.width, view.height) = (0, 0);
        assert_eq!(gpu.render(&view).unwrap().0.len(), 4);
    }

    #[test]
    fn layers_clipping_and_shading_change_the_picture() {
        let Some(mut gpu) = or_skip(MapGpu::new) else {
            return;
        };
        let mut camera = Camera::fit((Vec3::ZERO, Vec3::ONE));
        let mut view = above(&mut camera);
        let background = center(&gpu.render(&view).unwrap().0);
        upload_floor(&mut gpu);

        let (bgra, stats) = gpu.render(&view).unwrap();
        assert_ne!(center(&bgra), background);
        assert_eq!((stats.total_instances, stats.visible_instances), (2, 1));
        assert_eq!((stats.draw_calls, stats.visible_triangles), (1, 2));

        view.shading = MapShading::Textured;
        let [b, g, r] = center(&gpu.render(&view).unwrap().0);
        assert!(g > r && g > b, "the texture is green: {b} {g} {r}");

        view.layers = 0b11;
        gpu.set_clip_range(None, Some(-1.0));
        let (bgra, stats) = gpu.render(&view).unwrap();
        assert_eq!(stats.visible_instances, 1);
        assert_ne!(center(&bgra), background);
        gpu.set_clip_range(Some(1.0), None);
        let (bgra, stats) = gpu.render(&view).unwrap();
        assert_eq!((stats.visible_instances, center(&bgra)), (0, background));
        // Not a height: no clipping.
        gpu.set_clip_range(Some(f32::NAN), None);
        assert_eq!(gpu.render(&view).unwrap().1.visible_instances, 2);
    }
}
