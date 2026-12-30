//! Palette index packing (8-bit safe Rust).
//! Adapted from rav1d (BSD-2-Clause; see `LICENSE.rav1d`).

enum PalIdx<'a> {
    Idx { dst: &'a mut [u8], src: &'a [u8] },
    Tmp(&'a mut [u8]),
}

/// Fill invisible edges and pack to 4-bit (2 pixels per byte).
pub fn pal_idx_finish(
    dst: Option<&mut [u8]>,
    tmp: &mut [u8],
    bw: usize,
    bh: usize,
    w: usize,
    h: usize,
) {
    assert!(bw >= 4 && bw <= 64 && bw.is_power_of_two());
    assert!(bh >= 4 && bh <= 64 && bh.is_power_of_two());
    assert!(w >= 4 && w <= bw && (w & 3) == 0);
    assert!(h >= 4 && h <= bh && (h & 3) == 0);

    let idx = match dst {
        Some(dst) => PalIdx::Idx {
            dst: &mut dst[..(bw / 2) * bh],
            src: &tmp[..bw * bh],
        },
        None => PalIdx::Tmp(&mut tmp[..bw * bh]),
    };

    let dst_w = w / 2;
    let dst_bw = bw / 2;

    let dst = match idx {
        PalIdx::Tmp(tmp) => {
            for y in 0..h {
                let src = y * bw;
                let dst = y * dst_bw;
                for x in 0..dst_w {
                    let s = &tmp[src + 2 * x..][..2];
                    tmp[dst + x] = s[0] | (s[1] << 4);
                }
                if dst_w < dst_bw {
                    let s = tmp[src + w];
                    tmp[dst..][dst_w..dst_bw].fill(0x11 * s);
                }
            }
            &mut tmp[..dst_bw * bh]
        }
        PalIdx::Idx { dst, src } => {
            for y in 0..h {
                let src = &src[y * bw..];
                let dst = &mut dst[y * dst_bw..];
                for x in 0..dst_w {
                    dst[x] = src[2 * x] | (src[2 * x + 1] << 4);
                }
                if dst_w < dst_bw {
                    dst[dst_w..dst_bw].fill(0x11 * src[w]);
                }
            }
            dst
        }
    };

    if h < bh {
        let (last_row, dst) = dst[(h - 1) * dst_bw..].split_at_mut(dst_bw);
        for row in dst.chunks_exact_mut(dst_bw) {
            row.copy_from_slice(last_row);
        }
    }
}

#[derive(Clone, Copy)]
pub struct PalIdxFinishFn;

impl PalIdxFinishFn {
    #[inline(always)]
    pub fn call(
        &self,
        dst: Option<&mut [u8]>,
        tmp: &mut [u8],
        bw: usize,
        bh: usize,
        w: usize,
        h: usize,
    ) {
        pal_idx_finish(dst, tmp, bw, bh, w, h);
    }
}

pub struct Rav1dPalDSPContext {
    pub pal_idx_finish: PalIdxFinishFn,
}

impl Rav1dPalDSPContext {
    pub const fn new() -> Self {
        Self {
            pal_idx_finish: PalIdxFinishFn,
        }
    }
}

impl Default for Rav1dPalDSPContext {
    fn default() -> Self {
        Self::new()
    }
}
