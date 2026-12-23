//! The map's shader, pipelines and uniforms.
use super::cull::InstanceRaw;
use super::pack::MapVertex;
use super::{LineVertex, MapShading, MapView, ViewBasis};
use veyveytool_viewport::glam::Mat4;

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

/// What `sun.w` selects in the shader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    MatCap,
    Textured,
    Depth,
    /// The dark occluder under the wireframe.
    WireSolid,
    WireEdge,
}

impl Mode {
    /// The mode `shading` starts with. Without line polygons (`can_wire`) the
    /// wireframe falls back to MatCap.
    pub fn of(shading: MapShading, can_wire: bool) -> Self {
        match shading {
            MapShading::MatCap => Self::MatCap,
            MapShading::Textured => Self::Textured,
            MapShading::Depth => Self::Depth,
            MapShading::Wireframe if can_wire => Self::WireSolid,
            MapShading::Wireframe => Self::MatCap,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct MapGlobals {
    vp: [[f32; 4]; 4],
    eye: [f32; 4],
    sun: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    clip: [f32; 4],
}

impl MapGlobals {
    /// `clip`: the world heights shown.
    pub fn new(view: &MapView, vp: Mat4, basis: &ViewBasis, clip: (f32, f32), mode: Mode) -> Self {
        let distance = view.camera.distance;
        let fog_scale = 1.0 / (distance * 2.4).max(40.0);
        Self {
            vp: vp.to_cols_array_2d(),
            eye: basis.eye.extend(fog_scale).to_array(),
            sun: [0.45, 0.82, 0.36, mode as u8 as f32],
            right: basis.right.extend(distance.max(12.0)).to_array(),
            up: basis.up.extend(0.0).to_array(),
            clip: [clip.0, clip.1, 0.0, 0.0],
        }
    }

    pub fn with_mode(self, mode: Mode) -> Self {
        let mut globals = self;
        globals.sun[3] = mode as u8 as f32;
        globals
    }
}

/// A [`MapGlobals`] buffer and its bind group.
pub(super) struct GlobalsSlot {
    buffer: wgpu::Buffer,
    pub group: wgpu::BindGroup,
}

impl GlobalsSlot {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, label: &str) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: size_of::<MapGlobals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        Self { buffer, group }
    }

    pub fn write(&self, queue: &wgpu::Queue, globals: &MapGlobals) {
        queue.write_buffer(&self.buffer, 0, bytemuck::bytes_of(globals));
    }
}

/// How one of the instanced mesh pipelines differs from the others.
struct MeshPass<'a> {
    label: &'a str,
    polygon_mode: wgpu::PolygonMode,
    depth_write: bool,
    depth_compare: wgpu::CompareFunction,
    bias: wgpu::DepthBiasState,
}

impl MeshPass<'_> {
    fn pipeline(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        shader: &wgpu::ShaderModule,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(self.label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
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
                module: shader,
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
                polygon_mode: self.polygon_mode,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(self.depth_write),
                depth_compare: Some(self.depth_compare),
                stencil: Default::default(),
                bias: self.bias,
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
    }
}

pub(super) struct MapPipelines {
    pub solid: wgpu::RenderPipeline,
    /// The wireframe's occluder.
    pub occlude: wgpu::RenderPipeline,
    /// Missing where the GPU can't draw line polygons.
    pub wire: Option<wgpu::RenderPipeline>,
    pub line: wgpu::RenderPipeline,
    pub globals: GlobalsSlot,
    pub wire_globals: GlobalsSlot,
    pub texture_layout: wgpu::BindGroupLayout,
    pub sampler: wgpu::Sampler,
}

impl MapPipelines {
    pub fn new(device: &wgpu::Device) -> Self {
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

        let texture_layout = texture_layout(device);
        let map_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("map_pipeline_layout"),
            bind_group_layouts: &[Some(&globals_layout), Some(&texture_layout)],
            immediate_size: 0,
        });

        let solid = MeshPass {
            label: "map_solid",
            polygon_mode: wgpu::PolygonMode::Fill,
            depth_write: true,
            depth_compare: wgpu::CompareFunction::Less,
            bias: Default::default(),
        };
        // Depth-biased solid pass for hidden-line wireframe occlusion (prevents z-fighting with edges).
        let occlude = MeshPass {
            label: "map_wire_occlude",
            bias: wgpu::DepthBiasState {
                constant: 2,
                slope_scale: 1.5,
                clamp: 0.0,
            },
            ..solid
        };
        let wire = MeshPass {
            label: "map_wire",
            polygon_mode: wgpu::PolygonMode::Line,
            depth_write: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            bias: Default::default(),
        };
        let can_wire = device
            .features()
            .contains(wgpu::Features::POLYGON_MODE_LINE);
        Self {
            solid: solid.pipeline(device, &map_layout, &shader),
            occlude: occlude.pipeline(device, &map_layout, &shader),
            wire: can_wire.then(|| wire.pipeline(device, &map_layout, &shader)),
            line: line_pipeline(device, &shader, &globals_layout),
            globals: GlobalsSlot::new(device, &globals_layout, "map_globals"),
            wire_globals: GlobalsSlot::new(device, &globals_layout, "map_wire_globals"),
            texture_layout,
            sampler: linear_sampler(device),
        }
    }
}

fn texture_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
    })
}

fn linear_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("map_linear"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        anisotropy_clamp: 8,
        ..Default::default()
    })
}

/// The grid and region outlines.
fn line_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    globals: &wgpu::BindGroupLayout,
) -> wgpu::RenderPipeline {
    let line_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("map_line_layout"),
        bind_group_layouts: &[Some(globals)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("map_lines"),
        layout: Some(&line_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_line"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<LineVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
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
    })
}

#[cfg(test)]
mod tests {
    use super::{MapGlobals, Mode};
    use crate::map::{MapShading, MapView, ViewBasis};
    use veyveytool_viewport::Camera;
    use veyveytool_viewport::glam::Vec3;

    #[test]
    fn modes_match_the_shaders_numbers() {
        use MapShading::{Depth, MatCap, Textured, Wireframe};
        let modes = [MatCap, Textured, Depth, Wireframe].map(|s| Mode::of(s, true) as u8);
        assert_eq!(modes, [0, 1, 2, 3]);
        assert_eq!(Mode::WireEdge as u8, 4);
        assert_eq!(Mode::of(Wireframe, false), Mode::MatCap);
    }

    #[test]
    fn fog_and_depth_scales_stop_shrinking_up_close() {
        let mut camera = Camera::fit((Vec3::ZERO, Vec3::ONE));
        let mut at = |distance| {
            camera.distance = distance;
            let view = MapView {
                camera: &camera,
                width: 10,
                height: 10,
                layers: 1,
                shading: MapShading::Depth,
                show_grid: false,
                show_regions: false,
            };
            let vp = camera.view_proj(1.0);
            MapGlobals::new(&view, vp, &ViewBasis::of(&camera), (-5.0, 7.0), Mode::Depth)
        };
        let (near, far) = (at(1.0), at(100.0));
        assert_eq!((near.eye[3], near.right[3]), (1.0 / 40.0, 12.0));
        assert!((far.eye[3] - 1.0 / 240.0).abs() < 1e-6);
        assert_eq!(far.right[3], 100.0);
        assert_eq!(far.clip[..2], [-5.0, 7.0]);
        let edges = far.with_mode(Mode::WireEdge);
        assert_eq!(edges.sun, [0.45, 0.82, 0.36, 4.0]);
        assert_eq!(edges.eye, far.eye);
    }
}
