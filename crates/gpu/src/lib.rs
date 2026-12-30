//! GPU mesh pass for the 3D view.
//!
//! [`Gpu::meshes`] rasterizes a posed model's visible meshes offscreen with
//! wgpu (Vulkan, Metal, DX12 or GL) and returns BGRA color and NDC depth in
//! the layout `veyveytool_viewport::Renderer::draw_over` expects, with the
//! act zones' ground fill; the CPU renderer then draws the grid, rings, zone
//! outlines, stand-in player, bones, dummies and hitboxes on top with the
//! same depth test. Shading matches the CPU path:
//! flat per-triangle lighting, nearest texture sampling with wrap, alpha
//! cutout below 96/255, no back-face culling. Skinning stays on the CPU (the
//! same `skin_into` the CPU renderer uses).
//!
//! [`Gpu::effects`] then composites the explosion glows and effect particles
//! over the finished frame (blend states for the games' blend modes, depth
//! tested against the meshes), which the CPU would spend most of a frame on.
//!
//! Everything blocks on the GPU; run it on the frame worker, never in paint.
pub mod map;

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::sync::{Arc, Weak};
use veyveytool_viewport::glam::Mat4;
use veyveytool_viewport::{Camera, EffectDraws, MeshPass, Overlay, Rig, Scene, Texture};

mod batch;
use batch::{Batch, Globals, Material, UNIFORM_ALIGN};
mod effects;
use effects::EffectPipelines;
mod errors;
use errors::DeviceErrors;
mod pipeline;
use pipeline::MeshPipeline;
mod readback;
use readback::{check_frame, copy_out, padded_row, unpad, unpad_depth};
#[cfg(test)]
mod testing;

/// The frame's color and depth images, and the buffers they are read back
/// through.
struct Targets {
    width: u32,
    height: u32,
    color: wgpu::Texture,
    depth: wgpu::Texture,
    color_read: wgpu::Buffer,
    depth_read: wgpu::Buffer,
}

impl Targets {
    /// A pass over both images, cleared to `background` and the far plane.
    fn clear_pass<'e>(
        &self,
        encoder: &'e mut wgpu::CommandEncoder,
        background: [u8; 3],
    ) -> wgpu::RenderPass<'e> {
        let color_view = self.color.create_view(&Default::default());
        let depth_view = self.depth.create_view(&Default::default());
        let [r, g, b] = background.map(|c| f64::from(c) / 255.0);
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("meshes"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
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

/// A device and pipeline for the mesh pass. Create once per worker thread.
pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    mesh: MeshPipeline,
    blank: Option<wgpu::BindGroup>,
    textures: HashMap<usize, (Weak<Texture>, wgpu::BindGroup)>,
    targets: Option<Targets>,
    /// Vertex and index buffers kept between frames.
    kept: [Option<wgpu::Buffer>; 2],
    adapter: String,
    limits: wgpu::Limits,
    effects: Option<EffectPipelines>,
    errors: DeviceErrors,
}

/// This computer has nothing to draw with, as opposed to a device that failed.
#[derive(Debug)]
struct NoAdapter;

impl std::fmt::Display for NoAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("No GPU adapter")
    }
}

impl Gpu {
    /// A GPU device, or an error when none is usable (then use the CPU renderer).
    pub fn new() -> Result<Self> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .context(NoAdapter)?;
        let info = adapter.get_info();
        // The overlay pass needs depth read back; GLES can't copy depth.
        anyhow::ensure!(
            adapter
                .get_downlevel_capabilities()
                .flags
                .contains(wgpu::DownlevelFlags::DEPTH_TEXTURE_AND_BUFFER_COPIES),
            "{} ({:?}) can't read back depth",
            info.name,
            info.backend
        );
        let limits = adapter.limits();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("veyveytool 3D"),
            required_limits: limits.clone(),
            ..Default::default()
        }))
        .context("Open the GPU device")?;
        let errors = DeviceErrors::of(&device);
        let mut gpu = Self {
            blank: None,
            mesh: MeshPipeline::new(&device),
            device,
            queue,
            textures: HashMap::new(),
            targets: None,
            kept: [None, None],
            effects: None,
            adapter: format!("{} ({:?})", info.name, info.backend),
            limits,
            errors,
        };
        // A 1x1 texture for untextured meshes (the layout needs a binding).
        let white = Texture {
            name: String::new(),
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        };
        gpu.blank = Some(gpu.bind_texture(&white));
        Ok(gpu)
    }

    /// The adapter in use, e.g. "NVIDIA GeForce RTX 2060 (Vulkan)".
    pub fn adapter(&self) -> &str {
        &self.adapter
    }

    fn bind_texture(&self, texture: &Texture) -> wgpu::BindGroup {
        let size = wgpu::Extent3d {
            width: texture.width.max(1),
            height: texture.height.max(1),
            depth_or_array_layers: 1,
        };
        let gpu_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(&texture.name),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let expected = size.width as usize * size.height as usize * 4;
        if texture.rgba.len() >= expected {
            self.queue.write_texture(
                gpu_texture.as_image_copy(),
                &texture.rgba[..expected],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size.width * 4),
                    rows_per_image: Some(size.height),
                },
                size,
            );
        }
        let view = gpu_texture.create_view(&Default::default());
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.mesh.texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.mesh.sampler),
                },
            ],
        })
    }

    /// The bind group of a rig texture, uploaded once while it stays alive.
    fn texture(&mut self, texture: &Arc<Texture>) -> wgpu::BindGroup {
        let max_side = self.limits.max_texture_dimension_2d;
        if texture.width > max_side || texture.height > max_side {
            return self.blank.clone().expect("blank texture made in new()");
        }
        let key = Arc::as_ptr(texture) as usize;
        if let Some((weak, group)) = self.textures.get(&key)
            && weak
                .upgrade()
                .is_some_and(|live| Arc::ptr_eq(&live, texture))
        {
            return group.clone();
        }
        let group = self.bind_texture(texture);
        self.textures
            .insert(key, (Arc::downgrade(texture), group.clone()));
        group
    }

    fn ensure_targets(&mut self, width: u32, height: u32) {
        if self
            .targets
            .as_ref()
            .is_none_or(|t| t.width != width || t.height != height)
        {
            let size = wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            };
            let texture = |format, label| {
                self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::COPY_SRC
                        | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
            };
            let buffer = |label| {
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: u64::from(padded_row(width)) * u64::from(height),
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                })
            };
            self.targets = Some(Targets {
                width,
                height,
                color: texture(wgpu::TextureFormat::Bgra8Unorm, "color"),
                depth: texture(wgpu::TextureFormat::Depth32Float, "depth"),
                color_read: buffer("color read"),
                depth_read: buffer("depth read"),
            });
        }
    }

    /// Rasterizes the scene's visible meshes and act zones at `width` x
    /// `height` and returns (BGRA color with the overlay background, NDC depth
    /// with `INFINITY` where nothing was drawn).
    pub fn meshes(
        &mut self,
        scene: &Scene,
        width: u32,
        height: u32,
    ) -> Result<(Vec<u8>, Vec<f32>)> {
        check_frame(width, height, &self.limits)?;
        self.errors.check()?;
        let batch = Batch::new(scene);
        let uniforms = self.uniforms(&batch, &Globals::new(scene.camera, width, height));
        let textures: Vec<wgpu::BindGroup> = batch
            .draws
            .iter()
            .map(|draw| match &draw.texture {
                Some(texture) => self.texture(texture),
                None => self.blank.clone().expect("blank texture made in new()"),
            })
            .collect();
        self.textures.retain(|_, (weak, _)| weak.strong_count() > 0);
        batch.check_size(self.limits.max_buffer_size)?;
        let vertex_buffer = self.reuse(
            0,
            bytemuck::cast_slice(&batch.vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let index_buffer = self.reuse(
            1,
            bytemuck::cast_slice(&batch.indices),
            wgpu::BufferUsages::INDEX,
        );
        self.ensure_targets(width, height);
        let targets = self.targets.as_ref().context("GPU targets")?;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = targets.clear_pass(&mut encoder, scene.overlay.background);
            if !batch.draws.is_empty() {
                pass.set_pipeline(&self.mesh.pipeline);
                pass.set_vertex_buffer(0, vertex_buffer.slice(..));
                pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                for (i, (draw, texture)) in batch.draws.iter().zip(&textures).enumerate() {
                    pass.set_bind_group(0, &uniforms, &[(i * UNIFORM_ALIGN) as u32]);
                    pass.set_bind_group(1, texture, &[]);
                    pass.draw_indexed(draw.indices.clone(), 0, 0..1);
                }
            }
        }
        use wgpu::TextureAspect::{All, DepthOnly};
        copy_out(&mut encoder, &targets.color, All, &targets.color_read);
        copy_out(&mut encoder, &targets.depth, DepthOnly, &targets.depth_read);
        self.queue.submit([encoder.finish()]);
        self.read_frame(targets)
    }

    /// The frame's globals, and all draws' materials picked by dynamic offset.
    fn uniforms(&self, batch: &Batch, globals: &Globals) -> wgpu::BindGroup {
        let globals = self.uniform_buffer(bytemuck::bytes_of(globals));
        let materials = self.uniform_buffer(&batch.materials());
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.mesh.globals_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &materials,
                        offset: 0,
                        size: std::num::NonZeroU64::new(size_of::<Material>() as u64),
                    }),
                },
            ],
        })
    }

    /// Waits for the submitted copies and unpacks them as (color, depth).
    fn read_frame(&self, targets: &Targets) -> Result<(Vec<u8>, Vec<f32>)> {
        // Map both read-backs, then wait for the GPU once.
        let (sender, receiver) = std::sync::mpsc::channel();
        for buffer in [&targets.color_read, &targets.depth_read] {
            let sender = sender.clone();
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    let _ = sender.send(result);
                });
        }
        drop(sender);
        self.errors.wait(&self.device)?;
        for result in receiver.iter().take(2) {
            result.context("Read the GPU frame")?;
        }
        let (width, height) = (targets.width, targets.height);
        let color = {
            let data = targets
                .color_read
                .slice(..)
                .get_mapped_range()
                .map_err(|e| anyhow::anyhow!("Map the GPU frame: {e:?}"))?;
            unpad(&data, width, height)
        };
        let depth = {
            let data = targets
                .depth_read
                .slice(..)
                .get_mapped_range()
                .map_err(|e| anyhow::anyhow!("Map the GPU depth: {e:?}"))?;
            unpad_depth(&data, width, height)
        };
        targets.color_read.unmap();
        targets.depth_read.unmap();
        Ok((color, depth))
    }

    /// A kept buffer (slot 0 vertices, 1 indices) grown when too small, filled with `bytes`.
    fn reuse(&mut self, slot: usize, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let size = (bytes.len().max(16) as u64).div_ceil(4) * 4;
        if self.kept[slot].as_ref().is_none_or(|b| b.size() < size) {
            self.kept[slot] = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: size.next_power_of_two(),
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let buffer = self.kept[slot].clone().expect("just ensured");
        self.write(&buffer, bytes);
        buffer
    }

    fn uniform_buffer(&self, bytes: &[u8]) -> wgpu::Buffer {
        self.storage(bytes, wgpu::BufferUsages::UNIFORM)
    }

    fn storage(&self, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (bytes.len().max(16) as u64).div_ceil(4) * 4,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.write(&buffer, bytes);
        buffer
    }

    /// Fill `buffer` from its start. wgpu writes whole words, so the last few
    /// bytes may need padding.
    fn write(&self, buffer: &wgpu::Buffer, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<4>();
        if !words.is_empty() {
            self.queue.write_buffer(buffer, 0, words.as_flattened());
        }
        if !rest.is_empty() {
            let mut last = [0; 4];
            last[..rest.len()].copy_from_slice(rest);
            self.queue
                .write_buffer(buffer, words.as_flattened().len() as u64, &last);
        }
    }
}

/// One worker's renderer choice: the GPU mesh pass when a device opens
/// (set `VEYVEYTOOL_RENDERER=cpu` to force the CPU), the CPU renderer
/// otherwise. The device opens on the first frame, so a worker that never
/// draws never touches the GPU, and a failed GPU frame switches the worker to
/// the CPU for good. `what` names the worker in the log ("3D view").
pub struct Frames {
    what: &'static str,
    gpu: Option<Gpu>,
    tried: bool,
}

impl Frames {
    pub fn new(what: &'static str) -> Self {
        Self {
            what,
            gpu: None,
            tried: false,
        }
    }

    /// Draws one frame into `renderer` (its size), like
    /// [`veyveytool_viewport::Renderer::draw`]. Returns whether the GPU drew
    /// the meshes.
    pub fn draw(
        &mut self,
        renderer: &mut veyveytool_viewport::Renderer,
        rig: &Rig,
        bones: &[Mat4],
        root: Mat4,
        camera: &Camera,
        overlay: &Overlay,
    ) -> bool {
        if !self.tried {
            self.tried = true;
            if std::env::var("VEYVEYTOOL_RENDERER").as_deref() != Ok("cpu") {
                self.gpu = Gpu::new()
                    .inspect_err(|error| {
                        eprintln!(
                            "{}: GPU unavailable, using the CPU renderer: {error:#}",
                            self.what
                        )
                    })
                    .ok();
            }
        }
        let Some(gpu) = self.gpu.as_mut() else {
            renderer.draw(rig, bones, root, camera, overlay);
            return false;
        };
        let scene = Scene {
            rig,
            bones,
            root,
            camera,
            overlay,
        };
        let size = [renderer.width as u32, renderer.height as u32];
        let bare = overlay.bare();
        let ghost = overlay.ghost.as_ref();
        let ghost = ghost.map(|ghost| ghost.scene(rig, camera, &bare));
        let mut draw = |scene: &Scene| gpu.meshes(scene, size[0], size[1]);
        let drawn =
            draw(&scene).and_then(|model| Ok((model, ghost.as_ref().map(draw).transpose()?)));
        match drawn {
            Ok(((color, depth), ghost)) => {
                let what = self.what;
                let mut effects = |frame: &mut [u8], draws: &EffectDraws| {
                    gpu.effects(frame, draws, &overlay.sprite_textures)
                        .inspect_err(|error| {
                            eprintln!(
                                "{what}: GPU effects failed, drawing them on the CPU: {error:#}"
                            )
                        })
                        .is_ok()
                };
                let meshes = MeshPass {
                    color: &color,
                    depth: &depth,
                    ghost: ghost
                        .as_ref()
                        .map(|(color, depth)| (&color[..], &depth[..])),
                };
                renderer.draw_over_with(&scene, meshes, &mut effects);
                true
            }
            Err(error) => {
                eprintln!(
                    "{}: GPU frame failed, using the CPU renderer: {error:#}",
                    self.what
                );
                self.gpu = None;
                renderer.draw(rig, bones, root, camera, overlay);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::{or_skip, overlay, pose, quad, rig, texture};
    use crate::{Frames, Gpu};
    use std::sync::Arc;
    use veyveytool_viewport::glam::{Mat4, Vec3};
    use veyveytool_viewport::{Camera, Ghost, MeshPass, Overlay, Renderer, View};

    fn facing() -> Camera {
        let mut camera = Camera::fit((Vec3::splat(-1.0), Vec3::splat(2.0)));
        camera.target = Vec3::Y;
        camera.distance = 5.0;
        camera.set_view(View::Front);
        camera
    }

    fn pixel(color: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
        let at = (y * width + x) * 4;
        color[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn an_empty_scene_is_background_at_infinite_depth() {
        let Some(mut gpu) = or_skip(Gpu::new) else {
            return;
        };
        let (rig, camera) = (rig(Vec::new()), facing());
        let overlay = Overlay {
            background: [10, 20, 30],
            ..overlay()
        };
        // 65 px: rows need padding on the way back.
        let (color, depth) = gpu.meshes(&pose(&rig, &overlay, &camera), 65, 3).unwrap();
        assert_eq!(color, [30, 20, 10, 255].repeat(65 * 3));
        assert_eq!(depth, vec![f32::INFINITY; 65 * 3]);
    }

    #[test]
    fn the_nearer_mesh_wins_whatever_the_order() {
        let Some(mut gpu) = or_skip(Gpu::new) else {
            return;
        };
        let camera = facing();
        let overlay = Overlay {
            background: [0; 3],
            ..overlay()
        };
        let mut frame = |zs: [f32; 2]| {
            let mut rig = rig(zs.map(|z| quad("a", z)).to_vec());
            // Green on the mesh at -1, red on the other.
            for (slot, z) in rig.textures.iter_mut().zip(zs) {
                let mut t = texture(1, 1);
                if z > 0.0 {
                    t.rgba = vec![255, 0, 0, 255];
                }
                *slot = Some(Arc::new(t));
            }
            gpu.meshes(&pose(&rig, &overlay, &camera), 96, 96).unwrap()
        };
        let (color, depth) = frame([-1.0, 1.0]);
        let (swapped, swapped_depth) = frame([1.0, -1.0]);
        assert_eq!(color, swapped);
        assert_eq!(depth, swapped_depth);
        let [b, g, r, _] = pixel(&color, 96, 48, 48);
        assert!(g > 100 && r == 0 && b == 0, "{b} {g} {r}");
        assert!(depth[48 * 96 + 48] < 1.0);
        assert_eq!(depth[0], f32::INFINITY);
    }

    #[test]
    fn the_gpu_frame_matches_the_cpu_frame() {
        let Some(mut gpu) = or_skip(Gpu::new) else {
            return;
        };
        let mut rig = rig(vec![quad("body", 0.0), quad("hair", 0.8)]);
        rig.textures[0] = Some(Arc::new(texture(4, 4)));
        let mut camera = Camera::fit((Vec3::splat(-1.0), Vec3::splat(2.0)));
        camera.distance = 7.0;
        let overlay = Overlay {
            grid: true,
            ..overlay()
        };
        let scene = pose(&rig, &overlay, &camera);
        let (w, h) = (200, 150);
        let (color, depth) = gpu.meshes(&scene, w as u32, h as u32).unwrap();
        let (mut cpu, mut mixed) = (Renderer::new(w, h), Renderer::new(w, h));
        cpu.draw(&rig, &[], Mat4::IDENTITY, &camera, &overlay);
        mixed.draw_over(
            &scene,
            MeshPass {
                color: &color,
                depth: &depth,
                ghost: None,
            },
        );
        let differing = cpu
            .color
            .iter()
            .zip(&mixed.color)
            .filter(|(a, b)| a.abs_diff(**b) > 24)
            .count();
        // Edges and texel borders may round differently.
        assert!(
            differing * 50 < cpu.color.len(),
            "{differing} of {}",
            cpu.color.len()
        );
    }

    #[test]
    fn a_ghost_is_drawn_with_and_without_a_device() {
        let on_gpu = || {
            Ok(Frames {
                gpu: Some(Gpu::new()?),
                tried: true,
                ..Frames::new("test")
            })
        };
        let Some(mut on_gpu) = or_skip(on_gpu) else {
            return;
        };
        let mut on_cpu = Frames {
            tried: true,
            ..Frames::new("test")
        };
        let (rig, camera) = (rig(vec![quad("a", 0.0)]), facing());
        let overlay = Overlay {
            ghost: Some(Ghost {
                bones: Arc::default(),
                root: Mat4::from_translation(Vec3::X),
                color: [0, 0, 255],
            }),
            background: [0; 3],
            ..overlay()
        };
        // Beside the model, where only the ghost is.
        let beside = |frames: &mut Frames, is_on_gpu| {
            let mut renderer = Renderer::new(64, 64);
            let drawn = frames.draw(&mut renderer, &rig, &[], Mat4::IDENTITY, &camera, &overlay);
            assert_eq!(drawn, is_on_gpu);
            let at = camera
                .view_proj(1.0)
                .project_point3(Vec3::new(1.5, 1.0, 0.0));
            pixel(&renderer.color, 64, ((at.x + 1.0) * 32.0) as usize, 32)
        };
        let (cpu, gpu) = (beside(&mut on_cpu, false), beside(&mut on_gpu, true));
        assert!(cpu[0] > 0, "{cpu:?}");
        assert!(cpu[0].abs_diff(gpu[0]) <= 3, "{cpu:?} {gpu:?}");
    }

    #[test]
    fn a_refused_frame_leaves_the_device_usable() {
        let Some(mut gpu) = or_skip(Gpu::new) else {
            return;
        };
        let (rig, camera, overlay) = (rig(vec![quad("a", 0.0)]), facing(), overlay());
        let scene = pose(&rig, &overlay, &camera);
        assert!(gpu.meshes(&scene, 0, 10).is_err());
        assert!(gpu.meshes(&scene, u32::MAX / 8, 10).is_err());
        gpu.meshes(&scene, 32, 32).unwrap();
        // A second size replaces the first one's images.
        let (color, depth) = gpu.meshes(&scene, 100, 40).unwrap();
        assert_eq!((color.len(), depth.len()), (100 * 40 * 4, 100 * 40));
    }

    #[test]
    fn frames_draw_with_or_without_a_device() {
        let (rig, camera, overlay) = (rig(vec![quad("a", 0.0)]), facing(), overlay());
        let mut renderer = Renderer::new(64, 64);
        let mut frames = Frames::new("test");
        frames.tried = true;
        let on_gpu = frames.draw(&mut renderer, &rig, &[], Mat4::IDENTITY, &camera, &overlay);
        assert!(!on_gpu);
        let [r, g, b] = overlay.background;
        assert_ne!(pixel(&renderer.color, 64, 32, 32), [b, g, r, 255]);
        assert_eq!(pixel(&renderer.color, 64, 0, 0), [b, g, r, 255]);
    }
}
