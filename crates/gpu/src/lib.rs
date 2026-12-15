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
use veyveytool_viewport::glam::{Mat4, Vec3};
use veyveytool_viewport::{Blend, Camera, EffectDraws, Overlay, Rig, SpriteTextures, Texture};

/// Effects: glows ray-cast per pixel on a full-screen triangle, particles as
/// textured quads. Colors are HDR and tone-mapped like the CPU renderer.
const EFFECTS: &str = r#"
struct Fx { vp: mat4x4<f32>, inv: mat4x4<f32>, size: vec4<f32> };
@group(0) @binding(0) var<uniform> fx: Fx;
@group(1) @binding(0) var sheets: texture_2d_array<f32>;
@group(1) @binding(1) var samp: sampler;

fn tone(hdr: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(1.0) - exp(-max(hdr, vec3<f32>(0.0)) * fx.size.z);
}

struct GOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) sphere: vec4<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
};

@vertex
fn glow_vs(@builtin(vertex_index) i: u32, @location(0) sphere: vec4<f32>, @location(1) color: vec4<f32>) -> GOut {
    var o: GOut;
    let corner = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    o.clip = vec4<f32>(corner, 0.0, 1.0);
    o.sphere = sphere;
    o.color = color;
    return o;
}

struct GFrag {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn glow_fs(i: GOut) -> GFrag {
    let ndc = vec2<f32>(i.clip.x / fx.size.x * 2.0 - 1.0, 1.0 - i.clip.y / fx.size.y * 2.0);
    let o4 = fx.inv * vec4<f32>(ndc, 0.0, 1.0);
    let f4 = fx.inv * vec4<f32>(ndc, 1.0, 1.0);
    let o = o4.xyz / o4.w;
    let d = normalize(f4.xyz / f4.w - o);
    let c = i.sphere.xyz;
    let r = i.sphere.w;
    let oc = o - c;
    let b = dot(oc, d);
    let disc = b * b - (dot(oc, oc) - r * r);
    if (disc <= 0.0) {
        discard;
    }
    let root = sqrt(disc);
    if (-b + root <= 0.0) {
        discard;
    }
    var out: GFrag;
    if (-b - root > 0.0) {
        let p = o + d * (-b - root);
        let clip = fx.vp * vec4<f32>(p, 1.0);
        let edge = 1.0 - abs(dot((p - c) / r, -d));
        out.depth = clamp(clip.z / clip.w, 0.0, 1.0);
        out.color = vec4<f32>(i.color.rgb, i.color.a * (0.16 + 0.6 * edge * edge));
    } else {
        // Seen from inside: a faint veil.
        out.depth = 0.0;
        out.color = vec4<f32>(i.color.rgb, i.color.a * 0.1);
    }
    return out;
}

struct SOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) rect: vec4<f32>,
    @location(3) @interpolate(flat) layer: i32,
    @location(4) @interpolate(flat) mode: u32,
};

@vertex
fn sprite_vs(
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) rect: vec4<f32>,
    @location(4) layer: i32,
    @location(5) mode: u32,
) -> SOut {
    var o: SOut;
    o.clip = fx.vp * vec4<f32>(pos, 1.0);
    o.uv = uv;
    o.color = color;
    o.rect = rect;
    o.layer = layer;
    o.mode = mode;
    return o;
}

@fragment
fn sprite_fs(i: SOut) -> @location(0) vec4<f32> {
    var texel = vec4<f32>(1.0);
    if (i.layer >= 0) {
        texel = textureSample(sheets, samp, i.uv, i.layer);
    } else {
        // A soft round dot.
        let mid = (i.rect.xy + i.rect.zw) * 0.5;
        let half = (i.rect.zw - i.rect.xy) * 0.5;
        let q = (i.uv - mid) / half;
        let k = max(1.0 - dot(q, q), 0.0);
        texel = vec4<f32>(1.0, 1.0, 1.0, k * k);
    }
    let a = clamp(texel.a * i.color.a, 0.0, 1.0);
    if (a <= 0.002) {
        discard;
    }
    let src = tone(texel.rgb * i.color.rgb);
    switch i.mode {
        // Add as a screen: d + (1 - d) * src * a.
        case 1u: { return vec4<f32>(src * a, 1.0); }
        // Subtract: d - src * a.
        case 2u: { return vec4<f32>(src * a, 1.0); }
        // Multiply: d * (1 - a + a * src).
        case 3u: { return vec4<f32>(vec3<f32>(1.0 - a) + src * a, 1.0); }
        default: { return vec4<f32>(src, a); }
    }
}
"#;

/// Layers of the effect texture array are this square size.
const SHEET: u32 = 256;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FxGlobals {
    vp: [[f32; 4]; 4],
    inv: [[f32; 4]; 4],
    /// Width, height, exposure.
    size: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GlowInstance {
    sphere: [f32; 4],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SpriteVertex {
    pos: [f32; 3],
    uv: [f32; 2],
    color: [f32; 4],
    rect: [f32; 4],
    layer: i32,
    mode: u32,
}

fn blend_mode(blend: Blend) -> u32 {
    match blend {
        Blend::Alpha => 0,
        Blend::Add => 1,
        Blend::Subtract => 2,
        Blend::Multiply => 3,
    }
}

/// The effect pipelines, made on the first frame with effects.
struct EffectPipelines {
    glow: wgpu::RenderPipeline,
    /// By [`blend_mode`].
    sprites: [wgpu::RenderPipeline; 4],
    globals_layout: wgpu::BindGroupLayout,
    sheet_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// The uploaded textures: whose (by identity), layer by effect texture id.
    sheets: Option<(usize, HashMap<i32, i32>, wgpu::BindGroup)>,
}

const SHADER: &str = r#"
struct Globals { vp: mat4x4<f32>, light: vec4<f32> };
struct Draw { color: vec4<f32>, k: f32, cutout: f32, textured: f32, unlit: f32 };
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<uniform> d: Draw;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) uv: vec2<f32>,
};

@vertex
fn vs(@location(0) pos: vec3<f32>, @location(1) uv: vec2<f32>) -> Out {
    var o: Out;
    o.clip = g.vp * vec4<f32>(pos, 1.0);
    o.world = pos;
    o.uv = uv;
    return o;
}

@fragment
fn fs(i: Out) -> @location(0) vec4<f32> {
    if (d.unlit > 0.5) {
        return vec4<f32>(d.color.rgb, 1.0);
    }
    let n = normalize(cross(dpdx(i.world), dpdy(i.world)));
    let k = 0.35 + 0.65 * abs(dot(n, g.light.xyz));
    var rgb = d.color.rgb * k;
    if (d.textured > 0.5) {
        let t = textureSample(tex, samp, i.uv);
        if (d.cutout > 0.5 && t.a < 96.0 / 255.0) {
            discard;
        }
        rgb = clamp(t.rgb * k * d.k, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return vec4<f32>(rgb, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 3],
    uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    vp: [[f32; 4]; 4],
    light: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Draw {
    color: [f32; 4],
    k: f32,
    cutout: f32,
    textured: f32,
    /// Flat color without shading (act zones on the ground).
    unlit: f32,
}

/// Uniform offsets must be multiples of this on every backend.
const UNIFORM_ALIGN: u64 = 256;

struct Targets {
    width: u32,
    height: u32,
    color: wgpu::Texture,
    depth: wgpu::Texture,
    color_read: wgpu::Buffer,
    depth_read: wgpu::Buffer,
    row: u32,
}

/// A device and pipeline for the mesh pass. Create once per worker thread.
pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    globals_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    blank: Option<wgpu::BindGroup>,
    textures: HashMap<usize, (Weak<Texture>, wgpu::BindGroup)>,
    targets: Option<Targets>,
    /// Vertex and index buffers kept between frames.
    kept: [Option<wgpu::Buffer>; 2],
    adapter: String,
    limits: wgpu::Limits,
    effects: Option<EffectPipelines>,
    /// Validation or allocation errors wgpu reported (instead of panicking).
    errors: Arc<std::sync::Mutex<Option<String>>>,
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
        .context("No GPU adapter")?;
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
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mesh"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let uniform = |binding, dynamic| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: dynamic,
                min_binding_size: None,
            },
            count: None,
        };
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[uniform(0, false), uniform(1, true)],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mesh"),
            bind_group_layouts: &[Some(&globals_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mesh"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nearest"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let mut gpu = Self {
            blank: None,
            device,
            queue,
            pipeline,
            globals_layout,
            texture_layout,
            sampler,
            textures: HashMap::new(),
            targets: None,
            kept: [None, None],
            effects: None,
            adapter: format!("{} ({:?})", info.name, info.backend),
            limits,
            errors: Default::default(),
        };
        // A 1x1 texture for untextured meshes (the layout needs a binding).
        let white = Texture {
            name: String::new(),
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        };
        let errors = gpu.errors.clone();
        gpu.device
            .on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
                let mut slot = errors.lock().unwrap_or_else(|e| e.into_inner());
                slot.get_or_insert_with(|| error.to_string());
            }));
        gpu.blank = Some(gpu.bind_texture(&white));
        Ok(gpu)
    }

    /// The first error wgpu reported since the last call, as an `Err`.
    fn take_error(&self) -> Result<()> {
        match self.errors.lock().unwrap_or_else(|e| e.into_inner()).take() {
            Some(error) => anyhow::bail!("GPU error: {error}"),
            None => Ok(()),
        }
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
            layout: &self.texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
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
            let row = (width * 4).div_ceil(256) * 256;
            let buffer = |label| {
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: row as u64 * height as u64,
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
                row,
            });
        }
    }

    /// Rasterizes the visible meshes of `rig` posed by `bones` at `width` x
    /// `height` and returns (BGRA color with the overlay background, NDC depth
    /// with `INFINITY` where nothing was drawn).
    #[allow(clippy::too_many_arguments)]
    pub fn meshes(
        &mut self,
        rig: &Rig,
        bones: &[Mat4],
        root: Mat4,
        camera: &Camera,
        overlay: &Overlay,
        width: u32,
        height: u32,
    ) -> Result<(Vec<u8>, Vec<f32>)> {
        anyhow::ensure!(width > 0 && height > 0, "Empty frame");
        let max_side = self.limits.max_texture_dimension_2d;
        anyhow::ensure!(
            width <= max_side && height <= max_side,
            "{width}x{height} exceeds the GPU's {max_side} px limit"
        );
        anyhow::ensure!(
            u64::from(width.div_ceil(64) * 256) * u64::from(height) <= self.limits.max_buffer_size,
            "{width}x{height} read-back exceeds the GPU's buffer limit"
        );
        self.take_error()?;
        let skin = rig.skin(bones);
        let mut vertices: Vec<Vertex> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut skinned: Vec<Vec3> = Vec::new();
        // (index range, draw uniform, texture)
        let mut draws: Vec<(std::ops::Range<u32>, Draw, Option<Arc<Texture>>)> = Vec::new();
        for (mesh_index, mesh) in rig.flver.meshes.iter().enumerate() {
            if !veyveytool_viewport::visible(mesh, overlay) || mesh.triangles.is_empty() {
                continue;
            }
            skinned.clear();
            veyveytool_viewport::skin_into(mesh, &skin, root, &mut skinned);
            let base = vertices.len() as u32;
            vertices.extend(skinned.iter().zip(&mesh.vertices).map(|(p, v)| Vertex {
                pos: p.to_array(),
                uv: v.uv,
            }));
            let start = indices.len() as u32;
            indices.extend(mesh.triangles.iter().flatten().map(|i| base + i));
            let texture = rig
                .textures
                .get(mesh_index)
                .cloned()
                .flatten()
                .filter(|_| overlay.textures);
            let color = overlay.model.map(|c| c as f32 / 255.0);
            draws.push((
                start..indices.len() as u32,
                Draw {
                    color: [color[0], color[1], color[2], 1.0],
                    k: 1.3,
                    cutout: f32::from(u8::from(veyveytool_viewport::is_cutout(
                        &mesh.material,
                        &mesh.mtd,
                    ))),
                    textured: f32::from(u8::from(texture.is_some())),
                    unlit: 0.0,
                },
                texture,
            ));
        }
        // Act zones: flat tinted ground sectors, one draw each.
        for (layer, zone) in overlay.zones.iter().enumerate() {
            let base = vertices.len() as u32;
            let start = indices.len() as u32;
            for triangle in zone.fill(layer) {
                vertices.extend(triangle.map(|p| Vertex {
                    pos: p.to_array(),
                    uv: [0.0; 2],
                }));
            }
            indices.extend(base..vertices.len() as u32);
            let tint = zone.tint(overlay).map(|c| c as f32 / 255.0);
            draws.push((
                start..indices.len() as u32,
                Draw {
                    color: [tint[0], tint[1], tint[2], 1.0],
                    k: 1.0,
                    cutout: 0.0,
                    textured: 0.0,
                    unlit: 1.0,
                },
                None,
            ));
        }
        let vp = camera.view_proj(width as f32 / height as f32);
        let light = veyveytool_viewport::light_dir(camera);
        let globals = Globals {
            vp: vp.to_cols_array_2d(),
            light: [light.x, light.y, light.z, 0.0],
        };
        let globals_buffer = self.uniform_buffer(bytemuck::bytes_of(&globals));
        let mut draw_bytes = vec![0u8; draws.len().max(1) * UNIFORM_ALIGN as usize];
        for (i, (_, draw, _)) in draws.iter().enumerate() {
            let at = i * UNIFORM_ALIGN as usize;
            draw_bytes[at..at + std::mem::size_of::<Draw>()]
                .copy_from_slice(bytemuck::bytes_of(draw));
        }
        let draw_buffer = self.uniform_buffer(&draw_bytes);
        let globals_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.globals_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &draw_buffer,
                        offset: 0,
                        size: std::num::NonZeroU64::new(std::mem::size_of::<Draw>() as u64),
                    }),
                },
            ],
        });
        let textures: Vec<wgpu::BindGroup> = draws
            .iter()
            .map(|(_, _, texture)| match texture {
                Some(texture) => self.texture(texture),
                None => self.blank.clone().expect("blank texture made in new()"),
            })
            .collect();
        self.textures.retain(|_, (weak, _)| weak.strong_count() > 0);
        let max_buffer = self.limits.max_buffer_size;
        let vertex_bytes = (std::mem::size_of_val(vertices.as_slice()) as u64).next_power_of_two();
        let index_bytes = (std::mem::size_of_val(indices.as_slice()) as u64).next_power_of_two();
        anyhow::ensure!(
            vertex_bytes <= max_buffer && index_bytes <= max_buffer,
            "The model needs {} MiB of GPU buffers; this GPU allows {} MiB",
            vertex_bytes.max(index_bytes) >> 20,
            max_buffer >> 20
        );
        let vertex_buffer = self.reuse(
            0,
            bytemuck::cast_slice(&vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let index_buffer = self.reuse(1, bytemuck::cast_slice(&indices), wgpu::BufferUsages::INDEX);
        let bg = overlay.background;
        self.ensure_targets(width, height);
        let targets = self.targets.as_ref().context("GPU targets")?;
        let color_view = targets.color.create_view(&Default::default());
        let depth_view = targets.depth.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("meshes"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(bg[0]) / 255.0,
                            g: f64::from(bg[1]) / 255.0,
                            b: f64::from(bg[2]) / 255.0,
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
            });
            if !draws.is_empty() {
                pass.set_pipeline(&self.pipeline);
                pass.set_vertex_buffer(0, vertex_buffer.slice(..));
                pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                for (i, ((range, _, _), texture)) in draws.iter().zip(&textures).enumerate() {
                    pass.set_bind_group(0, &globals_group, &[(i as u64 * UNIFORM_ALIGN) as u32]);
                    pass.set_bind_group(1, texture, &[]);
                    pass.draw_indexed(range.clone(), 0, 0..1);
                }
            }
        }
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        for (texture, buffer, aspect) in [
            (
                &targets.color,
                &targets.color_read,
                wgpu::TextureAspect::All,
            ),
            (
                &targets.depth,
                &targets.depth_read,
                wgpu::TextureAspect::DepthOnly,
            ),
        ] {
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(targets.row),
                        rows_per_image: Some(height),
                    },
                },
                extent,
            );
        }
        self.queue.submit([encoder.finish()]);
        let row = targets.row as usize;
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
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(5)),
            })
            .context("Wait for the GPU")?;
        self.take_error()?;
        for result in receiver.iter().take(2) {
            result.context("Read the GPU frame")?;
        }
        let pixels = width as usize * height as usize;
        let mut color = Vec::with_capacity(pixels * 4);
        let mut depth = Vec::with_capacity(pixels);
        {
            let data = targets
                .color_read
                .slice(..)
                .get_mapped_range()
                .map_err(|e| anyhow::anyhow!("Map the GPU frame: {e:?}"))?;
            for y in 0..height as usize {
                color.extend_from_slice(&data[y * row..y * row + width as usize * 4]);
            }
            let data = targets
                .depth_read
                .slice(..)
                .get_mapped_range()
                .map_err(|e| anyhow::anyhow!("Map the GPU depth: {e:?}"))?;
            for y in 0..height as usize {
                depth.extend(
                    data[y * row..y * row + width as usize * 4]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|b| {
                            let z = f32::from_le_bytes(*b);
                            if z >= 1.0 { f32::INFINITY } else { z }
                        }),
                );
            }
        }
        targets.color_read.unmap();
        targets.depth_read.unmap();
        Ok((color, depth))
    }

    fn effect_pipelines(&self) -> EffectPipelines {
        let device = &self.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("effects"),
            source: wgpu::ShaderSource::Wgsl(EFFECTS.into()),
        });
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effect globals"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let sheet_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effect sheets"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("effects"),
            bind_group_layouts: &[Some(&globals_layout), Some(&sheet_layout)],
            immediate_size: 0,
        });
        // Tested against the meshes' depth, never written.
        let depth = || {
            Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            })
        };
        let component = |src_factor, dst_factor, operation| wgpu::BlendComponent {
            src_factor,
            dst_factor,
            operation,
        };
        use wgpu::{BlendFactor as F, BlendOperation as O};
        let pipeline = |label: &str,
                        vs: &str,
                        fs: &str,
                        buffers: &[Option<wgpu::VertexBufferLayout>],
                        color: wgpu::BlendComponent| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Bgra8Unorm,
                        blend: Some(wgpu::BlendState {
                            color,
                            alpha: component(F::Zero, F::One, O::Add),
                        }),
                        write_mask: wgpu::ColorWrites::COLOR,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: depth(),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let alpha = component(F::SrcAlpha, F::OneMinusSrcAlpha, O::Add);
        let glow = pipeline(
            "glow",
            "glow_vs",
            "glow_fs",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<GlowInstance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
            })],
            alpha,
        );
        let sprite_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SpriteVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4,
                4 => Sint32, 5 => Uint32
            ],
        })];
        let sprites = [
            alpha,
            component(F::OneMinusDst, F::One, O::Add),
            component(F::One, F::One, O::ReverseSubtract),
            component(F::Zero, F::Src, O::Add),
        ]
        .map(|blend| pipeline("sprites", "sprite_vs", "sprite_fs", &sprite_buffers, blend));
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("effects"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        EffectPipelines {
            glow,
            sprites,
            globals_layout,
            sheet_layout,
            sampler,
            sheets: None,
        }
    }

    /// The effect textures as one array (each layer resized to [`SHEET`]),
    /// uploaded once per texture set.
    fn sheets(&mut self, textures: &SpriteTextures) {
        let key = Arc::as_ptr(&textures.0) as usize;
        let max_layers = self.limits.max_texture_array_layers.min(512) as usize;
        let Some(fx) = self.effects.as_mut() else {
            return;
        };
        if fx.sheets.as_ref().is_some_and(|(k, _, _)| *k == key) {
            return;
        }
        let mut ids: Vec<i32> = textures.0.keys().copied().collect();
        ids.sort_unstable();
        ids.truncate(max_layers);
        let layers = ids.len().max(1) as u32;
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("effect sheets"),
            size: wgpu::Extent3d {
                width: SHEET,
                height: SHEET,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut layer_of = HashMap::new();
        let mut pixels = vec![0u8; (SHEET * SHEET * 4) as usize];
        for (layer, id) in ids.iter().enumerate() {
            let source = &textures.0[id];
            let (w, h) = (source.width.max(1), source.height.max(1));
            if source.rgba.len() < (w * h * 4) as usize {
                continue;
            }
            for y in 0..SHEET {
                let sy = y * h / SHEET;
                for x in 0..SHEET {
                    let sx = x * w / SHEET;
                    let from = ((sy * w + sx) * 4) as usize;
                    let to = ((y * SHEET + x) * 4) as usize;
                    pixels[to..to + 4].copy_from_slice(&source.rgba[from..from + 4]);
                }
            }
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SHEET * 4),
                    rows_per_image: Some(SHEET),
                },
                wgpu::Extent3d {
                    width: SHEET,
                    height: SHEET,
                    depth_or_array_layers: 1,
                },
            );
            layer_of.insert(*id, layer as i32);
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effect sheets"),
            layout: &fx.sheet_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&fx.sampler),
                },
            ],
        });
        fx.sheets = Some((key, layer_of, group));
    }

    /// Composites `draws` over `color` (the frame [`Gpu::meshes`] just drew,
    /// with the CPU overlay on top; BGRA at the same size), depth tested
    /// against the meshes, and writes the result back into `color`.
    pub fn effects(
        &mut self,
        color: &mut [u8],
        draws: &EffectDraws,
        textures: &SpriteTextures,
    ) -> Result<()> {
        self.take_error()?;
        let targets = self.targets.as_ref().context("No mesh pass to draw over")?;
        let (width, height) = (targets.width, targets.height);
        anyhow::ensure!(
            color.len() == width as usize * height as usize * 4,
            "The frame doesn't match the mesh pass"
        );
        if self.effects.is_none() {
            self.effects = Some(self.effect_pipelines());
        }
        self.sheets(textures);
        let fx = self.effects.as_ref().context("effect pipelines")?;
        let layer_of = &fx.sheets.as_ref().context("effect sheets")?.1;
        let globals = FxGlobals {
            vp: draws.vp.to_cols_array_2d(),
            inv: draws.vp.inverse().to_cols_array_2d(),
            size: [
                width as f32,
                height as f32,
                veyveytool_viewport::EFFECT_EXPOSURE,
                0.0,
            ],
        };
        let globals_buffer = self.uniform_buffer(bytemuck::bytes_of(&globals));
        let globals_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &fx.globals_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals_buffer.as_entire_binding(),
            }],
        });
        let glows: Vec<GlowInstance> = draws
            .glows
            .iter()
            .map(|g| GlowInstance {
                sphere: [g.center.x, g.center.y, g.center.z, g.radius],
                // RGB: the BGRA target swaps channels itself.
                color: [
                    f32::from(g.color[0]) / 255.0,
                    f32::from(g.color[1]) / 255.0,
                    f32::from(g.color[2]) / 255.0,
                    g.alpha,
                ],
            })
            .collect();
        let mut vertices: Vec<SpriteVertex> = Vec::with_capacity(draws.quads.len() * 6);
        // (pipeline, vertex range): runs of one blend mode, in draw order.
        let mut runs: Vec<(usize, std::ops::Range<u32>)> = Vec::new();
        for q in &draws.quads {
            let mode = blend_mode(q.blend);
            let layer = layer_of.get(&q.texture).copied().unwrap_or(-1);
            let [[u0, v0], _, [u1, v1], _] = q.uvs;
            let color = q.color;
            let start = vertices.len() as u32;
            for i in [0, 1, 2, 0, 2, 3] {
                vertices.push(SpriteVertex {
                    pos: q.corners[i].to_array(),
                    uv: q.uvs[i],
                    color,
                    rect: [u0, v0, u1, v1],
                    layer,
                    mode,
                });
            }
            match runs.last_mut() {
                Some((m, range)) if *m == mode as usize => range.end = vertices.len() as u32,
                _ => runs.push((mode as usize, start..vertices.len() as u32)),
            }
        }
        let glow_buffer = self.storage(bytemuck::cast_slice(&glows), wgpu::BufferUsages::VERTEX);
        let sprite_buffer =
            self.storage(bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX);
        let targets = self.targets.as_ref().context("GPU targets")?;
        let fx = self.effects.as_ref().context("effect pipelines")?;
        let sheets = &fx.sheets.as_ref().context("effect sheets")?.2;
        // BGRA rows on the CPU, BGRA texture: upload as is.
        self.queue.write_texture(
            targets.color.as_image_copy(),
            color,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let color_view = targets.color.create_view(&Default::default());
        let depth_view = targets.depth.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("effects"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &globals_group, &[]);
            pass.set_bind_group(1, sheets, &[]);
            if !glows.is_empty() {
                pass.set_pipeline(&fx.glow);
                pass.set_vertex_buffer(0, glow_buffer.slice(..));
                pass.draw(0..3, 0..glows.len() as u32);
            }
            if !vertices.is_empty() {
                pass.set_vertex_buffer(0, sprite_buffer.slice(..));
                for (mode, range) in &runs {
                    pass.set_pipeline(&fx.sprites[*mode]);
                    pass.draw(range.clone(), 0..1);
                }
            }
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &targets.color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &targets.color_read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(targets.row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        targets
            .color_read
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(5)),
            })
            .context("Wait for the GPU")?;
        self.take_error()?;
        receiver
            .recv()
            .context("Read the GPU effects")?
            .context("Read the GPU effects")?;
        {
            let data = targets
                .color_read
                .slice(..)
                .get_mapped_range()
                .map_err(|e| anyhow::anyhow!("Map the GPU effects: {e:?}"))?;
            let (row, line) = (targets.row as usize, width as usize * 4);
            for (y, out) in color.chunks_exact_mut(line).enumerate() {
                out.copy_from_slice(&data[y * row..y * row + line]);
            }
        }
        targets.color_read.unmap();
        Ok(())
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
        if !bytes.is_empty() {
            let mut padded = bytes.to_vec();
            padded.resize(size as usize, 0);
            self.queue.write_buffer(&buffer, 0, &padded);
        }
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
        if !bytes.is_empty() {
            let mut padded = bytes.to_vec();
            padded.resize(bytes.len().div_ceil(4) * 4, 0);
            self.queue.write_buffer(&buffer, 0, &padded);
        }
        buffer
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
        let (width, height) = (renderer.width as u32, renderer.height as u32);
        match gpu.meshes(rig, bones, root, camera, overlay, width, height) {
            Ok((color, depth)) => {
                let what = self.what;
                let mut pass = |frame: &mut [u8], draws: &EffectDraws| {
                    gpu.effects(frame, draws, &overlay.sprite_textures)
                        .inspect_err(|error| {
                            eprintln!(
                                "{what}: GPU effects failed, drawing them on the CPU: {error:#}"
                            )
                        })
                        .is_ok()
                };
                renderer
                    .draw_over_with(rig, bones, root, camera, overlay, &color, &depth, &mut pass);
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
