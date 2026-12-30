//! 2D inverse transforms (8-bit safe Rust).
//! Adapted from rav1d (BSD-2-Clause; see `LICENSE.rav1d`).
use std::cmp;
use std::num::NonZeroUsize;

use crate::bitdepth::{AsPrimitive, BitDepth};
use crate::compat::EnumCount as _;
use crate::compat::intops::iclip;
use crate::compat::strided::Strided as _;
use crate::itx_1d::{
    rav1d_inv_adst4_1d_c, rav1d_inv_adst8_1d_c, rav1d_inv_adst16_1d_c, rav1d_inv_dct4_1d_c,
    rav1d_inv_dct8_1d_c, rav1d_inv_dct16_1d_c, rav1d_inv_dct32_1d_c, rav1d_inv_dct64_1d_c,
    rav1d_inv_flipadst4_1d_c, rav1d_inv_flipadst8_1d_c, rav1d_inv_flipadst16_1d_c,
    rav1d_inv_identity4_1d_c, rav1d_inv_identity8_1d_c, rav1d_inv_identity16_1d_c,
    rav1d_inv_identity32_1d_c, rav1d_inv_wht4_1d_c,
};
use crate::levels::{
    ADST_ADST, ADST_DCT, ADST_FLIPADST, DCT_ADST, DCT_DCT, DCT_FLIPADST, FLIPADST_ADST,
    FLIPADST_DCT, FLIPADST_FLIPADST, H_ADST, H_DCT, H_FLIPADST, IDTX, N_TX_TYPES_PLUS_LL, TxfmSize,
    TxfmType, V_ADST, V_DCT, V_FLIPADST, WHT_WHT,
};
use crate::picture::Rav1dPictureDataComponentOffset;

type Itx1dFn = fn(&mut [i32], NonZeroUsize, i32, i32);

#[derive(Clone, Copy)]
pub struct ItxfmFn {
    tx: TxfmSize,
    txtp: TxfmType,
}

impl ItxfmFn {
    pub fn call<BD: BitDepth>(
        &self,
        dst: Rav1dPictureDataComponentOffset,
        coeff: &mut [BD::Coef],
        eob: i32,
        bd: BD,
    ) {
        if self.tx == TxfmSize::S4x4 && self.txtp == WHT_WHT {
            inv_txfm_add_wht_wht_4x4_rust::<BD>(dst, coeff, bd);
            return;
        }
        macro_rules! dispatch_type {
            ($w:literal, $h:literal, $($tp:ident),+) => {
                match self.txtp {
                    $($tp => inv_txfm_add_rust::<$w, $h, $tp, BD>(dst, coeff, eob, bd),)+
                    _ => unreachable!("invalid transform type {} for {}x{}", self.txtp, $w, $h),
                }
            };
        }
        macro_rules! dispatch_16 {
            ($w:literal, $h:literal) => {
                dispatch_type!(
                    $w,
                    $h,
                    DCT_DCT,
                    ADST_DCT,
                    DCT_ADST,
                    ADST_ADST,
                    FLIPADST_DCT,
                    DCT_FLIPADST,
                    FLIPADST_FLIPADST,
                    ADST_FLIPADST,
                    FLIPADST_ADST,
                    IDTX,
                    V_DCT,
                    H_DCT,
                    V_ADST,
                    H_ADST,
                    V_FLIPADST,
                    H_FLIPADST
                )
            };
        }
        macro_rules! dispatch_12 {
            ($w:literal, $h:literal) => {
                dispatch_type!(
                    $w,
                    $h,
                    DCT_DCT,
                    ADST_DCT,
                    DCT_ADST,
                    ADST_ADST,
                    FLIPADST_DCT,
                    DCT_FLIPADST,
                    FLIPADST_FLIPADST,
                    ADST_FLIPADST,
                    FLIPADST_ADST,
                    IDTX,
                    V_DCT,
                    H_DCT
                )
            };
        }
        match self.tx {
            TxfmSize::S4x4 => dispatch_16!(4, 4),
            TxfmSize::S8x8 => dispatch_16!(8, 8),
            TxfmSize::S16x16 => dispatch_12!(16, 16),
            TxfmSize::S32x32 => dispatch_type!(32, 32, DCT_DCT, IDTX),
            TxfmSize::S64x64 => dispatch_type!(64, 64, DCT_DCT),
            TxfmSize::R4x8 => dispatch_16!(4, 8),
            TxfmSize::R8x4 => dispatch_16!(8, 4),
            TxfmSize::R8x16 => dispatch_16!(8, 16),
            TxfmSize::R16x8 => dispatch_16!(16, 8),
            TxfmSize::R16x32 => dispatch_type!(16, 32, DCT_DCT, IDTX),
            TxfmSize::R32x16 => dispatch_type!(32, 16, DCT_DCT, IDTX),
            TxfmSize::R32x64 => dispatch_type!(32, 64, DCT_DCT),
            TxfmSize::R64x32 => dispatch_type!(64, 32, DCT_DCT),
            TxfmSize::R4x16 => dispatch_16!(4, 16),
            TxfmSize::R16x4 => dispatch_16!(16, 4),
            TxfmSize::R8x32 => dispatch_type!(8, 32, DCT_DCT, IDTX),
            TxfmSize::R32x8 => dispatch_type!(32, 8, DCT_DCT, IDTX),
            TxfmSize::R16x64 => dispatch_type!(16, 64, DCT_DCT),
            TxfmSize::R64x16 => dispatch_type!(64, 16, DCT_DCT),
        }
    }
}

pub struct Rav1dInvTxfmDSPContext {
    pub itxfm_add: [[ItxfmFn; N_TX_TYPES_PLUS_LL]; TxfmSize::COUNT],
}

impl Rav1dInvTxfmDSPContext {
    pub const fn new() -> Self {
        let mut itxfm_add = [[ItxfmFn {
            tx: TxfmSize::S4x4,
            txtp: DCT_DCT,
        }; N_TX_TYPES_PLUS_LL]; TxfmSize::COUNT];
        let sizes = [
            TxfmSize::S4x4,
            TxfmSize::S8x8,
            TxfmSize::S16x16,
            TxfmSize::S32x32,
            TxfmSize::S64x64,
            TxfmSize::R4x8,
            TxfmSize::R8x4,
            TxfmSize::R8x16,
            TxfmSize::R16x8,
            TxfmSize::R16x32,
            TxfmSize::R32x16,
            TxfmSize::R32x64,
            TxfmSize::R64x32,
            TxfmSize::R4x16,
            TxfmSize::R16x4,
            TxfmSize::R8x32,
            TxfmSize::R32x8,
            TxfmSize::R16x64,
            TxfmSize::R64x16,
        ];
        let mut s = 0;
        while s < TxfmSize::COUNT {
            let mut t = 0;
            while t < N_TX_TYPES_PLUS_LL {
                itxfm_add[s][t] = ItxfmFn {
                    tx: sizes[s],
                    txtp: t as TxfmType,
                };
                t += 1;
            }
            s += 1;
        }
        Self { itxfm_add }
    }
}

impl Default for Rav1dInvTxfmDSPContext {
    fn default() -> Self {
        Self::new()
    }
}

fn inv_txfm_add<const W: usize, const H: usize, BD: BitDepth>(
    dst: Rav1dPictureDataComponentOffset,
    coeff: &mut [BD::Coef],
    eob: i32,
    shift: u8,
    first_1d_fn: Itx1dFn,
    second_1d_fn: Itx1dFn,
    has_dc_only: bool,
    bd: BD,
) {
    let bitdepth_max = bd.bitdepth_max().as_::<i32>();

    assert!(W >= 4 && W <= 64);
    assert!(H >= 4 && H <= 64);
    assert!(eob >= 0);

    let is_rect2 = W * 2 == H || H * 2 == W;
    let rnd = 1 << shift >> 1;

    if eob < has_dc_only as i32 {
        let mut dc = coeff[0].as_::<i32>();
        coeff[0] = 0.as_();
        if is_rect2 {
            dc = dc * 181 + 128 >> 8;
        }
        dc = dc * 181 + 128 >> 8;
        dc = dc + rnd >> shift;
        dc = dc * 181 + 128 + 2048 >> 12;
        let stride = dst.stride();
        let mut plane = dst.data.borrow_all_mut();
        let mut off = dst.offset;
        for _ in 0..H {
            let row = &mut plane[off..off + W];
            for px in row {
                *px = (i32::from(*px) + dc).clamp(0, 255) as u8;
            }
            off = off.wrapping_add_signed(stride);
        }
        return;
    }

    let sh = cmp::min(H, 32);
    let sw = cmp::min(W, 32);

    let coeff = &mut coeff[..sh * sw];

    let row_clip_min;
    let col_clip_min;
    if BD::BITDEPTH == 8 {
        row_clip_min = i16::MIN as i32;
        col_clip_min = i16::MIN as i32;
    } else {
        row_clip_min = (!bitdepth_max) << 7;
        col_clip_min = (!bitdepth_max) << 5;
    }
    let row_clip_max = !row_clip_min;
    let col_clip_max = !col_clip_min;

    // Right-sized stack buffer avoids zeroing 16 KiB on every 4x4/8x8 block.
    let mut tmp_small = [0i32; 256];
    let mut tmp_large;
    let tmp: &mut [i32] = if W * H <= 256 {
        &mut tmp_small[..W * H]
    } else {
        tmp_large = [0i32; 64 * 64];
        &mut tmp_large[..W * H]
    };
    let mut c = &mut tmp[..];
    for y in 0..sh {
        if is_rect2 {
            for x in 0..sw {
                c[x] = coeff[y + x * sh].as_::<i32>() * 181 + 128 >> 8;
            }
        } else {
            for x in 0..sw {
                c[x] = coeff[y + x * sh].as_();
            }
        }
        first_1d_fn(c, 1.try_into().unwrap(), row_clip_min, row_clip_max);
        c = &mut c[W..];
    }

    coeff.fill(0.into());
    for i in 0..W * sh {
        tmp[i] = iclip(tmp[i] + rnd >> shift, col_clip_min, col_clip_max);
    }

    for x in 0..W {
        second_1d_fn(
            &mut tmp[x..],
            W.try_into().unwrap(),
            col_clip_min,
            col_clip_max,
        );
    }

    let stride = dst.stride();
    let mut plane = dst.data.borrow_all_mut();
    let mut off = dst.offset;
    for y in 0..H {
        let row = &mut plane[off..off + W];
        let trow = &tmp[y * W..y * W + W];
        for x in 0..W {
            row[x] = (i32::from(row[x]) + ((trow[x] + 8) >> 4)).clamp(0, 255) as u8;
        }
        off = off.wrapping_add_signed(stride);
    }
}

fn inv_txfm_add_rust<const W: usize, const H: usize, const TYPE: TxfmType, BD: BitDepth>(
    dst: Rav1dPictureDataComponentOffset,
    coeff: &mut [BD::Coef],
    eob: i32,
    bd: BD,
) {
    let shift = match (W, H) {
        (4, 4) => 0,
        (4, 8) => 0,
        (4, 16) => 1,
        (8, 4) => 0,
        (8, 8) => 1,
        (8, 16) => 1,
        (8, 32) => 2,
        (16, 4) => 1,
        (16, 8) => 1,
        (16, 16) => 2,
        (16, 32) => 1,
        (16, 64) => 2,
        (32, 8) => 2,
        (32, 16) => 1,
        (32, 32) => 2,
        (32, 64) => 1,
        (64, 16) => 2,
        (64, 32) => 1,
        (64, 64) => 2,
        _ => unreachable!(),
    };
    let has_dc_only = TYPE == DCT_DCT;

    #[derive(Clone, Copy)]
    enum Type {
        Identity,
        Dct,
        Adst,
        FlipAdst,
    }
    use Type::*;
    // For some reason, this is flipped.
    let (second, first) = match TYPE {
        IDTX => (Identity, Identity),
        DCT_DCT => (Dct, Dct),
        ADST_DCT => (Adst, Dct),
        FLIPADST_DCT => (FlipAdst, Dct),
        H_DCT => (Identity, Dct),
        DCT_ADST => (Dct, Adst),
        ADST_ADST => (Adst, Adst),
        FLIPADST_ADST => (FlipAdst, Adst),
        DCT_FLIPADST => (Dct, FlipAdst),
        ADST_FLIPADST => (Adst, FlipAdst),
        FLIPADST_FLIPADST => (FlipAdst, FlipAdst),
        V_DCT => (Dct, Identity),
        H_ADST => (Identity, Adst),
        H_FLIPADST => (Identity, FlipAdst),
        V_ADST => (Adst, Identity),
        V_FLIPADST => (FlipAdst, Identity),

        WHT_WHT if (W, H) == (4, 4) => return inv_txfm_add_wht_wht_4x4_rust(dst, coeff, bd),

        _ => unreachable!(),
    };

    if BD::BITDEPTH == 8 && W <= 16 && H <= 16 && eob >= has_dc_only as i32 {
        let to_tx1d = |t: Type| match t {
            Identity => crate::simd_itx::Tx1d::Identity,
            Dct => crate::simd_itx::Tx1d::Dct,
            Adst => crate::simd_itx::Tx1d::Adst,
            FlipAdst => crate::simd_itx::Tx1d::FlipAdst,
        };
        let mut plane = dst.data.borrow_all_mut();
        if crate::simd_itx::inv_txfm_add_8bit::<W, H>(
            &mut plane,
            dst.offset,
            dst.stride(),
            BD::to_i16_coef_slice_mut(coeff),
            shift,
            to_tx1d(first),
            to_tx1d(second),
        ) {
            return;
        }
    }

    fn resolve_1d_fn(r#type: Type, n: usize) -> Itx1dFn {
        match (r#type, n) {
            (Identity, 4) => rav1d_inv_identity4_1d_c,
            (Identity, 8) => rav1d_inv_identity8_1d_c,
            (Identity, 16) => rav1d_inv_identity16_1d_c,
            (Identity, 32) => rav1d_inv_identity32_1d_c,
            (Dct, 4) => rav1d_inv_dct4_1d_c,
            (Dct, 8) => rav1d_inv_dct8_1d_c,
            (Dct, 16) => rav1d_inv_dct16_1d_c,
            (Dct, 32) => rav1d_inv_dct32_1d_c,
            (Dct, 64) => rav1d_inv_dct64_1d_c,
            (Adst, 4) => rav1d_inv_adst4_1d_c,
            (Adst, 8) => rav1d_inv_adst8_1d_c,
            (Adst, 16) => rav1d_inv_adst16_1d_c,
            (FlipAdst, 4) => rav1d_inv_flipadst4_1d_c,
            (FlipAdst, 8) => rav1d_inv_flipadst8_1d_c,
            (FlipAdst, 16) => rav1d_inv_flipadst16_1d_c,
            _ => unreachable!(),
        }
    }

    let first_1d_fn = resolve_1d_fn(first, W);
    let second_1d_fn = resolve_1d_fn(second, H);

    inv_txfm_add::<W, H, BD>(
        dst,
        coeff,
        eob,
        shift,
        first_1d_fn,
        second_1d_fn,
        has_dc_only,
        bd,
    )
}

/// # Safety
///
/// Must be called by [`itxfm::Fn::call`].
fn inv_txfm_add_wht_wht_4x4_rust<BD: BitDepth>(
    dst: Rav1dPictureDataComponentOffset,
    coeff: &mut [BD::Coef],
    bd: BD,
) {
    const H: usize = 4;
    const W: usize = 4;

    let coeff = &mut coeff[..W * H];

    let mut tmp = [0; W * H];
    let mut c = &mut tmp[..];
    for y in 0..H {
        for x in 0..W {
            c[x] = coeff[y + x * H].as_::<i32>() >> 2;
        }
        rav1d_inv_wht4_1d_c(c, 1.try_into().unwrap());
        c = &mut c[W..];
    }
    coeff.fill(0.into());

    for x in 0..W {
        rav1d_inv_wht4_1d_c(&mut tmp[x..], H.try_into().unwrap());
    }

    for y in 0..H {
        let dst = dst + (y as isize * dst.pixel_stride::<BD>());
        let dst = &mut *dst.slice_mut::<BD>(W);
        for x in 0..W {
            dst[x] = bd.iclip_pixel(dst[x].as_::<i32>() + tmp[y * W + x]);
        }
    }
}
