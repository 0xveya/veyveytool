//! Deblocking loop filter (8-bit safe Rust).
//! Adapted from rav1d (BSD-2-Clause; see `LICENSE.rav1d`).
use std::cmp;
use std::ffi::c_int;

use crate::align::{Align16, AlignedVec2};
use crate::bitdepth::{AsPrimitive, BitDepth};
use crate::compat::intops::iclip;
use crate::compat::strided::Strided as _;
use crate::compat::with_offset::WithOffset;
use crate::disjoint_mut::DisjointMut;
use crate::internal::Rav1dFrameData;
use crate::lf_mask::Av1FilterLUT;
use crate::picture::Rav1dPictureDataComponentOffset;

#[derive(Clone, Copy)]
pub struct LoopFilterFn {
    hv: usize,
    yuv: usize,
}

impl LoopFilterFn {
    pub(crate) fn call<BD: BitDepth>(
        &self,
        f: &Rav1dFrameData,
        dst: Rav1dPictureDataComponentOffset,
        mask: &[u32; 3],
        lvl: WithOffset<&DisjointMut<AlignedVec2<u8>>>,
        w: usize,
    ) {
        let b4_stride = f.b4_stride as usize;
        let lut = &f.lf.lim_lut;
        let bd = BD::from_c(f.bitdepth_max);
        match (self.hv, self.yuv) {
            (0, 0) => {
                loop_filter_sb128_rust::<BD, 0, 0>(dst, mask, lvl, b4_stride, lut, w as c_int, bd)
            }
            (1, 0) => {
                loop_filter_sb128_rust::<BD, 1, 0>(dst, mask, lvl, b4_stride, lut, w as c_int, bd)
            }
            (0, 1) => {
                loop_filter_sb128_rust::<BD, 0, 1>(dst, mask, lvl, b4_stride, lut, w as c_int, bd)
            }
            _ => loop_filter_sb128_rust::<BD, 1, 1>(dst, mask, lvl, b4_stride, lut, w as c_int, bd),
        }
    }
}

pub struct LoopFilterHVDSPContext {
    pub h: LoopFilterFn,
    pub v: LoopFilterFn,
}

pub struct LoopFilterYUVDSPContext {
    pub y: LoopFilterHVDSPContext,
    pub uv: LoopFilterHVDSPContext,
}

pub struct Rav1dLoopFilterDSPContext {
    pub loop_filter_sb: LoopFilterYUVDSPContext,
}

impl Rav1dLoopFilterDSPContext {
    pub const fn new() -> Self {
        Self {
            loop_filter_sb: LoopFilterYUVDSPContext {
                y: LoopFilterHVDSPContext {
                    h: LoopFilterFn { hv: 0, yuv: 0 },
                    v: LoopFilterFn { hv: 1, yuv: 0 },
                },
                uv: LoopFilterHVDSPContext {
                    h: LoopFilterFn { hv: 0, yuv: 1 },
                    v: LoopFilterFn { hv: 1, yuv: 1 },
                },
            },
        }
    }
}

impl Default for Rav1dLoopFilterDSPContext {
    fn default() -> Self {
        Self::new()
    }
}

fn loop_filter<BD: BitDepth>(
    dst: Rav1dPictureDataComponentOffset,
    e: u8,
    i: u8,
    h: u8,
    stridea: isize,
    strideb: isize,
    wd: c_int,
    bd: BD,
) {
    if BD::BITDEPTH == 8 {
        let mut plane = dst.data.borrow_all_mut();
        crate::simd::loop_filter_8bit(&mut plane, dst.offset, e, i, h, stridea, strideb, wd);
        return;
    }

    let bitdepth_min_8 = bd.bitdepth() - 8;
    let [f, e, i, h] = [1, e, i, h].map(|n| (n as i32) << bitdepth_min_8);

    let mut plane = dst.data.borrow_all_mut();
    let base_off = dst.offset;
    for idx in 0..4 {
        let row_off = base_off.wrapping_add_signed(idx * stridea);
        let get_dst = |plane: &[u8], stride_index: isize| -> i32 {
            plane[row_off.wrapping_add_signed(strideb * stride_index)] as i32
        };
        let set_dst = |plane: &mut [u8], stride_index: isize, pixel: i32| {
            plane[row_off.wrapping_add_signed(strideb * stride_index)] = pixel as u8;
        };
        let set_dst_clipped = |plane: &mut [u8], stride_index: isize, pixel: i32| {
            plane[row_off.wrapping_add_signed(strideb * stride_index)] = pixel.clamp(0, 255) as u8;
        };

        let mut p6 = 0;
        let mut p5 = 0;
        let mut p4 = 0;
        let mut p3 = 0;
        let mut p2 = 0;
        let p1 = get_dst(&plane, -2);
        let p0 = get_dst(&plane, -1);
        let q0 = get_dst(&plane, 0);
        let q1 = get_dst(&plane, 1);
        let mut q2 = 0;
        let mut q3 = 0;
        let mut q4 = 0;
        let mut q5 = 0;
        let mut q6 = 0;
        let mut flat8out = false;
        let mut flat8in = false;

        let mut fm = (p1 - p0).abs() <= i
            && (q1 - q0).abs() <= i
            && (p0 - q0).abs() * 2 + ((p1 - q1).abs() >> 1) <= e;

        if wd > 4 {
            p2 = get_dst(&plane, -3);
            q2 = get_dst(&plane, 2);

            fm &= (p2 - p1).abs() <= i && (q2 - q1).abs() <= i;

            if wd > 6 {
                p3 = get_dst(&plane, -4);
                q3 = get_dst(&plane, 3);

                fm &= (p3 - p2).abs() <= i && (q3 - q2).abs() <= i;
            }
        }
        if !fm {
            continue;
        }

        if wd >= 16 {
            p6 = get_dst(&plane, -7);
            p5 = get_dst(&plane, -6);
            p4 = get_dst(&plane, -5);
            q4 = get_dst(&plane, 4);
            q5 = get_dst(&plane, 5);
            q6 = get_dst(&plane, 6);

            flat8out = (p6 - p0).abs() <= f
                && (p5 - p0).abs() <= f
                && (p4 - p0).abs() <= f
                && (q4 - q0).abs() <= f
                && (q5 - q0).abs() <= f
                && (q6 - q0).abs() <= f;
        }

        if wd >= 6 {
            flat8in = (p2 - p0).abs() <= f
                && (p1 - p0).abs() <= f
                && (q1 - q0).abs() <= f
                && (q2 - q0).abs() <= f;
        }

        if wd >= 8 {
            flat8in &= (p3 - p0).abs() <= f && (q3 - q0).abs() <= f;
        }

        if wd >= 16 && flat8out && flat8in {
            set_dst(
                &mut plane,
                -6,
                p6 + p6 + p6 + p6 + p6 + p6 * 2 + p5 * 2 + p4 * 2 + p3 + p2 + p1 + p0 + q0 + 8 >> 4,
            );
            set_dst(
                &mut plane,
                -5,
                p6 + p6 + p6 + p6 + p6 + p5 * 2 + p4 * 2 + p3 * 2 + p2 + p1 + p0 + q0 + q1 + 8 >> 4,
            );
            set_dst(
                &mut plane,
                -4,
                p6 + p6 + p6 + p6 + p5 + p4 * 2 + p3 * 2 + p2 * 2 + p1 + p0 + q0 + q1 + q2 + 8 >> 4,
            );
            set_dst(
                &mut plane,
                -3,
                p6 + p6 + p6 + p5 + p4 + p3 * 2 + p2 * 2 + p1 * 2 + p0 + q0 + q1 + q2 + q3 + 8 >> 4,
            );
            set_dst(
                &mut plane,
                -2,
                p6 + p6 + p5 + p4 + p3 + p2 * 2 + p1 * 2 + p0 * 2 + q0 + q1 + q2 + q3 + q4 + 8 >> 4,
            );
            set_dst(
                &mut plane,
                -1,
                p6 + p5 + p4 + p3 + p2 + p1 * 2 + p0 * 2 + q0 * 2 + q1 + q2 + q3 + q4 + q5 + 8 >> 4,
            );
            set_dst(
                &mut plane,
                0,
                p5 + p4 + p3 + p2 + p1 + p0 * 2 + q0 * 2 + q1 * 2 + q2 + q3 + q4 + q5 + q6 + 8 >> 4,
            );
            set_dst(
                &mut plane,
                1,
                p4 + p3 + p2 + p1 + p0 + q0 * 2 + q1 * 2 + q2 * 2 + q3 + q4 + q5 + q6 + q6 + 8 >> 4,
            );
            set_dst(
                &mut plane,
                2,
                p3 + p2 + p1 + p0 + q0 + q1 * 2 + q2 * 2 + q3 * 2 + q4 + q5 + q6 + q6 + q6 + 8 >> 4,
            );
            set_dst(
                &mut plane,
                3,
                p2 + p1 + p0 + q0 + q1 + q2 * 2 + q3 * 2 + q4 * 2 + q5 + q6 + q6 + q6 + q6 + 8 >> 4,
            );
            set_dst(
                &mut plane,
                4,
                p1 + p0 + q0 + q1 + q2 + q3 * 2 + q4 * 2 + q5 * 2 + q6 + q6 + q6 + q6 + q6 + 8 >> 4,
            );
            set_dst(
                &mut plane,
                5,
                p0 + q0 + q1 + q2 + q3 + q4 * 2 + q5 * 2 + q6 * 2 + q6 + q6 + q6 + q6 + q6 + 8 >> 4,
            );
        } else if wd >= 8 && flat8in {
            set_dst(
                &mut plane,
                -3,
                p3 + p3 + p3 + 2 * p2 + p1 + p0 + q0 + 4 >> 3,
            );
            set_dst(
                &mut plane,
                -2,
                p3 + p3 + p2 + 2 * p1 + p0 + q0 + q1 + 4 >> 3,
            );
            set_dst(
                &mut plane,
                -1,
                p3 + p2 + p1 + 2 * p0 + q0 + q1 + q2 + 4 >> 3,
            );
            set_dst(&mut plane, 0, p2 + p1 + p0 + 2 * q0 + q1 + q2 + q3 + 4 >> 3);
            set_dst(&mut plane, 1, p1 + p0 + q0 + 2 * q1 + q2 + q3 + q3 + 4 >> 3);
            set_dst(&mut plane, 2, p0 + q0 + q1 + 2 * q2 + q3 + q3 + q3 + 4 >> 3);
        } else if wd == 6 && flat8in {
            set_dst(&mut plane, -2, p2 + 2 * p2 + 2 * p1 + 2 * p0 + q0 + 4 >> 3);
            set_dst(&mut plane, -1, p2 + 2 * p1 + 2 * p0 + 2 * q0 + q1 + 4 >> 3);
            set_dst(&mut plane, 0, p1 + 2 * p0 + 2 * q0 + 2 * q1 + q2 + 4 >> 3);
            set_dst(&mut plane, 1, p0 + 2 * q0 + 2 * q1 + 2 * q2 + q2 + 4 >> 3);
        } else {
            let hev = (p1 - p0).abs() > h || (q1 - q0).abs() > h;

            fn iclip_diff(v: c_int, bitdepth_min_8: u8) -> i32 {
                iclip(
                    v,
                    -128 * (1 << bitdepth_min_8),
                    128 * (1 << bitdepth_min_8) - 1,
                )
            }

            if hev {
                let f = iclip_diff(p1 - q1, bitdepth_min_8);
                let f = iclip_diff(3 * (q0 - p0) + f, bitdepth_min_8);

                let f1 = cmp::min(f + 4, (128 << bitdepth_min_8) - 1) >> 3;
                let f2 = cmp::min(f + 3, (128 << bitdepth_min_8) - 1) >> 3;

                set_dst_clipped(&mut plane, -1, p0 + f2);
                set_dst_clipped(&mut plane, 0, q0 - f1);
            } else {
                let f = iclip_diff(3 * (q0 - p0), bitdepth_min_8);

                let f1 = cmp::min(f + 4, (128 << bitdepth_min_8) - 1) >> 3;
                let f2 = cmp::min(f + 3, (128 << bitdepth_min_8) - 1) >> 3;

                set_dst_clipped(&mut plane, -1, p0 + f2);
                set_dst_clipped(&mut plane, 0, q0 - f1);

                let f = (f1 + 1) >> 1;
                set_dst_clipped(&mut plane, -2, p1 + f);
                set_dst_clipped(&mut plane, 1, q1 - f);
            }
        }
    }
}

enum HV {
    H,
    V,
}
impl HV {
    #[allow(dead_code)]
    pub fn from_repr(v: usize) -> Option<Self> {
        match v {
            x if x == Self::H as usize => Some(Self::H),
            x if x == Self::V as usize => Some(Self::V),
            _ => None,
        }
    }
}

enum YUV {
    Y,
    UV,
}
impl YUV {
    #[allow(dead_code)]
    pub fn from_repr(v: usize) -> Option<Self> {
        match v {
            x if x == Self::Y as usize => Some(Self::Y),
            x if x == Self::UV as usize => Some(Self::UV),
            _ => None,
        }
    }
}

fn loop_filter_sb128_rust<BD: BitDepth, const HV: usize, const YUV: usize>(
    mut dst: Rav1dPictureDataComponentOffset,
    vmask: &[u32; 3],
    mut lvl: WithOffset<&DisjointMut<AlignedVec2<u8>>>,
    b4_stride: usize,
    lut: &Align16<Av1FilterLUT>,
    _wh: c_int,
    bd: BD,
) {
    let hv = HV::from_repr(HV).unwrap();
    let yuv = YUV::from_repr(YUV).unwrap();

    let stride = dst.pixel_stride::<BD>();
    let (stridea, strideb) = match hv {
        HV::H => (stride, 1),
        HV::V => (1, stride),
    };
    let (b4_stridea, b4_strideb) = match hv {
        HV::H => (b4_stride, 1),
        HV::V => (1, b4_stride),
    };

    let vm = match yuv {
        YUV::Y => vmask[0] | vmask[1] | vmask[2],
        YUV::UV => vmask[0] | vmask[1],
    };
    if vm == 0 {
        return;
    }
    if BD::BITDEPTH == 8 {
        let mut plane = dst.data.borrow_all_mut();
        let lvl_slice = lvl.data.borrow_all();
        let mut dst_off = dst.offset;
        let mut lvl_off = lvl.offset;
        let mut xy = 1u32;
        let wd_for = |bit: u32| -> c_int {
            match yuv {
                YUV::Y => {
                    let idx = if vmask[2] & bit != 0 {
                        2
                    } else {
                        (vmask[1] & bit != 0) as c_int
                    };
                    4 << idx
                }
                YUV::UV => {
                    let idx = (vmask[1] & bit != 0) as c_int;
                    4 + 2 * idx
                }
            }
        };
        let lvl_for = |off: usize| -> u8 {
            let l = lvl_slice[off];
            if l != 0 {
                l
            } else {
                lvl_slice[off - 4 * b4_strideb]
            }
        };
        while vm & !xy.wrapping_sub(1) != 0 {
            if vm & xy != 0 {
                let l = lvl_for(lvl_off);
                if l != 0 {
                    let h = l >> 4;
                    let e = lut.0.e[l as usize];
                    let i = lut.0.i[l as usize];
                    let wd = wd_for(xy);
                    let xy2 = xy << 1;
                    let can_pair = stridea == 1
                        && xy2 != 0
                        && (vm & xy2) != 0
                        && lvl_for(lvl_off + 4 * b4_stridea) == l
                        && wd_for(xy2) == wd;
                    crate::simd::loop_filter_8bit_n(
                        &mut plane, dst_off, e, i, h, stridea, strideb, wd, can_pair,
                    );
                    if can_pair {
                        xy <<= 2;
                        dst_off = dst_off.wrapping_add_signed(8 * stridea);
                        lvl_off += 8 * b4_stridea;
                        continue;
                    }
                }
            }
            xy <<= 1;
            dst_off = dst_off.wrapping_add_signed(4 * stridea);
            lvl_off += 4 * b4_stridea;
        }
        return;
    }
    let mut xy = 1u32;
    while vm & !xy.wrapping_sub(1) != 0 {
        'block: {
            if vm & xy == 0 {
                break 'block;
            }
            let l = *lvl.data.index(lvl.offset);
            let l = if l != 0 {
                l
            } else {
                let lvl = lvl - 4 * b4_strideb;
                *lvl.data.index(lvl.offset)
            };
            if l == 0 {
                break 'block;
            }
            let h = l >> 4;
            let e = lut.0.e[l as usize];
            let i = lut.0.i[l as usize];
            let idx = match yuv {
                YUV::Y => {
                    let idx = if vmask[2] & xy != 0 {
                        2
                    } else {
                        (vmask[1] & xy != 0) as c_int
                    };
                    4 << idx
                }
                YUV::UV => {
                    let idx = (vmask[1] & xy != 0) as c_int;
                    4 + 2 * idx
                }
            };
            loop_filter(dst, e, i, h, stridea, strideb, idx, bd);
        }
        xy <<= 1;
        dst += 4 * stridea;
        lvl += 4 * b4_stridea;
    }
}
