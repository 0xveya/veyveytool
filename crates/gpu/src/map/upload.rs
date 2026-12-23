use super::*;

impl MapGpu {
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
}

pub(super) fn upload_texture(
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
        levels.push((nw, nh, std::borrow::Cow::Owned(out)));
        (w, h) = (nw, nh);
    }
    levels
}
