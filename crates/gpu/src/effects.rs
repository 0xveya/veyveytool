use super::Gpu;
use super::readback::{copy_out, unpad_into};
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Weak};
use veyveytool_viewport::{Blend, EffectDraws, Glow, Quad, SpriteTextures, Texture};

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

impl From<&Glow> for GlowInstance {
    fn from(g: &Glow) -> Self {
        Self {
            sphere: [g.center.x, g.center.y, g.center.z, g.radius],
            // RGB: the BGRA target swaps channels itself.
            color: [
                f32::from(g.color[0]) / 255.0,
                f32::from(g.color[1]) / 255.0,
                f32::from(g.color[2]) / 255.0,
                g.alpha,
            ],
        }
    }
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

/// Particles as triangles, in draw order.
struct SpriteBatch {
    vertices: Vec<SpriteVertex>,
    /// Runs of one [`blend_mode`]: (mode, vertices).
    runs: Vec<(usize, Range<u32>)>,
}

impl SpriteBatch {
    /// `layer_of`: texture array layer by effect texture id. Particles whose
    /// texture has none are soft dots (layer -1).
    fn new(quads: &[Quad], layer_of: &HashMap<i32, i32>) -> Self {
        let mut vertices: Vec<SpriteVertex> = Vec::with_capacity(quads.len() * 6);
        let mut runs: Vec<(usize, Range<u32>)> = Vec::new();
        for q in quads {
            let mode = blend_mode(q.blend);
            let layer = layer_of.get(&q.texture).copied().unwrap_or(-1);
            let [[u0, v0], _, [u1, v1], _] = q.uvs;
            let start = vertices.len() as u32;
            for i in [0, 1, 2, 0, 2, 3] {
                vertices.push(SpriteVertex {
                    pos: q.corners[i].to_array(),
                    uv: q.uvs[i],
                    color: q.color,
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
        Self { vertices, runs }
    }
}

/// `source` resized to a [`SHEET`] square (nearest texel) in `out`; false when
/// its pixels are cut short.
fn resize_to_sheet(source: &Texture, out: &mut [u8]) -> bool {
    let (w, h) = (source.width.max(1), source.height.max(1));
    if source.rgba.len() < (w * h * 4) as usize {
        return false;
    }
    for y in 0..SHEET {
        let sy = y * h / SHEET;
        for x in 0..SHEET {
            let sx = x * w / SHEET;
            let from = ((sy * w + sx) * 4) as usize;
            let to = ((y * SHEET + x) * 4) as usize;
            out[to..to + 4].copy_from_slice(&source.rgba[from..from + 4]);
        }
    }
    true
}

/// The uploaded textures.
struct Sheets {
    /// What they were made of. Held weakly, so that its address can't be
    /// another set's as long as this is here.
    of: Weak<HashMap<i32, Texture>>,
    /// By effect texture id.
    layers: HashMap<i32, i32>,
    group: wgpu::BindGroup,
}

/// The effect pipelines, made on the first frame with effects.
pub(super) struct EffectPipelines {
    glow: wgpu::RenderPipeline,
    /// By [`blend_mode`].
    sprites: [wgpu::RenderPipeline; 4],
    globals_layout: wgpu::BindGroupLayout,
    sheet_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    sheets: Option<Sheets>,
}

impl Gpu {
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
        let of = Arc::downgrade(&textures.0);
        let max_layers = self.limits.max_texture_array_layers.min(512) as usize;
        let Some(fx) = self.effects.as_mut() else {
            return;
        };
        if fx
            .sheets
            .as_ref()
            .is_some_and(|sheets| sheets.of.ptr_eq(&of))
        {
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
            if !resize_to_sheet(&textures.0[id], &mut pixels) {
                continue;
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
        fx.sheets = Some(Sheets {
            of,
            layers: layer_of,
            group,
        });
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
        self.errors.check()?;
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
        let Sheets { layers, group, .. } = fx.sheets.as_ref().context("effect sheets")?;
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
        let glows: Vec<GlowInstance> = draws.glows.iter().map(GlowInstance::from).collect();
        let sprites = SpriteBatch::new(&draws.quads, layers);
        let glow_buffer = self.storage(bytemuck::cast_slice(&glows), wgpu::BufferUsages::VERTEX);
        let sprite_buffer = self.storage(
            bytemuck::cast_slice(&sprites.vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let targets = self.targets.as_ref().context("GPU targets")?;
        let fx = self.effects.as_ref().context("effect pipelines")?;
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
            pass.set_bind_group(1, group, &[]);
            if !glows.is_empty() {
                pass.set_pipeline(&fx.glow);
                pass.set_vertex_buffer(0, glow_buffer.slice(..));
                pass.draw(0..3, 0..glows.len() as u32);
            }
            if !sprites.vertices.is_empty() {
                pass.set_vertex_buffer(0, sprite_buffer.slice(..));
                for (mode, range) in &sprites.runs {
                    pass.set_pipeline(&fx.sprites[*mode]);
                    pass.draw(range.clone(), 0..1);
                }
            }
        }
        copy_out(
            &mut encoder,
            &targets.color,
            wgpu::TextureAspect::All,
            &targets.color_read,
        );
        self.queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        targets
            .color_read
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        self.errors.wait(&self.device)?;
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
            unpad_into(&data, width, color);
        }
        targets.color_read.unmap();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{GlowInstance, SHEET, SpriteBatch, resize_to_sheet};
    use crate::Gpu;
    use crate::testing::{or_skip, overlay, pose, rig, texture};
    use std::collections::HashMap;
    use std::sync::Arc;
    use veyveytool_viewport::glam::{Mat4, Vec3};
    use veyveytool_viewport::{Blend, Camera, EffectDraws, Glow, Quad, SpriteTextures};

    fn quad(texture: i32, blend: Blend) -> Quad {
        Quad {
            corners: [
                Vec3::new(-1.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(1.0, -1.0, 0.0),
                Vec3::new(-1.0, -1.0, 0.0),
            ],
            uvs: [[0.5, 0.0], [1.0, 0.0], [1.0, 0.25], [0.5, 0.25]],
            color: [4.0, 2.0, 1.0, 0.5],
            texture,
            blend,
        }
    }

    #[test]
    fn neighbors_with_one_blend_mode_share_a_draw() {
        use Blend::{Add, Alpha};
        let quads = [Add, Add, Alpha, Add].map(|b| quad(0, b));
        let batch = SpriteBatch::new(&quads, &HashMap::new());
        // The last Add quad can't join the first two: order matters for Alpha.
        assert_eq!(batch.runs, [(1, 0..12), (0, 12..18), (1, 18..24)]);
        assert!(SpriteBatch::new(&[], &HashMap::new()).runs.is_empty());
    }

    #[test]
    fn particles_carry_their_layer_and_atlas_cell() {
        let layers = HashMap::from([(70, 3)]);
        let batch = SpriteBatch::new(&[quad(70, Blend::Alpha), quad(71, Blend::Alpha)], &layers);
        assert_eq!((batch.vertices[0].layer, batch.vertices[6].layer), (3, -1));
        assert_eq!(batch.vertices[0].rect, [0.5, 0.0, 1.0, 0.25]);
        let corner = |i: usize| batch.vertices[i].pos;
        // Two triangles over the diagonal, covering all four corners.
        assert_eq!((corner(0), corner(2)), (corner(3), corner(4)));
        assert_eq!(corner(5), [-1.0, -1.0, 0.0]);
    }

    #[test]
    fn glows_keep_rgb_order_for_the_shader() {
        let glow = GlowInstance::from(&Glow {
            center: Vec3::new(1.0, 2.0, 3.0),
            radius: 4.0,
            color: [255, 51, 0],
            alpha: 0.7,
        });
        assert_eq!(glow.sphere, [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(glow.color, [1.0, 0.2, 0.0, 0.7]);
    }

    #[test]
    fn sheets_stretch_the_source_over_the_square() {
        let mut out = vec![0u8; (SHEET * SHEET * 4) as usize];
        assert!(resize_to_sheet(&texture(2, 1), &mut out));
        let texel = |x: u32, y: u32| &out[((y * SHEET + x) * 4) as usize..][..4];
        assert_eq!(texel(0, 0), [0, 255, 0, 255]);
        assert_eq!(texel(SHEET / 2 - 1, SHEET - 1), [0, 255, 0, 255]);
        assert_eq!(texel(SHEET / 2, 0), [255, 0, 0, 255]);
        let mut short = texture(8, 8);
        short.rgba.pop();
        assert!(!resize_to_sheet(&short, &mut out));
    }

    #[test]
    fn effects_need_a_mesh_pass_of_the_same_size() {
        let Some(mut gpu) = or_skip(Gpu::new) else {
            return;
        };
        let camera = Camera::fit((Vec3::splat(-1.0), Vec3::splat(2.0)));
        let draws = EffectDraws {
            vp: camera.view_proj(1.0),
            glows: vec![Glow {
                center: camera.target * Vec3::new(1.0, 1.0, -1.0),
                radius: 1.0,
                color: [255, 255, 255],
                alpha: 1.0,
            }],
            quads: vec![quad(0, Blend::Add)],
        };
        let sheets = SpriteTextures(Arc::new(HashMap::from([(0, texture(4, 4))])));
        let mut frame = vec![0u8; 64 * 64 * 4];
        assert!(gpu.effects(&mut frame, &draws, &sheets).is_err());
        let (rig, overlay) = (rig(Vec::new()), overlay());
        gpu.meshes(&pose(&rig, &overlay, &camera), 64, 64).unwrap();
        assert!(gpu.effects(&mut frame[4..], &draws, &sheets).is_err());
        gpu.effects(&mut frame, &draws, &sheets).unwrap();
        assert!(frame[(32 * 64 + 32) * 4] > 0, "the glow is in the middle");
        // Nothing to draw leaves the frame as it was.
        let nothing = EffectDraws {
            vp: Mat4::IDENTITY,
            ..Default::default()
        };
        let before = frame.clone();
        gpu.effects(&mut frame, &nothing, &sheets).unwrap();
        assert_eq!(frame, before);
    }
}
