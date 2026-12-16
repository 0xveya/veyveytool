use super::{DynRotTables, DynTransTables, apply_dyn_rot_scalar, apply_dyn_trans_scalar};
use glam::{Quat, Vec3};
use std::arch::x86_64::*;
use veyveytool_havok::Transform;

#[target_feature(enable = "avx512f")]
pub(super) unsafe fn apply_dyn_trans_avx512(
    frame_bytes: &[u8],
    t: &DynTransTables,
    pose: &mut [Transform],
) {
    let mask11 = _mm512_set1_epi32(0x7FF);
    let mask10 = _mm512_set1_epi32(0x3FF);
    let len = t.bone.len();
    let mut i = 0usize;
    while i + 16 <= len {
        let s = unsafe { _mm512_loadu_si512(frame_bytes.as_ptr().add(i * 4) as *const __m512i) };
        let ix = _mm512_srli_epi32::<21>(s);
        let iy = _mm512_and_si512(_mm512_srli_epi32::<10>(s), mask11);
        let iz = _mm512_and_si512(s, mask10);

        let fx = _mm512_cvtepi32_ps(ix);
        let fy = _mm512_cvtepi32_ps(iy);
        let fz = _mm512_cvtepi32_ps(iz);

        let ex = unsafe { _mm512_loadu_ps(t.ext_x.as_ptr().add(i)) };
        let ey = unsafe { _mm512_loadu_ps(t.ext_y.as_ptr().add(i)) };
        let ez = unsafe { _mm512_loadu_ps(t.ext_z.as_ptr().add(i)) };
        let mx = unsafe { _mm512_loadu_ps(t.eff_min_x.as_ptr().add(i)) };
        let my = unsafe { _mm512_loadu_ps(t.eff_min_y.as_ptr().add(i)) };
        let mz = unsafe { _mm512_loadu_ps(t.eff_min_z.as_ptr().add(i)) };

        // 16 bones per iteration, bit-exact with scalar/SSE2/AVX2 IEEE-754 rounding.
        let tx = _mm512_add_ps(_mm512_mul_ps(fx, ex), mx);
        let ty = _mm512_add_ps(_mm512_mul_ps(fy, ey), my);
        let tz = _mm512_add_ps(_mm512_mul_ps(fz, ez), mz);

        let mut ox = [0.0f32; 16];
        let mut oy = [0.0f32; 16];
        let mut oz = [0.0f32; 16];
        unsafe {
            _mm512_storeu_ps(ox.as_mut_ptr(), tx);
            _mm512_storeu_ps(oy.as_mut_ptr(), ty);
            _mm512_storeu_ps(oz.as_mut_ptr(), tz);
        }
        for k in 0..16 {
            let b = t.bone[i + k];
            if b != u32::MAX {
                pose[b as usize].translation = Vec3::new(ox[k], oz[k], oy[k]);
            }
        }
        i += 16;
    }
    if i < len {
        unsafe { apply_dyn_trans_sse2(frame_bytes, t, i, pose) };
    }
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn apply_dyn_trans_avx2(
    frame_bytes: &[u8],
    t: &DynTransTables,
    pose: &mut [Transform],
) {
    let mask11 = _mm256_set1_epi32(0x7FF);
    let mask10 = _mm256_set1_epi32(0x3FF);
    let len = t.bone.len();
    let mut i = 0usize;
    while i + 8 <= len {
        let s = unsafe { _mm256_loadu_si256(frame_bytes.as_ptr().add(i * 4) as *const __m256i) };
        let ix = _mm256_srli_epi32::<21>(s);
        let iy = _mm256_and_si256(_mm256_srli_epi32::<10>(s), mask11);
        let iz = _mm256_and_si256(s, mask10);

        let fx = _mm256_cvtepi32_ps(ix);
        let fy = _mm256_cvtepi32_ps(iy);
        let fz = _mm256_cvtepi32_ps(iz);

        let ex = unsafe { _mm256_loadu_ps(t.ext_x.as_ptr().add(i)) };
        let ey = unsafe { _mm256_loadu_ps(t.ext_y.as_ptr().add(i)) };
        let ez = unsafe { _mm256_loadu_ps(t.ext_z.as_ptr().add(i)) };
        let mx = unsafe { _mm256_loadu_ps(t.eff_min_x.as_ptr().add(i)) };
        let my = unsafe { _mm256_loadu_ps(t.eff_min_y.as_ptr().add(i)) };
        let mz = unsafe { _mm256_loadu_ps(t.eff_min_z.as_ptr().add(i)) };

        let tx = _mm256_add_ps(_mm256_mul_ps(fx, ex), mx);
        let ty = _mm256_add_ps(_mm256_mul_ps(fy, ey), my);
        let tz = _mm256_add_ps(_mm256_mul_ps(fz, ez), mz);

        let mut ox = [0.0f32; 8];
        let mut oy = [0.0f32; 8];
        let mut oz = [0.0f32; 8];
        unsafe {
            _mm256_storeu_ps(ox.as_mut_ptr(), tx);
            _mm256_storeu_ps(oy.as_mut_ptr(), ty);
            _mm256_storeu_ps(oz.as_mut_ptr(), tz);
        }
        for k in 0..8 {
            let b = t.bone[i + k];
            if b != u32::MAX {
                pose[b as usize].translation = Vec3::new(ox[k], oz[k], oy[k]);
            }
        }
        i += 8;
    }
    if i < len {
        unsafe { apply_dyn_trans_sse2(frame_bytes, t, i, pose) };
    }
}

#[target_feature(enable = "sse2")]
pub(super) unsafe fn apply_dyn_trans_sse2(
    frame_bytes: &[u8],
    t: &DynTransTables,
    start: usize,
    pose: &mut [Transform],
) {
    let mask11 = _mm_set1_epi32(0x7FF);
    let mask10 = _mm_set1_epi32(0x3FF);
    let len = t.bone.len();
    let mut i = start;
    while i + 4 <= len {
        let s = unsafe { _mm_loadu_si128(frame_bytes.as_ptr().add(i * 4) as *const __m128i) };
        let ix = _mm_srli_epi32::<21>(s);
        let iy = _mm_and_si128(_mm_srli_epi32::<10>(s), mask11);
        let iz = _mm_and_si128(s, mask10);

        let fx = _mm_cvtepi32_ps(ix);
        let fy = _mm_cvtepi32_ps(iy);
        let fz = _mm_cvtepi32_ps(iz);

        let ex = unsafe { _mm_loadu_ps(t.ext_x.as_ptr().add(i)) };
        let ey = unsafe { _mm_loadu_ps(t.ext_y.as_ptr().add(i)) };
        let ez = unsafe { _mm_loadu_ps(t.ext_z.as_ptr().add(i)) };
        let mx = unsafe { _mm_loadu_ps(t.eff_min_x.as_ptr().add(i)) };
        let my = unsafe { _mm_loadu_ps(t.eff_min_y.as_ptr().add(i)) };
        let mz = unsafe { _mm_loadu_ps(t.eff_min_z.as_ptr().add(i)) };

        let tx = _mm_add_ps(_mm_mul_ps(fx, ex), mx);
        let ty = _mm_add_ps(_mm_mul_ps(fy, ey), my);
        let tz = _mm_add_ps(_mm_mul_ps(fz, ez), mz);

        let mut ox = [0.0f32; 4];
        let mut oy = [0.0f32; 4];
        let mut oz = [0.0f32; 4];
        unsafe {
            _mm_storeu_ps(ox.as_mut_ptr(), tx);
            _mm_storeu_ps(oy.as_mut_ptr(), ty);
            _mm_storeu_ps(oz.as_mut_ptr(), tz);
        }
        for k in 0..4 {
            let b = t.bone[i + k];
            if b != u32::MAX {
                pose[b as usize].translation = Vec3::new(ox[k], oz[k], oy[k]);
            }
        }
        i += 4;
    }
    apply_dyn_trans_scalar(frame_bytes, t, i, pose);
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn apply_dyn_rot_avx2(
    frame_bytes: &[u8],
    r: &DynRotTables,
    pose: &mut [Transform],
) {
    let one = _mm256_set1_ps(1.0);
    let neg_zero = _mm256_set1_ps(-0.0);
    let len = r.bone.len();
    let mut i = 0usize;
    while i + 8 <= len {
        let mut ux = [0i32; 8];
        let mut uy = [0i32; 8];
        let mut uz = [0i32; 8];
        for k in 0..8 {
            let off = (i + k) * 6;
            ux[k] = u16::from_le_bytes([frame_bytes[off], frame_bytes[off + 1]]) as i32;
            uy[k] = u16::from_le_bytes([frame_bytes[off + 2], frame_bytes[off + 3]]) as i32;
            uz[k] = u16::from_le_bytes([frame_bytes[off + 4], frame_bytes[off + 5]]) as i32;
        }
        let fx = _mm256_cvtepi32_ps(unsafe { _mm256_loadu_si256(ux.as_ptr() as *const __m256i) });
        let fy = _mm256_cvtepi32_ps(unsafe { _mm256_loadu_si256(uy.as_ptr() as *const __m256i) });
        let fz = _mm256_cvtepi32_ps(unsafe { _mm256_loadu_si256(uz.as_ptr() as *const __m256i) });

        let dx = _mm256_add_ps(
            _mm256_mul_ps(fx, unsafe { _mm256_loadu_ps(r.ext_x.as_ptr().add(i)) }),
            unsafe { _mm256_loadu_ps(r.min_x.as_ptr().add(i)) },
        );
        let dy = _mm256_add_ps(
            _mm256_mul_ps(fy, unsafe { _mm256_loadu_ps(r.ext_y.as_ptr().add(i)) }),
            unsafe { _mm256_loadu_ps(r.min_y.as_ptr().add(i)) },
        );
        let dz = _mm256_add_ps(
            _mm256_mul_ps(fz, unsafe { _mm256_loadu_ps(r.ext_z.as_ptr().add(i)) }),
            unsafe { _mm256_loadu_ps(r.min_z.as_ptr().add(i)) },
        );

        // Stereographic TQA -> unit quaternion (dx, dy, dz) -> (qx, qy, qz, qw)
        let m = _mm256_add_ps(
            _mm256_add_ps(_mm256_mul_ps(dx, dx), _mm256_mul_ps(dy, dy)),
            _mm256_mul_ps(dz, dz),
        );
        let inv = _mm256_div_ps(one, _mm256_add_ps(m, one));
        let s = _mm256_add_ps(inv, inv);
        let qx = _mm256_mul_ps(s, dx);
        let qy = _mm256_mul_ps(s, dy);
        let qz = _mm256_mul_ps(s, dz);
        let qw = _mm256_mul_ps(_mm256_sub_ps(one, m), inv);

        // Hamilton product: mean_q * q
        let mx = unsafe { _mm256_loadu_ps(r.mq_x.as_ptr().add(i)) };
        let my = unsafe { _mm256_loadu_ps(r.mq_y.as_ptr().add(i)) };
        let mz = unsafe { _mm256_loadu_ps(r.mq_z.as_ptr().add(i)) };
        let mw = unsafe { _mm256_loadu_ps(r.mq_w.as_ptr().add(i)) };

        let rx = _mm256_sub_ps(
            _mm256_add_ps(
                _mm256_add_ps(_mm256_mul_ps(mw, qx), _mm256_mul_ps(mx, qw)),
                _mm256_mul_ps(my, qz),
            ),
            _mm256_mul_ps(mz, qy),
        );
        let ry = _mm256_add_ps(
            _mm256_add_ps(
                _mm256_sub_ps(_mm256_mul_ps(mw, qy), _mm256_mul_ps(mx, qz)),
                _mm256_mul_ps(my, qw),
            ),
            _mm256_mul_ps(mz, qx),
        );
        let rz = _mm256_add_ps(
            _mm256_sub_ps(
                _mm256_add_ps(_mm256_mul_ps(mw, qz), _mm256_mul_ps(mx, qy)),
                _mm256_mul_ps(my, qx),
            ),
            _mm256_mul_ps(mz, qw),
        );
        let rw = _mm256_sub_ps(
            _mm256_sub_ps(
                _mm256_sub_ps(_mm256_mul_ps(mw, qw), _mm256_mul_ps(mx, qx)),
                _mm256_mul_ps(my, qy),
            ),
            _mm256_mul_ps(mz, qz),
        );

        // Fold Z-up -> Y-up: (-rx, -rz, -ry, rw)
        let yx = _mm256_xor_ps(rx, neg_zero);
        let yy = _mm256_xor_ps(rz, neg_zero);
        let yz = _mm256_xor_ps(ry, neg_zero);

        let mut ox = [0.0f32; 8];
        let mut oy = [0.0f32; 8];
        let mut oz = [0.0f32; 8];
        let mut ow = [0.0f32; 8];
        unsafe {
            _mm256_storeu_ps(ox.as_mut_ptr(), yx);
            _mm256_storeu_ps(oy.as_mut_ptr(), yy);
            _mm256_storeu_ps(oz.as_mut_ptr(), yz);
            _mm256_storeu_ps(ow.as_mut_ptr(), rw);
        }
        for k in 0..8 {
            let b = r.bone[i + k];
            if b != u32::MAX {
                pose[b as usize].rotation = Quat::from_xyzw(ox[k], oy[k], oz[k], ow[k]);
            }
        }
        i += 8;
    }
    if i < len {
        unsafe { apply_dyn_rot_sse2(frame_bytes, r, i, pose) };
    }
}

#[target_feature(enable = "sse2")]
pub(super) unsafe fn apply_dyn_rot_sse2(
    frame_bytes: &[u8],
    r: &DynRotTables,
    start: usize,
    pose: &mut [Transform],
) {
    let one = _mm_set1_ps(1.0);
    let neg_zero = _mm_set1_ps(-0.0);
    let len = r.bone.len();
    let mut i = start;
    while i + 4 <= len {
        let mut ux = [0i32; 4];
        let mut uy = [0i32; 4];
        let mut uz = [0i32; 4];
        for k in 0..4 {
            let off = (i + k) * 6;
            ux[k] = u16::from_le_bytes([frame_bytes[off], frame_bytes[off + 1]]) as i32;
            uy[k] = u16::from_le_bytes([frame_bytes[off + 2], frame_bytes[off + 3]]) as i32;
            uz[k] = u16::from_le_bytes([frame_bytes[off + 4], frame_bytes[off + 5]]) as i32;
        }
        let fx = _mm_cvtepi32_ps(unsafe { _mm_loadu_si128(ux.as_ptr() as *const __m128i) });
        let fy = _mm_cvtepi32_ps(unsafe { _mm_loadu_si128(uy.as_ptr() as *const __m128i) });
        let fz = _mm_cvtepi32_ps(unsafe { _mm_loadu_si128(uz.as_ptr() as *const __m128i) });

        let dx = _mm_add_ps(
            _mm_mul_ps(fx, unsafe { _mm_loadu_ps(r.ext_x.as_ptr().add(i)) }),
            unsafe { _mm_loadu_ps(r.min_x.as_ptr().add(i)) },
        );
        let dy = _mm_add_ps(
            _mm_mul_ps(fy, unsafe { _mm_loadu_ps(r.ext_y.as_ptr().add(i)) }),
            unsafe { _mm_loadu_ps(r.min_y.as_ptr().add(i)) },
        );
        let dz = _mm_add_ps(
            _mm_mul_ps(fz, unsafe { _mm_loadu_ps(r.ext_z.as_ptr().add(i)) }),
            unsafe { _mm_loadu_ps(r.min_z.as_ptr().add(i)) },
        );

        let m = _mm_add_ps(
            _mm_add_ps(_mm_mul_ps(dx, dx), _mm_mul_ps(dy, dy)),
            _mm_mul_ps(dz, dz),
        );
        let inv = _mm_div_ps(one, _mm_add_ps(m, one));
        let s = _mm_add_ps(inv, inv);
        let qx = _mm_mul_ps(s, dx);
        let qy = _mm_mul_ps(s, dy);
        let qz = _mm_mul_ps(s, dz);
        let qw = _mm_mul_ps(_mm_sub_ps(one, m), inv);

        let mx = unsafe { _mm_loadu_ps(r.mq_x.as_ptr().add(i)) };
        let my = unsafe { _mm_loadu_ps(r.mq_y.as_ptr().add(i)) };
        let mz = unsafe { _mm_loadu_ps(r.mq_z.as_ptr().add(i)) };
        let mw = unsafe { _mm_loadu_ps(r.mq_w.as_ptr().add(i)) };

        let rx = _mm_sub_ps(
            _mm_add_ps(
                _mm_add_ps(_mm_mul_ps(mw, qx), _mm_mul_ps(mx, qw)),
                _mm_mul_ps(my, qz),
            ),
            _mm_mul_ps(mz, qy),
        );
        let ry = _mm_add_ps(
            _mm_add_ps(
                _mm_sub_ps(_mm_mul_ps(mw, qy), _mm_mul_ps(mx, qz)),
                _mm_mul_ps(my, qw),
            ),
            _mm_mul_ps(mz, qx),
        );
        let rz = _mm_add_ps(
            _mm_sub_ps(
                _mm_add_ps(_mm_mul_ps(mw, qz), _mm_mul_ps(mx, qy)),
                _mm_mul_ps(my, qx),
            ),
            _mm_mul_ps(mz, qw),
        );
        let rw = _mm_sub_ps(
            _mm_sub_ps(
                _mm_sub_ps(_mm_mul_ps(mw, qw), _mm_mul_ps(mx, qx)),
                _mm_mul_ps(my, qy),
            ),
            _mm_mul_ps(mz, qz),
        );

        let yx = _mm_xor_ps(rx, neg_zero);
        let yy = _mm_xor_ps(rz, neg_zero);
        let yz = _mm_xor_ps(ry, neg_zero);

        let mut ox = [0.0f32; 4];
        let mut oy = [0.0f32; 4];
        let mut oz = [0.0f32; 4];
        let mut ow = [0.0f32; 4];
        unsafe {
            _mm_storeu_ps(ox.as_mut_ptr(), yx);
            _mm_storeu_ps(oy.as_mut_ptr(), yy);
            _mm_storeu_ps(oz.as_mut_ptr(), yz);
            _mm_storeu_ps(ow.as_mut_ptr(), rw);
        }
        for k in 0..4 {
            let b = r.bone[i + k];
            if b != u32::MAX {
                pose[b as usize].rotation = Quat::from_xyzw(ox[k], oy[k], oz[k], ow[k]);
            }
        }
        i += 4;
    }
    apply_dyn_rot_scalar(frame_bytes, r, i, pose);
}
