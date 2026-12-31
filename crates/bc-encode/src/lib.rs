//! Block compression of a single, tightly packed RGBA8 image.
use anyhow::{Result, ensure};
use rayon::prelude::*;

mod bc7;
mod fit;
mod legacy;

type Pixel = [u8; 4];
type Block = [Pixel; 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Bc1,
    Bc2,
    Bc3,
    Bc4,
    Bc5,
    Bc7,
}

impl Format {
    pub fn block_bytes(self) -> usize {
        match self {
            Self::Bc1 | Self::Bc4 => 8,
            _ => 16,
        }
    }

    /// Append one level, repeating the last row and column in partial blocks.
    pub fn encode(self, width: u32, height: u32, rgba: &[u8], out: &mut Vec<u8>) -> Result<()> {
        let (w, h) = (width as usize, height as usize);
        ensure!(
            w > 0 && h > 0 && w.checked_mul(h).and_then(|n| n.checked_mul(4)) == Some(rgba.len()),
            "expected {width}x{height} RGBA pixels"
        );
        let size = self.block_bytes();
        let stride = w.div_ceil(4);
        let start = out.len();
        out.resize(start + stride * h.div_ceil(4) * size, 0);
        let pixels = rgba.as_chunks::<4>().0;
        let nearest = fit::kernel();
        let encode = |first: usize, bytes: &mut [u8]| {
            for (i, dst) in bytes.chunks_exact_mut(size).enumerate() {
                let x = (first + i) % stride * 4;
                let y = (first + i) / stride * 4;
                let mut block = [[0; 4]; 16];
                for (dy, row) in block.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let offset = (y + dy).min(h - 1) * w + x;
                    if w - x >= 4 {
                        row.copy_from_slice(&pixels[offset..offset + 4]);
                    } else {
                        *row = std::array::from_fn(|dx| pixels[offset + dx.min(w - x - 1)]);
                    }
                }
                match self {
                    Self::Bc1 => dst.copy_from_slice(&legacy::color(&block, true, nearest)),
                    Self::Bc2 | Self::Bc3 => {
                        let alpha = if self == Self::Bc2 {
                            legacy::explicit_alpha(&block)
                        } else {
                            legacy::channel(&block, 3, nearest)
                        };
                        dst[..8].copy_from_slice(&alpha);
                        dst[8..].copy_from_slice(&legacy::color(&block, false, nearest));
                    }
                    Self::Bc4 => dst.copy_from_slice(&legacy::channel(&block, 0, nearest)),
                    Self::Bc5 => {
                        dst[..8].copy_from_slice(&legacy::channel(&block, 0, nearest));
                        dst[8..].copy_from_slice(&legacy::channel(&block, 1, nearest));
                    }
                    Self::Bc7 => dst.copy_from_slice(&bc7::encode(&block, nearest)),
                }
            }
        };
        const BATCH: usize = 256;
        let dst = &mut out[start..];
        if dst.len() <= BATCH * size {
            encode(0, dst);
        } else {
            dst.par_chunks_mut(BATCH * size)
                .enumerate()
                .for_each(|(i, part)| encode(i * BATCH, part));
        }
        Ok(())
    }
}
