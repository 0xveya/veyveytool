//! Dynamic channels, 4, 8 or 16 at a time: 2x as fast as one at a time for
//! rotations and 4x for translations. Every function starts at channel
//! `start`, stops when fewer than its width are left and returns where.
use super::{DynRotTables, DynTransTables};
use glam::{Quat, Vec3};
use std::arch::x86_64::*;
use veyveytool_havok::Transform;

/// The x, y and z of four samples.
#[inline]
#[target_feature(enable = "sse2")]
fn axes_sse2(samples: &[[u8; 6]; 4]) -> [__m128i; 3] {
    let mut axes = [[0i32; 4]; 3];
    for (k, &[x0, x1, y0, y1, z0, z1]) in samples.iter().enumerate() {
        axes[0][k] = i32::from(u16::from_le_bytes([x0, x1]));
        axes[1][k] = i32::from(u16::from_le_bytes([y0, y1]));
        axes[2][k] = i32::from(u16::from_le_bytes([z0, z1]));
    }
    // SAFETY: both are three times four integers.
    unsafe { std::mem::transmute(axes) }
}

/// The x, y and z of eight samples, sorted in registers.
#[inline]
#[target_feature(enable = "avx2")]
fn axes_avx2(samples: &[[u8; 6]; 8]) -> [__m256i; 3] {
    let at = samples.as_ptr().cast::<__m128i>();
    // SAFETY: eight samples are three times 16 bytes.
    let parts = unsafe {
        [
            _mm_loadu_si128(at),
            _mm_loadu_si128(at.add(1)),
            _mm_loadu_si128(at.add(2)),
        ]
    };
    // Every third number starts at another place in each part.
    const fn picks(axis: usize) -> [[i8; 16]; 3] {
        let mut picks = [[-1; 16]; 3];
        let mut lane = 0;
        while lane < 8 {
            let byte = (lane * 3 + axis) * 2;
            picks[byte / 16][lane * 2] = (byte % 16) as i8;
            picks[byte / 16][lane * 2 + 1] = (byte % 16 + 1) as i8;
            lane += 1;
        }
        picks
    }
    const PICKS: [[[i8; 16]; 3]; 3] = [picks(0), picks(1), picks(2)];
    macro_rules! axis {
        ($axis:literal) => {{
            // SAFETY: a pick is 16 bytes.
            let (a, b, c) = unsafe {
                (
                    _mm_shuffle_epi8(parts[0], _mm_loadu_si128(PICKS[$axis][0].as_ptr().cast())),
                    _mm_shuffle_epi8(parts[1], _mm_loadu_si128(PICKS[$axis][1].as_ptr().cast())),
                    _mm_shuffle_epi8(parts[2], _mm_loadu_si128(PICKS[$axis][2].as_ptr().cast())),
                )
            };
            _mm256_cvtepu16_epi32(_mm_or_si128(_mm_or_si128(a, b), c))
        }};
    }
    [axis!(0), axis!(1), axis!(2)]
}

/// The x, y and z of sixteen samples.
#[inline]
#[target_feature(enable = "avx512f")]
fn axes_avx512(samples: &[[u8; 6]; 16]) -> [__m512i; 3] {
    let (low, high) = samples.split_at(8);
    let low = axes_avx2(low.try_into().unwrap());
    let high = axes_avx2(high.try_into().unwrap());
    [0, 1, 2].map(|i| _mm512_inserti64x4::<1>(_mm512_castsi256_si512(low[i]), high[i]))
}

/// The same arithmetic for one register width.
macro_rules! kernels {
    (
        $name:ident, $feature:literal, $lanes:literal, $floats:ty, $ints:ty,
        $load:ident, $load_ints:ident, $splat:ident, $splat_ints:ident,
        $add:ident, $sub:ident, $mul:ident, $div:ident,
        $and:ident, $shift_right:ident, $to_floats:ident, $axes:ident
    ) => {
        pub(super) mod $name {
            use super::*;

            const LANES: usize = $lanes;

            /// `values[at..]`, one register of it.
            #[inline]
            #[target_feature(enable = $feature)]
            fn load(values: &[f32], at: usize) -> $floats {
                let lanes: &[f32; LANES] = values[at..].first_chunk().unwrap();
                // SAFETY: `lanes` is as long as the register.
                unsafe { $load(lanes.as_ptr()) }
            }

            #[inline]
            #[target_feature(enable = $feature)]
            fn lanes(register: $floats) -> [f32; LANES] {
                // SAFETY: the register is `LANES` floats without padding.
                unsafe { std::mem::transmute(register) }
            }

            #[target_feature(enable = $feature)]
            pub fn translations(
                frame: &[u8],
                t: &DynTransTables,
                start: usize,
                pose: &mut [Transform],
            ) -> usize {
                // One length for all, so that it is checked here and not per load.
                let len = t.bone.len();
                let samples = &frame.as_chunks::<4>().0[..len];
                let ext = [t.ext_x, t.ext_y, t.ext_z].map(|axis| &axis[..len]);
                let min = [t.eff_min_x, t.eff_min_y, t.eff_min_z].map(|axis| &axis[..len]);
                let mut at = start;
                while at + LANES <= len {
                    let packed: &[[u8; 4]; LANES] = samples[at..].first_chunk().unwrap();
                    // SAFETY: `packed` is as long as the register.
                    let packed: $ints = unsafe { $load_ints(packed.as_ptr().cast()) };
                    let x = $shift_right::<21>(packed);
                    let y = $and($shift_right::<10>(packed), $splat_ints(0x7FF));
                    let z = $and(packed, $splat_ints(0x3FF));

                    let x = $mul($to_floats(x), load(ext[0], at));
                    let y = $mul($to_floats(y), load(ext[1], at));
                    let z = $mul($to_floats(z), load(ext[2], at));
                    let x = lanes($add(x, load(min[0], at)));
                    let y = lanes($add(y, load(min[1], at)));
                    let z = lanes($add(z, load(min[2], at)));

                    for (k, bone) in t.bone[at..at + LANES].iter().enumerate() {
                        if *bone != u32::MAX {
                            // Z-up to Y-up.
                            pose[*bone as usize].translation = Vec3::new(x[k], z[k], y[k]);
                        }
                    }
                    at += LANES;
                }
                at
            }

            #[target_feature(enable = $feature)]
            pub fn rotations(
                frame: &[u8],
                r: &DynRotTables,
                start: usize,
                pose: &mut [Transform],
            ) -> usize {
                let len = r.bone.len();
                let samples = &frame.as_chunks::<6>().0[..len];
                let ext = [r.ext_x, r.ext_y, r.ext_z].map(|axis| &axis[..len]);
                let min = [r.min_x, r.min_y, r.min_z].map(|axis| &axis[..len]);
                let mean = [r.mq_x, r.mq_y, r.mq_z, r.mq_w].map(|axis| &axis[..len]);
                let one = $splat(1.0);
                let mut at = start;
                while at + LANES <= len {
                    let packed: &[[u8; 6]; LANES] = samples[at..].first_chunk().unwrap();
                    let [x, y, z] = $axes(packed);
                    let dx = $mul($to_floats(x), load(ext[0], at));
                    let dy = $mul($to_floats(y), load(ext[1], at));
                    let dz = $mul($to_floats(z), load(ext[2], at));
                    let dx = $add(dx, load(min[0], at));
                    let dy = $add(dy, load(min[1], at));
                    let dz = $add(dz, load(min[2], at));

                    // `tqa`: from the stereographic projection to a unit quaternion.
                    let m = $add($add($mul(dx, dx), $mul(dy, dy)), $mul(dz, dz));
                    let inv = $div(one, $add(m, one));
                    let s = $add(inv, inv);
                    let (qx, qy, qz) = ($mul(s, dx), $mul(s, dy), $mul(s, dz));
                    let qw = $mul($sub(one, m), inv);

                    // The mean rotation times `q`.
                    let (mx, my) = (load(mean[0], at), load(mean[1], at));
                    let (mz, mw) = (load(mean[2], at), load(mean[3], at));
                    let x = $add($add($mul(mw, qx), $mul(mx, qw)), $mul(my, qz));
                    let x = lanes($sub(x, $mul(mz, qy)));
                    let y = $add($sub($mul(mw, qy), $mul(mx, qz)), $mul(my, qw));
                    let y = lanes($add(y, $mul(mz, qx)));
                    let z = $sub($add($mul(mw, qz), $mul(mx, qy)), $mul(my, qx));
                    let z = lanes($add(z, $mul(mz, qw)));
                    let w = $sub($sub($mul(mw, qw), $mul(mx, qx)), $mul(my, qy));
                    let w = lanes($sub(w, $mul(mz, qz)));

                    for (k, bone) in r.bone[at..at + LANES].iter().enumerate() {
                        if *bone != u32::MAX {
                            // Z-up to Y-up.
                            let rotation = Quat::from_xyzw(-x[k], -z[k], -y[k], w[k]);
                            pose[*bone as usize].rotation = rotation;
                        }
                    }
                    at += LANES;
                }
                at
            }
        }
    };
}

kernels!(
    sse2,
    "sse2",
    4,
    __m128,
    __m128i,
    _mm_loadu_ps,
    _mm_loadu_si128,
    _mm_set1_ps,
    _mm_set1_epi32,
    _mm_add_ps,
    _mm_sub_ps,
    _mm_mul_ps,
    _mm_div_ps,
    _mm_and_si128,
    _mm_srli_epi32,
    _mm_cvtepi32_ps,
    axes_sse2
);
kernels!(
    avx2,
    "avx2",
    8,
    __m256,
    __m256i,
    _mm256_loadu_ps,
    _mm256_loadu_si256,
    _mm256_set1_ps,
    _mm256_set1_epi32,
    _mm256_add_ps,
    _mm256_sub_ps,
    _mm256_mul_ps,
    _mm256_div_ps,
    _mm256_and_si256,
    _mm256_srli_epi32,
    _mm256_cvtepi32_ps,
    axes_avx2
);
kernels!(
    avx512,
    "avx512f",
    16,
    __m512,
    __m512i,
    _mm512_loadu_ps,
    _mm512_loadu_si512,
    _mm512_set1_ps,
    _mm512_set1_epi32,
    _mm512_add_ps,
    _mm512_sub_ps,
    _mm512_mul_ps,
    _mm512_div_ps,
    _mm512_and_si512,
    _mm512_srli_epi32,
    _mm512_cvtepi32_ps,
    axes_avx512
);
