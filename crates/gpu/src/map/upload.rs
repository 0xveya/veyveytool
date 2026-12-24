use super::pack::PackedMeshes;
use super::pipelines::MapPipelines;
use super::{LineBuffer, LineVertex, MapGpu, MapInstanceInput, MapMeshInput, UploadedScene};
use anyhow::Result;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use veyveytool_viewport::Texture;

/// Uploads go through a copy in memory that can be the GPU's own, so a big map
/// is sent in parts of this many bytes.
const UPLOAD_CHUNK: usize = 32 << 20;

/// A mip level: width, height, RGBA.
type Level<'a> = (u32, u32, Cow<'a, [u8]>);

impl MapGpu {
    /// Pack all unique map meshes into a single static vertex + index buffer and
    /// upload textures once. Subsequent frames only update instance matrices.
    pub fn upload_scene(
        &mut self,
        meshes: &[MapMeshInput<'_>],
        instances: Vec<MapInstanceInput>,
        grid_lines: &[LineVertex],
        region_lines: &[LineVertex],
    ) -> Result<()> {
        // Two big maps at once may not fit in GPU memory.
        self.scene = None;
        self.errors.wait(&self.device)?;
        let packed = PackedMeshes::new(meshes);
        let mut uploaded: HashMap<*const Texture, wgpu::BindGroup> = HashMap::new();
        let textures = meshes
            .iter()
            .map(|mesh| {
                let texture = mesh.texture?;
                let group = uploaded.entry(Arc::as_ptr(texture)).or_insert_with(|| {
                    upload_texture(&self.device, &self.queue, &self.pipelines, texture)
                });
                Some(group.clone())
            })
            .collect();
        let vertex = wgpu::BufferUsages::VERTEX;
        self.scene = Some(UploadedScene {
            vbuf: self.create_buffer_init(
                "map_vbuf",
                bytemuck::cast_slice(&packed.vertices),
                vertex,
            )?,
            ibuf: self.create_buffer_init(
                "map_ibuf",
                bytemuck::cast_slice(&packed.indices),
                wgpu::BufferUsages::INDEX,
            )?,
            meshes: packed.ranges,
            textures,
            instances,
            grid: self.line_buffer("map_grid", grid_lines)?,
            regions: self.line_buffer("map_regions", region_lines)?,
        });
        Ok(())
    }

    fn line_buffer(&self, label: &str, lines: &[LineVertex]) -> Result<Option<LineBuffer>> {
        if lines.is_empty() {
            return Ok(None);
        }
        let bytes = bytemuck::cast_slice(lines);
        let buffer = self.create_buffer_init(label, bytes, wgpu::BufferUsages::VERTEX)?;
        Ok(Some((buffer, lines.len() as u32)))
    }

    /// A buffer with `bytes`, whole 4-byte words of them and at least one.
    fn create_buffer_init(
        &self,
        label: &str,
        bytes: &[u8],
        usage: wgpu::BufferUsages,
    ) -> Result<wgpu::Buffer> {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: bytes.len() as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        for (i, chunk) in bytes.chunks(UPLOAD_CHUNK).enumerate() {
            let at = (i * UPLOAD_CHUNK) as u64;
            self.queue.write_buffer(&buffer, at, chunk);
            if chunk.len() == UPLOAD_CHUNK {
                // Frees the copy this chunk was uploaded from.
                self.queue.submit([]);
                self.errors.wait(&self.device)?;
            }
        }
        Ok(buffer)
    }
}

pub(super) fn upload_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipelines: &MapPipelines,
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
        // Pixels cut short stay blank; wgpu would panic over them.
        if rgba.len() < (*w as usize) * (*h as usize) * 4 {
            continue;
        }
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
        layout: &pipelines.texture_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&pipelines.sampler),
            },
        ],
    })
}

/// The texture and its alpha-weighted box-filtered mip levels down to 1x1, so
/// distant surfaces sample smoothly without transparent black pixels bleeding
/// dark halos into cutout foliage/vines.
fn mip_chain(tex: &Texture) -> Vec<Level<'_>> {
    let (mut w, mut h) = (tex.width.max(1), tex.height.max(1));
    let mut levels = vec![(w, h, Cow::Borrowed(&tex.rgba[..]))];
    if tex.rgba.len() < w as usize * h as usize * 4 {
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
                if let Some(a) = std::num::NonZeroU32::new(sum_a) {
                    let half = a.get() / 2;
                    out[dst] = ((sum_r + half) / a) as u8;
                    out[dst + 1] = ((sum_g + half) / a) as u8;
                    out[dst + 2] = ((sum_b + half) / a) as u8;
                    out[dst + 3] = ((a.get() + 2) / 4) as u8;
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
        levels.push((nw, nh, Cow::Owned(out)));
        (w, h) = (nw, nh);
    }
    levels
}

#[cfg(test)]
mod tests {
    use super::mip_chain;
    use std::borrow::Cow;
    use veyveytool_viewport::Texture;

    fn texture(width: u32, height: u32, rgba: Vec<u8>) -> Texture {
        Texture {
            name: "t".into(),
            width,
            height,
            rgba,
        }
    }

    #[test]
    fn levels_halve_down_to_one_pixel() {
        let t = texture(5, 2, vec![255; 5 * 2 * 4]);
        let levels = mip_chain(&t);
        let sizes: Vec<_> = levels.iter().map(|(w, h, _)| (*w, *h)).collect();
        assert_eq!(sizes, [(5, 2), (2, 1), (1, 1)]);
        for (w, h, rgba) in &levels {
            assert_eq!(**rgba, vec![255; (w * h * 4) as usize]);
        }
        assert!(matches!(levels[0].2, Cow::Borrowed(_)));
    }

    #[test]
    fn transparent_texels_dont_darken_the_average() {
        let clear = [0, 0, 0, 0];
        let green = [0, 200, 0, 255];
        let t = texture(2, 2, [clear, green, clear, clear].concat());
        assert_eq!(*mip_chain(&t)[1].2, [0, 200, 0, 64]);
        // All transparent: the plain average, still transparent.
        let t = texture(2, 1, [[10, 20, 30, 0], [20, 20, 31, 0]].concat());
        assert_eq!(*mip_chain(&t)[1].2, [15, 20, 31, 0]);
    }

    #[test]
    fn cut_short_pixels_keep_only_the_base_level() {
        let t = texture(4, 4, vec![0; 63]);
        assert_eq!(mip_chain(&t).len(), 1);
    }
}
