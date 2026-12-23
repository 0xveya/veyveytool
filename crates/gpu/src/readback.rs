//! Copying rendered frames back to the CPU. Rows in the copy buffers are
//! padded to [`wgpu::COPY_BYTES_PER_ROW_ALIGNMENT`]; frames are tightly packed.

/// Bytes per row of a copy buffer for a `width` px wide 4-byte format.
pub(super) fn padded_row(width: u32) -> u32 {
    (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

/// Fails for frames the device can't render or read back.
pub(super) fn check_frame(width: u32, height: u32, limits: &wgpu::Limits) -> anyhow::Result<()> {
    anyhow::ensure!(width > 0 && height > 0, "Empty frame");
    let max_side = limits.max_texture_dimension_2d;
    anyhow::ensure!(
        width <= max_side && height <= max_side,
        "{width}x{height} exceeds the GPU's {max_side} px limit"
    );
    anyhow::ensure!(
        u64::from(padded_row(width)) * u64::from(height) <= limits.max_buffer_size,
        "{width}x{height} read-back exceeds the GPU's buffer limit"
    );
    Ok(())
}

/// The `width` px rows of `data`, without their padding.
fn rows(data: &[u8], width: u32) -> impl Iterator<Item = &[u8]> {
    data.chunks_exact(padded_row(width) as usize)
        .map(move |row| &row[..width as usize * 4])
}

/// Copies the rows into `out`, a frame of the same size.
pub(super) fn unpad_into(data: &[u8], width: u32, out: &mut [u8]) {
    for (out, row) in out
        .chunks_exact_mut(width as usize * 4)
        .zip(rows(data, width))
    {
        out.copy_from_slice(row);
    }
}

pub(super) fn unpad(data: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(width as usize * height as usize * 4);
    for row in rows(data, width) {
        out.extend_from_slice(row);
    }
    out
}

/// Depth rows with the clear value as `INFINITY`, like the CPU renderer's.
pub(super) fn unpad_depth(data: &[u8], width: u32, height: u32) -> Vec<f32> {
    let mut out = Vec::with_capacity(width as usize * height as usize);
    for row in rows(data, width) {
        out.extend(row.as_chunks::<4>().0.iter().map(|b| {
            let z = f32::from_le_bytes(*b);
            if z >= 1.0 { f32::INFINITY } else { z }
        }));
    }
    out
}

/// Copies `texture` into `buffer`, which holds [`padded_row`]s.
pub(super) fn copy_out(
    encoder: &mut wgpu::CommandEncoder,
    texture: &wgpu::Texture,
    aspect: wgpu::TextureAspect,
    buffer: &wgpu::Buffer,
) {
    let size = texture.size();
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
                bytes_per_row: Some(padded_row(size.width)),
                rows_per_image: Some(size.height),
            },
        },
        size,
    );
}

#[cfg(test)]
mod tests {
    use super::{check_frame, padded_row, unpad, unpad_depth, unpad_into};

    #[test]
    fn rows_are_padded_to_the_copy_alignment() {
        assert_eq!(
            [1, 63, 64, 65, 1920].map(padded_row),
            [256, 256, 256, 512, 7680]
        );
    }

    #[test]
    fn frames_beyond_the_device_are_refused() {
        let limits = wgpu::Limits {
            max_texture_dimension_2d: 1000,
            max_buffer_size: 512 * 500,
            ..Default::default()
        };
        let error = |w, h| check_frame(w, h, &limits).unwrap_err().to_string();
        assert_eq!(error(0, 5), "Empty frame");
        assert_eq!(error(5, 0), "Empty frame");
        assert_eq!(error(1001, 5), "1001x5 exceeds the GPU's 1000 px limit");
        // The padded row counts, not the 260 bytes of the pixels.
        check_frame(65, 500, &limits).unwrap();
        assert_eq!(
            error(65, 501),
            "65x501 read-back exceeds the GPU's buffer limit"
        );
    }

    #[test]
    fn padding_is_dropped_between_rows() {
        let mut data = vec![0xEE; 3 * 512];
        for y in 0..3 {
            for x in 0..65 * 4 {
                data[y * 512 + x] = (y * 65 + x / 4) as u8;
            }
        }
        let expected: Vec<u8> = (0..3 * 65u32).flat_map(|i| [i as u8; 4]).collect();
        assert_eq!(unpad(&data, 65, 3), expected);
        let mut out = vec![0; expected.len()];
        unpad_into(&data, 65, &mut out);
        assert_eq!(out, expected);
    }

    #[test]
    fn untouched_depth_reads_as_infinity() {
        let mut data = vec![0u8; 512];
        for (at, z) in [(0, 0.25f32), (4, 1.0), (256, 0.999), (260, 0.0)] {
            data[at..at + 4].copy_from_slice(&z.to_le_bytes());
        }
        assert_eq!(unpad_depth(&data, 2, 2), [0.25, f32::INFINITY, 0.999, 0.0]);
    }
}
