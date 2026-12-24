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
        let texel = |x: u32, y: u32| ((y * w + x) * 4) as usize;
        let halves = w.is_multiple_of(2) && h.is_multiple_of(2);
        // The texels a smaller one covers: two, or three if one would be left.
        let covered = |at: u32, from: u32, to: u32| at * from / to..((at + 1) * from).div_ceil(to);
        for y in 0..nh {
            for x in 0..nw {
                let color = if halves {
                    let (x, y) = (x * 2, y * 2);
                    let square = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
                    average(src, &square.map(|(x, y)| texel(x, y)))
                } else {
                    let mut texels = [0; 9];
                    let mut count = 0;
                    for y in covered(y, h, nh) {
                        for x in covered(x, w, nw) {
                            texels[count] = texel(x, y);
                            count += 1;
                        }
                    }
                    average(src, &texels[..count])
                };
                let at = ((y * nw + x) * 4) as usize;
                out[at..at + 4].copy_from_slice(&color);
            }
        }
        levels.push((nw, nh, Cow::Owned(out)));
        (w, h) = (nw, nh);
    }
    levels
}

/// The average color of the texels at `texels`, weighted by their alpha.
#[inline(always)]
fn average(rgba: &[u8], texels: &[usize]) -> [u8; 4] {
    let count = texels.len() as u32;
    let alpha: u32 = texels.iter().map(|&at| u32::from(rgba[at + 3])).sum();
    let channel = |c: usize| {
        let texels = texels.iter();
        let (sum, weight): (u32, u32) = if alpha == 0 {
            (texels.map(|&at| u32::from(rgba[at + c])).sum(), count)
        } else {
            let weighted = |&at: &usize| u32::from(rgba[at + c]) * u32::from(rgba[at + 3]);
            (texels.map(weighted).sum(), alpha)
        };
        ((sum + weight / 2) / weight) as u8
    };
    [
        channel(0),
        channel(1),
        channel(2),
        ((alpha + count / 2) / count) as u8,
    ]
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
        // The last column of an odd width counts too.
        let t = texture(3, 1, [clear, clear, green].concat());
        assert_eq!(*mip_chain(&t)[1].2, [0, 200, 0, 85]);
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
