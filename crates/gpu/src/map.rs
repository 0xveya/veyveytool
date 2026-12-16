//! Instanced 3D map/environment renderer on `wgpu` (with CPU fallback).
//!
//! Unique map meshes are uploaded ONCE into a shared vertex/index buffer.
//! Every frame, CPU frustum culling + layer bitmask filtering packs only
//! visible instances into one dynamic instance buffer and renders each unique
//! mesh with a single instanced draw call.
use anyhow::{Context, Result};
use std::sync::Arc;
use veyveytool_viewport::glam::{Mat4, Vec3, Vec4};
use veyveytool_viewport::{Camera, Texture};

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

/// Instances whose bounding sphere covers less than this many pixels (radius)
/// are not drawn.
const MIN_PIXEL_RADIUS: f32 = 1.0;

/// Section-cut height that never discards anything.
const NO_CLIP: f32 = 1.0e30;

const MAP_SHADER: &str = r#"
struct MapGlobals {
    vp: mat4x4<f32>,
    eye: vec4<f32>,    // xyz = camera world position, w = fog scale (1 / view_dist)
    sun: vec4<f32>,    // xyz = sun dir, w = mode (0=MatCap, 1=Textured, 2=Depth, 3=WireSolid, 4=WireEdge)
    right: vec4<f32>,  // xyz = camera right basis (for view-space MatCap), w = camera distance
    up: vec4<f32>,     // xyz = camera up basis
    clip: vec4<f32>,   // x = clip below (world Y), y = clip above (world Y)
};

@group(0) @binding(0) var<uniform> globals: MapGlobals;
@group(1) @binding(0) var albedo_tex: texture_2d<f32>;
@group(1) @binding(1) var albedo_samp: sampler;

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) @interpolate(flat) has_tex: f32,
};

@vertex
fn vs_map(
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) m0: vec4<f32>,
    @location(3) m1: vec4<f32>,
    @location(4) m2: vec4<f32>,
    @location(5) m3: vec4<f32>,
    @location(6) color: vec4<f32>,
    @location(7) flags: vec4<f32>,
) -> VOut {
    let model = mat4x4<f32>(m0, m1, m2, m3);
    let wp = model * vec4<f32>(pos, 1.0);
    var out: VOut;
    out.clip = globals.vp * wp;
    out.world_pos = wp.xyz;
    out.uv = uv;
    out.color = color;
    out.has_tex = flags.x;
    return out;
}

@fragment
fn fs_map(in: VOut) -> @location(0) vec4<f32> {
    // Height slice: hide ceilings above `clip.y` and/or lower floors below `clip.x`.
    if (in.world_pos.y > globals.clip.y || in.world_pos.y < globals.clip.x) {
        discard;
    }
    let mode = i32(globals.sun.w + 0.5);
    let bg = vec3<f32>(0.075, 0.082, 0.098);
    let to_eye = globals.eye.xyz - in.world_pos;
    let dist = length(to_eye);
    let view_dir = to_eye / max(dist, 0.0001);
    let fog_t = clamp(1.0 - exp(-dist * globals.eye.w), 0.0, 0.72);

    // Screen-space flat normal flipped to face the camera (handles double-sided FromSoft meshes).
    let dx = dpdx(in.world_pos);
    let dy = dpdy(in.world_pos);
    var n = normalize(cross(dx, dy));
    if (dot(n, view_dir) < 0.0) {
        n = -n;
    }

    // Pass 1 of Hidden-Line Wireframe: dark solid occluder with subtle bevel.
    if (mode == 3) {
        let bevel = 0.09 + 0.07 * max(dot(n, normalize(globals.sun.xyz)), 0.0);
        return vec4<f32>(mix(vec3<f32>(bevel, bevel * 1.05, bevel * 1.15), bg, fog_t * 0.6), 1.0);
    }

    // Pass 2 of Hidden-Line Wireframe: crisp layer-colored edges fading gently into distance.
    if (mode == 4) {
        let edge = mix(in.color.rgb * 1.15, vec3<f32>(0.22, 0.25, 0.30), fog_t * 0.8);
        return vec4<f32>(clamp(edge, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }

    // View-space normal for Blender-style clay MatCap.
    let nx = dot(n, globals.right.xyz);
    let ny = dot(n, globals.up.xyz);
    let nz = clamp(dot(n, view_dir), 0.0, 1.0);

    // Depth-separation mode: foreground warm cream/amber -> midground teal -> background slate-indigo.
    if (mode == 2) {
        let cam_d = max(globals.right.w, 12.0);
        let d = clamp((dist / cam_d - 0.52) / 0.88, 0.0, 1.0);
        let near_c = vec3<f32>(0.98, 0.84, 0.62);
        let mid_c  = vec3<f32>(0.32, 0.68, 0.76);
        let far_c  = vec3<f32>(0.15, 0.20, 0.36);
        var ramp = mix(near_c, mid_c, clamp(d * 2.0, 0.0, 1.0));
        if (d > 0.5) {
            ramp = mix(mid_c, far_c, (d - 0.5) * 2.0);
        }
        let lit = ramp * (0.44 + 0.56 * (0.5 + 0.5 * ny) * (0.68 + 0.32 * nz));
        return vec4<f32>(clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }

    // Textured mode (Full Res) when mesh has a decoded texture.
    if (mode == 1 && in.has_tex > 0.5) {
        let texel = textureSample(albedo_tex, albedo_samp, in.uv);
        if (texel.a < 0.35) {
            discard;
        }
        let sun = normalize(globals.sun.xyz);
        let ndl = max(dot(n, sun), 0.0);
        let hemi = 0.5 + 0.5 * clamp(n.y, -1.0, 1.0);
        let shade = 0.34 + 0.50 * ndl + 0.16 * hemi;
        let col = mix(texel.rgb * shade, bg, fog_t * 0.55);
        return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }

    // Blender Studio Clay MatCap (default / Simplified / untextured fallback):
    // Warm upper-left key + cool lower-right bounce + subtle Fresnel rim + depth fog!
    let key_l = normalize(vec3<f32>(-0.45, 0.62, 0.64));
    let fill_l = normalize(vec3<f32>(0.65, -0.30, 0.55));
    let vn = normalize(vec3<f32>(nx, ny, max(nz, 0.001)));
    let diff_key = max(dot(vn, key_l), 0.0);
    let diff_fill = max(dot(vn, fill_l), 0.0);
    let spec = pow(max(dot(vn, normalize(key_l + vec3<f32>(0.0, 0.0, 1.0))), 0.0), 18.0);
    let rim = pow(1.0 - nz, 2.4);

    let warm_clay = in.color.rgb * vec3<f32>(1.06, 1.01, 0.96);
    let cool_bounce = vec3<f32>(0.18, 0.24, 0.34);
    let shaded = warm_clay * (0.24 + 0.68 * diff_key)
        + cool_bounce * (0.28 * diff_fill + 0.20 * (0.5 - 0.5 * ny))
        + vec3<f32>(0.22, 0.21, 0.19) * spec
        + vec3<f32>(0.26, 0.30, 0.36) * rim * 0.55;

    let final_c = mix(shaded, bg, fog_t * 0.72);
    return vec4<f32>(clamp(final_c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

struct LineOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_line(@location(0) pos: vec3<f32>, @location(1) color: vec4<f32>) -> LineOut {
    var out: LineOut;
    out.clip = globals.vp * vec4<f32>(pos, 1.0);
    out.color = color;
    return out;
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    return in.color;
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MapGlobals {
    vp: [[f32; 4]; 4],
    eye: [f32; 4],
    sun: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    clip: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MapVertex {
    pos: [f32; 3],
    uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct InstanceRaw {
    m0: [f32; 4],
    m1: [f32; 4],
    m2: [f32; 4],
    m3: [f32; 4],
    color: [f32; 4],
    flags: [f32; 4],
}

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

struct MeshSlot {
    first_index: u32,
    index_count: u32,
    base_vertex: i32,
    has_texture: bool,
    bind_group: Option<wgpu::BindGroup>,
}

struct Targets {
    width: u32,
    height: u32,
    color: wgpu::Texture,
    depth: wgpu::Texture,
    color_read: wgpu::Buffer,
    row: u32,
}

struct UploadedScene {
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    slots: Vec<MeshSlot>,
    instances: Vec<MapInstanceInput>,
    grid_vbuf: Option<(wgpu::Buffer, u32)>,
    region_vbuf: Option<(wgpu::Buffer, u32)>,
}

/// Instanced GPU renderer for full/simplified 3D Souls maps.
pub struct MapGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    solid_pipeline: wgpu::RenderPipeline,
    occlude_pipeline: wgpu::RenderPipeline,
    wire_pipeline: Option<wgpu::RenderPipeline>,
    line_pipeline: wgpu::RenderPipeline,
    globals_buf: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    wire_globals_buf: wgpu::Buffer,
    wire_globals_bg: wgpu::BindGroup,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    blank_bg: wgpu::BindGroup,
    targets: Option<Targets>,
    instance_buf: Option<(wgpu::Buffer, usize)>,
    scene: Option<UploadedScene>,
    adapter: String,
    scratch_buckets: Vec<Vec<usize>>,
    scratch_raw: Vec<InstanceRaw>,
    clip_below: f32,
    clip_above: f32,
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

impl MapGpu {
    pub fn new() -> Result<Self> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .context("No GPU adapter for 3D map")?;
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

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("map3d"),
            source: wgpu::ShaderSource::Wgsl(MAP_SHADER.into()),
        });

        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("map_globals"),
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

        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("map_texture"),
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

        let globals_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("map_globals_buf"),
            size: std::mem::size_of::<MapGlobals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("map_globals_bg"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals_buf.as_entire_binding(),
            }],
        });
        let wire_globals_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("map_wire_globals_buf"),
            size: std::mem::size_of::<MapGlobals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let wire_globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("map_wire_globals_bg"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wire_globals_buf.as_entire_binding(),
            }],
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("map_linear"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });

        let map_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("map_pipeline_layout"),
            bind_group_layouts: &[Some(&globals_layout), Some(&texture_layout)],
            immediate_size: 0,
        });

        let make_mesh_pipeline = |polygon_mode: wgpu::PolygonMode,
                                  depth_write: bool,
                                  depth_compare: wgpu::CompareFunction,
                                  bias: wgpu::DepthBiasState,
                                  label: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&map_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_map"),
                    compilation_options: Default::default(),
                    buffers: &[
                        Some(wgpu::VertexBufferLayout {
                            array_stride: std::mem::size_of::<MapVertex>() as u64,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2],
                        }),
                        Some(wgpu::VertexBufferLayout {
                            array_stride: std::mem::size_of::<InstanceRaw>() as u64,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &wgpu::vertex_attr_array![
                                2 => Float32x4,
                                3 => Float32x4,
                                4 => Float32x4,
                                5 => Float32x4,
                                6 => Float32x4,
                                7 => Float32x4,
                            ],
                        }),
                    ],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_map"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Bgra8Unorm,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    polygon_mode,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(depth_compare),
                    stencil: Default::default(),
                    bias,
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        let solid_pipeline = make_mesh_pipeline(
            wgpu::PolygonMode::Fill,
            true,
            wgpu::CompareFunction::Less,
            Default::default(),
            "map_solid",
        );
        // Depth-biased solid pass for hidden-line wireframe occlusion (prevents z-fighting with edges).
        let occlude_pipeline = make_mesh_pipeline(
            wgpu::PolygonMode::Fill,
            true,
            wgpu::CompareFunction::Less,
            wgpu::DepthBiasState {
                constant: 2,
                slope_scale: 1.5,
                clamp: 0.0,
            },
            "map_wire_occlude",
        );
        let wire_pipeline = supports_wire.then(|| {
            make_mesh_pipeline(
                wgpu::PolygonMode::Line,
                false,
                wgpu::CompareFunction::LessEqual,
                Default::default(),
                "map_wire",
            )
        });

        let line_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("map_line_layout"),
            bind_group_layouts: &[Some(&globals_layout)],
            immediate_size: 0,
        });
        let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("map_lines"),
            layout: Some(&line_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_line"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<LineVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_line"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let blank_tex = Texture {
            name: String::new(),
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 255],
        };
        let blank_bg = upload_texture(&device, &queue, &texture_layout, &sampler, &blank_tex);

        Ok(Self {
            device,
            queue,
            solid_pipeline,
            occlude_pipeline,
            wire_pipeline,
            line_pipeline,
            globals_buf,
            globals_bg,
            wire_globals_buf,
            wire_globals_bg,
            texture_layout,
            sampler,
            blank_bg,
            targets: None,
            instance_buf: None,
            scene: None,
            adapter: format!("{} ({:?})", info.name, info.backend),
            scratch_buckets: Vec::new(),
            scratch_raw: Vec::new(),
            clip_below: -NO_CLIP,
            clip_above: NO_CLIP,
        })
    }

    /// Hide all map geometry above this world height (a Blender-style section
    /// cut for looking into interiors from above); `None` shows everything.
    pub fn set_clip_above(&mut self, y: Option<f32>) {
        self.clip_above = y.filter(|y| y.is_finite()).unwrap_or(NO_CLIP);
    }

    /// Hide geometry below `below` and/or above `above` (`None` disables either side).
    pub fn set_clip_range(&mut self, below: Option<f32>, above: Option<f32>) {
        self.clip_below = below.filter(|y| y.is_finite()).unwrap_or(-NO_CLIP);
        self.clip_above = above.filter(|y| y.is_finite()).unwrap_or(NO_CLIP);
    }

    pub fn adapter(&self) -> &str {
        &self.adapter
    }

    pub fn supports_wireframe(&self) -> bool {
        self.wire_pipeline.is_some()
    }

    /// Pack all unique map meshes into a single static vertex + index buffer and
    /// upload textures once. Subsequent frames only update instance matrices.
    pub fn upload_scene(
        &mut self,
        meshes: &[MapMeshInput<'_>],
        instances: Vec<MapInstanceInput>,
        grid_lines: &[LineVertex],
        region_lines: &[LineVertex],
    ) {
        let total_verts: usize = meshes.iter().map(|m| m.positions.len()).sum();
        let total_indices: usize = meshes.iter().map(|m| m.triangles.len() * 3).sum();
        let mut vertices = Vec::with_capacity(total_verts.max(1));
        let mut indices = Vec::with_capacity(total_indices.max(3));
        let mut slots = Vec::with_capacity(meshes.len());

        let mut tex_cache: std::collections::HashMap<usize, wgpu::BindGroup> =
            std::collections::HashMap::new();

        for mesh in meshes {
            let base_vertex = vertices.len() as i32;
            let first_index = indices.len() as u32;
            for (i, &pos) in mesh.positions.iter().enumerate() {
                let uv = mesh.uvs.get(i).copied().unwrap_or([0.0, 0.0]);
                vertices.push(MapVertex { pos, uv });
            }
            for &[a, b, c] in mesh.triangles {
                indices.push(a);
                indices.push(b);
                indices.push(c);
            }
            let index_count = indices.len() as u32 - first_index;
            let (has_texture, bind_group) = match mesh.texture {
                Some(tex) => {
                    let ptr = Arc::as_ptr(tex) as usize;
                    let bg = tex_cache
                        .entry(ptr)
                        .or_insert_with(|| {
                            upload_texture(
                                &self.device,
                                &self.queue,
                                &self.texture_layout,
                                &self.sampler,
                                tex,
                            )
                        })
                        .clone();
                    (true, Some(bg))
                }
                None => (false, None),
            };
            slots.push(MeshSlot {
                first_index,
                index_count,
                base_vertex,
                has_texture,
                bind_group,
            });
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

        let vbuf = self.create_buffer_init(
            "map_vbuf",
            bytemuck::cast_slice(&vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let ibuf = self.create_buffer_init(
            "map_ibuf",
            bytemuck::cast_slice(&indices),
            wgpu::BufferUsages::INDEX,
        );

        let grid_vbuf = (!grid_lines.is_empty()).then(|| {
            (
                self.create_buffer_init(
                    "map_grid",
                    bytemuck::cast_slice(grid_lines),
                    wgpu::BufferUsages::VERTEX,
                ),
                grid_lines.len() as u32,
            )
        });
        let region_vbuf = (!region_lines.is_empty()).then(|| {
            (
                self.create_buffer_init(
                    "map_regions",
                    bytemuck::cast_slice(region_lines),
                    wgpu::BufferUsages::VERTEX,
                ),
                region_lines.len() as u32,
            )
        });

        self.scratch_buckets.resize_with(slots.len(), Vec::new);
        self.scene = Some(UploadedScene {
            vbuf,
            ibuf,
            slots,
            instances,
            grid_vbuf,
            region_vbuf,
        });
    }

    fn create_buffer_init(
        &self,
        label: &str,
        bytes: &[u8],
        usage: wgpu::BufferUsages,
    ) -> wgpu::Buffer {
        let size = (bytes.len().max(16)).div_ceil(4) * 4;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: size as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !bytes.is_empty() {
            if bytes.len() == size {
                self.queue.write_buffer(&buf, 0, bytes);
            } else {
                let mut padded = bytes.to_vec();
                padded.resize(size, 0);
                self.queue.write_buffer(&buf, 0, &padded);
            }
        }
        buf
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
        let row = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let color_read = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("map_color_read"),
            size: u64::from(row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        self.targets = Some(Targets {
            width,
            height,
            color,
            depth,
            color_read,
            row,
        });
    }

    /// Render the currently uploaded map scene into a tightly packed BGRA8 buffer.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        camera: &Camera,
        width: u32,
        height: u32,
        visible_layers: u32,
        shading: MapShading,
        show_grid: bool,
        show_regions: bool,
    ) -> Result<(Vec<u8>, MapRenderStats)> {
        let t0 = std::time::Instant::now();
        let width = width.max(1);
        let height = height.max(1);
        self.ensure_targets(width, height);

        let vp = camera.view_proj(width as f32 / height as f32);
        let planes = frustum_planes(vp);

        // Camera position and view basis for MatCap and depth fog. The camera
        // works in a Z-mirrored space; instances and shading use game space.
        let mirror = Vec3::new(1.0, 1.0, -1.0);
        let view_eye = camera.eye();
        let forward = (camera.target - view_eye).normalize_or_zero();
        let right = forward.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(forward).normalize_or_zero();
        let (eye, right, up) = (view_eye * mirror, right * mirror, up * mirror);
        let fog_scale = 1.0 / (camera.distance * 2.4).max(40.0);
        // Instances smaller than about a pixel on screen are skipped: far out,
        // that is most of a legacy dungeon's clutter.
        let half_height = if camera.ortho {
            camera.distance * (camera.fov * 0.5).tan()
        } else {
            (camera.fov * 0.5).tan()
        };
        let pixels_per_unit = height as f32 * 0.5 / half_height.max(1e-4);

        let wire_hidden_line = shading == MapShading::Wireframe && self.wire_pipeline.is_some();
        let mode_id = match shading {
            MapShading::MatCap => 0.0,
            MapShading::Textured => 1.0,
            MapShading::Depth => 2.0,
            MapShading::Wireframe => {
                if wire_hidden_line {
                    3.0
                } else {
                    0.0
                }
            }
        };

        let globals = MapGlobals {
            vp: vp.to_cols_array_2d(),
            eye: [eye.x, eye.y, eye.z, fog_scale],
            sun: [0.45, 0.82, 0.36, mode_id],
            right: [right.x, right.y, right.z, camera.distance.max(12.0)],
            up: [up.x, up.y, up.z, 0.0],
            clip: [self.clip_below, self.clip_above, 0.0, 0.0],
        };
        self.queue
            .write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&globals));

        if wire_hidden_line {
            let wire_globals = MapGlobals {
                sun: [0.45, 0.82, 0.36, 4.0],
                ..globals
            };
            self.queue
                .write_buffer(&self.wire_globals_buf, 0, bytemuck::bytes_of(&wire_globals));
        }

        let mut stats = MapRenderStats {
            gpu: true,
            ..Default::default()
        };

        // Cull instances against layer bitmask + camera frustum and bucket by unique mesh.
        let mut draw_ranges: Vec<(usize, u32, u32)> = Vec::new();
        if let Some(scene) = &self.scene {
            stats.total_instances = scene.instances.len();
            for b in &mut self.scratch_buckets {
                b.clear();
            }
            if self.scratch_buckets.len() < scene.slots.len() {
                self.scratch_buckets
                    .resize_with(scene.slots.len(), Vec::new);
            }
            for (idx, inst) in scene.instances.iter().enumerate() {
                if (inst.layer & visible_layers) == 0 {
                    continue;
                }
                if !aabb_in_frustum(inst.world_aabb, &planes) {
                    continue;
                }
                let (lo, hi) = inst.world_aabb;
                if lo.y > self.clip_above || hi.y < self.clip_below {
                    continue;
                }
                let radius = (hi - lo).length() * 0.5;
                let depth = if camera.ortho {
                    1.0
                } else {
                    ((lo + hi) * 0.5).distance(eye).max(radius).max(1e-3)
                };
                if radius * pixels_per_unit / depth < MIN_PIXEL_RADIUS {
                    stats.culled_small += 1;
                    continue;
                }
                if let Some(bucket) = self.scratch_buckets.get_mut(inst.mesh) {
                    bucket.push(idx);
                }
            }
            self.scratch_raw.clear();
            for (mesh_idx, bucket) in self.scratch_buckets.iter().enumerate() {
                if bucket.is_empty() {
                    continue;
                }
                let slot = &scene.slots[mesh_idx];
                if slot.index_count == 0 {
                    continue;
                }
                let start = self.scratch_raw.len() as u32;
                let has_tex = if slot.has_texture { 1.0 } else { 0.0 };
                for &inst_idx in bucket {
                    let inst = &scene.instances[inst_idx];
                    let cols = inst.transform.to_cols_array_2d();
                    self.scratch_raw.push(InstanceRaw {
                        m0: cols[0],
                        m1: cols[1],
                        m2: cols[2],
                        m3: cols[3],
                        color: inst.color,
                        flags: [has_tex, 0.0, 0.0, 0.0],
                    });
                }
                let end = self.scratch_raw.len() as u32;
                stats.visible_instances += (end - start) as usize;
                stats.visible_triangles += (slot.index_count as usize / 3) * (end - start) as usize;
                draw_ranges.push((mesh_idx, start, end));
            }
            stats.draw_calls = draw_ranges.len();
        }

        // Ensure instance buffer capacity.
        let need_inst = self.scratch_raw.len().max(1);
        let realloc = self
            .instance_buf
            .as_ref()
            .is_none_or(|(_, cap)| *cap < need_inst);
        if realloc {
            let cap = need_inst.next_power_of_two().max(256);
            let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("map_instances"),
                size: (cap * std::mem::size_of::<InstanceRaw>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.instance_buf = Some((buf, cap));
        }
        if !self.scratch_raw.is_empty()
            && let Some((buf, _)) = &self.instance_buf
        {
            self.queue
                .write_buffer(buf, 0, bytemuck::cast_slice(&self.scratch_raw));
        }

        let targets = self.targets.as_ref().expect("targets initialized");
        let color_view = targets.color.create_view(&Default::default());
        let depth_view = targets.depth.create_view(&Default::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("map3d_encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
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
            });

            if let Some(scene) = &self.scene {
                if !draw_ranges.is_empty()
                    && let Some((inst_buf, _)) = &self.instance_buf
                {
                    let base_pipeline = if wire_hidden_line {
                        &self.occlude_pipeline
                    } else {
                        &self.solid_pipeline
                    };
                    pass.set_pipeline(base_pipeline);
                    pass.set_bind_group(0, &self.globals_bg, &[]);
                    pass.set_vertex_buffer(0, scene.vbuf.slice(..));
                    pass.set_vertex_buffer(1, inst_buf.slice(..));
                    pass.set_index_buffer(scene.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    for &(mesh_idx, start, end) in &draw_ranges {
                        let slot = &scene.slots[mesh_idx];
                        let bg = slot.bind_group.as_ref().unwrap_or(&self.blank_bg);
                        pass.set_bind_group(1, bg, &[]);
                        pass.draw_indexed(
                            slot.first_index..slot.first_index + slot.index_count,
                            slot.base_vertex,
                            start..end,
                        );
                    }
                    // Pass 2 of hidden-line wireframe: draw crisp edges ONLY on visible front faces!
                    if wire_hidden_line && let Some(wire_pipe) = &self.wire_pipeline {
                        pass.set_pipeline(wire_pipe);
                        pass.set_bind_group(0, &self.wire_globals_bg, &[]);
                        pass.set_bind_group(1, &self.blank_bg, &[]);
                        for &(mesh_idx, start, end) in &draw_ranges {
                            let slot = &scene.slots[mesh_idx];
                            pass.draw_indexed(
                                slot.first_index..slot.first_index + slot.index_count,
                                slot.base_vertex,
                                start..end,
                            );
                        }
                    }
                }

                if show_grid || show_regions {
                    pass.set_pipeline(&self.line_pipeline);
                    pass.set_bind_group(0, &self.globals_bg, &[]);
                    if show_grid && let Some((buf, count)) = &scene.grid_vbuf {
                        pass.set_vertex_buffer(0, buf.slice(..));
                        pass.draw(0..*count, 0..1);
                    }
                    if show_regions && let Some((buf, count)) = &scene.region_vbuf {
                        pass.set_vertex_buffer(0, buf.slice(..));
                        pass.draw(0..*count, 0..1);
                    }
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
        self.queue.submit(Some(encoder.finish()));

        let slice = targets.color_read.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .context("GPU readback channel closed")?
            .context("Map GPU color buffer")?;
        let mapped = slice
            .get_mapped_range()
            .context("Read mapped GPU color buffer")?;
        let stride = width as usize * 4;
        let row = targets.row as usize;
        let mut bgra = vec![0u8; stride * height as usize];
        for y in 0..height as usize {
            bgra[y * stride..(y + 1) * stride].copy_from_slice(&mapped[y * row..y * row + stride]);
        }
        drop(mapped);
        targets.color_read.unmap();

        stats.frame_ms = t0.elapsed().as_secs_f64() * 1000.0;
        Ok((bgra, stats))
    }
}

fn upload_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    tex: &Texture,
) -> wgpu::BindGroup {
    let levels = mip_chain(tex);
    let size = wgpu::Extent3d {
        width: tex.width.max(1),
        height: tex.height.max(1),
        depth_or_array_layers: 1,
    };
    let handle = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(&tex.name),
        size,
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, (w, h, rgba)) in levels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &handle,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(*h),
            },
            wgpu::Extent3d {
                width: *w,
                height: *h,
                depth_or_array_layers: 1,
            },
        );
    }
    let view = handle.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(&tex.name),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

/// The texture and its alpha-weighted box-filtered mip levels down to 1x1, so
/// distant surfaces sample smoothly without transparent black pixels bleeding
/// dark halos into cutout foliage/vines.
fn mip_chain(tex: &Texture) -> Vec<(u32, u32, std::borrow::Cow<'_, [u8]>)> {
    let (mut w, mut h) = (tex.width.max(1), tex.height.max(1));
    let mut levels = vec![(w, h, std::borrow::Cow::Borrowed(&tex.rgba[..]))];
    if tex.rgba.len() < (w * h * 4) as usize {
        return levels;
    }
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let src = &levels.last().expect("base level").2;
        let mut out = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let (x0, y0) = ((x * 2).min(w - 1), (y * 2).min(h - 1));
                let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
                let coords = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
                let mut sum_a = 0u32;
                let mut sum_r = 0u32;
                let mut sum_g = 0u32;
                let mut sum_b = 0u32;
                for (px, py) in coords {
                    let i = ((py * w + px) * 4) as usize;
                    let a = u32::from(src[i + 3]);
                    sum_a += a;
                    sum_r += u32::from(src[i]) * a;
                    sum_g += u32::from(src[i + 1]) * a;
                    sum_b += u32::from(src[i + 2]) * a;
                }
                let dst = ((y * nw + x) * 4) as usize;
                if sum_a > 0 {
                    out[dst] = ((sum_r + sum_a / 2) / sum_a) as u8;
                    out[dst + 1] = ((sum_g + sum_a / 2) / sum_a) as u8;
                    out[dst + 2] = ((sum_b + sum_a / 2) / sum_a) as u8;
                    out[dst + 3] = ((sum_a + 2) / 4) as u8;
                } else {
                    for c in 0..3 {
                        let sum: u32 = coords
                            .iter()
                            .map(|&(px, py)| u32::from(src[((py * w + px) * 4 + c) as usize]))
                            .sum();
                        out[dst + c as usize] = ((sum + 2) / 4) as u8;
                    }
                    out[dst + 3] = 0;
                }
            }
        }
        levels.push((nw, nh, std::borrow::Cow::Owned(out)));
        (w, h) = (nw, nh);
    }
    levels
}

/// Build ground-grid line vertices centered under `bounds`.
pub fn build_grid_lines(bounds: (Vec3, Vec3)) -> Vec<LineVertex> {
    let center = (bounds.0 + bounds.1) * 0.5;
    let extent = (bounds.1 - bounds.0).length().clamp(40.0, 600.0) * 0.6;
    let step = if extent > 200.0 { 20.0 } else { 10.0 };
    let n = (extent / step).ceil() as i32;
    let y = bounds.0.y - 0.05;
    let mut lines = Vec::with_capacity(((n * 2 + 1) * 4) as usize);
    let half = n as f32 * step;
    for i in -n..=n {
        let color = if i == 0 {
            [0.36, 0.44, 0.56, 0.65]
        } else {
            [0.24, 0.27, 0.33, 0.42]
        };
        let off = i as f32 * step;
        lines.push(LineVertex {
            pos: [center.x - half, y, center.z + off],
            color,
        });
        lines.push(LineVertex {
            pos: [center.x + half, y, center.z + off],
            color,
        });
        lines.push(LineVertex {
            pos: [center.x + off, y, center.z - half],
            color,
        });
        lines.push(LineVertex {
            pos: [center.x + off, y, center.z + half],
            color,
        });
    }
    lines
}

/// Build wireframe line vertices for a box centered in XZ with base at Y=0.
pub fn push_wire_box(
    out: &mut Vec<LineVertex>,
    transform: Mat4,
    w: f32,
    d: f32,
    h: f32,
    color: [f32; 4],
) {
    let hw = w * 0.5;
    let hd = d * 0.5;
    let pts = [
        Vec3::new(-hw, 0.0, -hd),
        Vec3::new(hw, 0.0, -hd),
        Vec3::new(hw, 0.0, hd),
        Vec3::new(-hw, 0.0, hd),
        Vec3::new(-hw, h, -hd),
        Vec3::new(hw, h, -hd),
        Vec3::new(hw, h, hd),
        Vec3::new(-hw, h, hd),
    ]
    .map(|p| transform.transform_point3(p).to_array());
    let edges = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    for (a, b) in edges {
        out.push(LineVertex { pos: pts[a], color });
        out.push(LineVertex { pos: pts[b], color });
    }
}

/// Build wireframe circle/sphere rings for a region marker.
pub fn push_wire_sphere(out: &mut Vec<LineVertex>, center: Vec3, radius: f32, color: [f32; 4]) {
    const SEG: usize = 16;
    for i in 0..SEG {
        let a0 = (i as f32 / SEG as f32) * std::f32::consts::TAU;
        let a1 = ((i + 1) as f32 / SEG as f32) * std::f32::consts::TAU;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        // XZ ring
        out.push(LineVertex {
            pos: [center.x + c0 * radius, center.y, center.z + s0 * radius],
            color,
        });
        out.push(LineVertex {
            pos: [center.x + c1 * radius, center.y, center.z + s1 * radius],
            color,
        });
        // XY ring
        out.push(LineVertex {
            pos: [center.x + c0 * radius, center.y + s0 * radius, center.z],
            color,
        });
        out.push(LineVertex {
            pos: [center.x + c1 * radius, center.y + s1 * radius, center.z],
            color,
        });
    }
}
