//! Dark Souls II animations: NaturalMotion morpheme networks (`.nmb`, for
//! the rig and its animation-channel map) and compressed clips (`.nsa`),
//! returned as `veyveytool-havok` skeletons and animations so the 3D view
//! plays them like the other games. Layouts follow the morpheme readers in
//! SoulsAssetPipeline's SoulsFormats fork (GPL-3.0), with what they leave
//! out worked out against the game's clips: animated rotations are an 8-bit
//! mean rotation times a quantized delta, and each frame of rotation samples
//! is padded to 4 bytes.
#![allow(clippy::needless_range_loop)]
use anyhow::{Context, Result, ensure};
use glam::{Quat, Vec3, Vec4};
use veyveytool_arena::{Arena, ArenaVec, scratch_parser, scratch_small};
use veyveytool_havok::{Animation, Bone, RootMotion, Skeleton, Tracks, Transform};

struct R<'a> {
    d: &'a [u8],
}

impl R<'_> {
    #[inline]
    fn u16(&self, p: usize) -> Result<u16> {
        let end = p.checked_add(2).context("truncated")?;
        let b = self.d.get(p..end).context("truncated")?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    #[inline]
    fn i16(&self, p: usize) -> Result<i16> {
        Ok(self.u16(p)? as i16)
    }
    #[inline]
    fn u32(&self, p: usize) -> Result<u32> {
        let end = p.checked_add(4).context("truncated")?;
        let b = self.d.get(p..end).context("truncated")?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    #[inline]
    fn i32(&self, p: usize) -> Result<i32> {
        Ok(self.u32(p)? as i32)
    }
    #[inline]
    fn u64(&self, p: usize) -> Result<u64> {
        let end = p.checked_add(8).context("truncated")?;
        let b = self.d.get(p..end).context("truncated")?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }
    #[inline]
    fn f32(&self, p: usize) -> Result<f32> {
        Ok(f32::from_bits(self.u32(p)?))
    }
    #[inline]
    fn vec3(&self, p: usize) -> Result<Vec3> {
        Ok(Vec3::new(self.f32(p)?, self.f32(p + 4)?, self.f32(p + 8)?))
    }
    #[inline]
    fn quat(&self, p: usize) -> Result<Quat> {
        Ok(Quat::from_xyzw(
            self.f32(p)?,
            self.f32(p + 4)?,
            self.f32(p + 8)?,
            self.f32(p + 12)?,
        ))
    }
    fn cstr(&self, p: usize) -> String {
        let rest = self.d.get(p..).unwrap_or_default();
        let end = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
        String::from_utf8_lossy(&rest[..end]).into_owned()
    }
}

/// Morpheme rigs are Z-up; FLVERs are Y-up. Swapping Y and Z is a
/// reflection, so rotations become `(-x, -z, -y, w)`.
#[inline]
fn to_y_up(t: Transform) -> Transform {
    let q = t.rotation;
    Transform {
        translation: Vec3::new(t.translation.x, t.translation.z, t.translation.y),
        rotation: Quat::from_xyzw(-q.x, -q.z, -q.y, q.w),
        scale: t.scale,
    }
}

#[inline]
fn to_y_up_vec3(v: Vec3) -> Vec3 {
    Vec3::new(v.x, v.z, v.y)
}

#[inline]
fn to_y_up_quat(q: Quat) -> Quat {
    Quat::from_xyzw(-q.x, -q.z, -q.y, q.w)
}

#[inline]
fn align(p: usize, a: usize) -> usize {
    if a <= 1 { p } else { p.div_ceil(a) * a }
}

/// The rig of a morpheme network and its anim-channel -> rig-bone map.
pub struct Network {
    pub skeleton: Skeleton,
    /// Anim channel index -> rig bone index.
    pub channels: Vec<u16>,
}

/// Parse a 64-bit little-endian `.nmb` network: its first rig and channel map.
pub fn network(data: &[u8]) -> Result<Network> {
    let r = R { d: data };
    let mut at = 0;
    let mut skeleton = None;
    let mut channels = Vec::new();
    while at + 0x30 <= data.len() {
        if r.u32(at)? != 0x18 || !matches!(r.u32(at + 4)?, 6 | 0xA) {
            // Bundles are 4-aligned; skip filler (0xCD) between them.
            at += 4;
            continue;
        }
        let kind = r.u32(at + 8)?;
        let size = r.u64(at + 0x20)? as usize;
        let alignment = r.u32(at + 0x28)? as usize;
        let start = align(at + 0x30, alignment.clamp(1, 64));
        match kind {
            1 if skeleton.is_none() => skeleton = Some(rig(&r, start)?),
            2 if channels.is_empty() => channels = anim_map(&r, start).unwrap_or_default(),
            _ => {}
        }
        at = start + size;
    }
    Ok(Network {
        skeleton: skeleton.context("no rig in the morpheme network")?,
        channels,
    })
}

fn rig(r: &R, start: usize) -> Result<Skeleton> {
    scratch_small(|arena| {
        let hierarchy = start + r.u64(start + 0x20)? as usize;
        let names_table = start + r.u64(start + 0x30)? as usize;
        let bind = start + r.u64(start + 0x38)? as usize;
        let count = r.i32(hierarchy)? as usize;
        ensure!(count > 0 && count < 2000, "bad rig bone count {count}");
        // A zero offset means the array follows the 16-byte header.
        let parents_ptr = r.u64(align(hierarchy + 4, 8))? as usize;
        let parents_at = hierarchy + if parents_ptr == 0 { 16 } else { parents_ptr };
        let mut parents = arena.vec_with_capacity::<i32>(count);
        for i in 0..count {
            parents.push(r.i32(parents_at + i * 4)?);
        }
        let entries = r.i32(names_table)? as usize;
        let offsets_at = names_table + r.u64(names_table + 0x10)? as usize;
        let strings_at = names_table + r.u64(names_table + 0x18)? as usize;
        let name_count = entries.min(count);
        let mut names = arena.vec_with_capacity::<String>(name_count);
        for i in 0..name_count {
            names.push(r.cstr(strings_at + r.i32(offsets_at + i * 4)? as usize));
        }
        // Bind pose: an attribute holding a transform buffer.
        let buffer_ptr = r.u64(bind + 0x10)? as usize;
        let data = align(bind + buffer_ptr, 0x10);
        let per_element = r.i32(data + 0x10)? as usize;
        let elements = r.i32(data + 0x18)? as usize;
        let descriptors = data + r.u64(data + 0x20)? as usize;
        let pointers = data + r.u64(data + 0x28)? as usize;
        let translations = arena.alloc_slice_fill(Vec3::ZERO, count);
        let rotations = arena.alloc_slice_fill(Quat::IDENTITY, count);
        for e in 0..elements.min(8) {
            let kind = r.i32(descriptors + e * 12)?;
            let size = r.i32(descriptors + e * 12 + 4)?.max(12) as usize;
            let base = data + r.u64(pointers + e * 8)? as usize;
            for i in 0..per_element.min(count) {
                match kind {
                    2 => translations[i] = r.vec3(base + i * size)?,
                    6 => rotations[i] = r.quat(base + i * size)?.normalize(),
                    _ => {}
                }
            }
        }
        let mut name_iter = names.into_iter();
        let mut bones = Vec::with_capacity(count);
        for i in 0..count {
            bones.push(Bone {
                name: name_iter.next().unwrap_or_default(),
                parent: parents[i],
                reference: to_y_up(Transform {
                    translation: translations[i],
                    rotation: rotations[i],
                    scale: Vec3::ONE,
                }),
            });
        }
        Ok(Skeleton {
            name: "morpheme rig".into(),
            bones,
        })
    })
}

fn anim_map(r: &R, start: usize) -> Result<Vec<u16>> {
    let kind = r.u64(start)?;
    let table = start + r.u64(start + 0x20)? as usize;
    match kind {
        // Anim channel -> rig bone table.
        1 => {
            let n = r.u32(table)? as usize;
            let entries = table + r.u64(table + 8)? as usize;
            (0..n).map(|i| r.u16(entries + i * 2)).collect()
        }
        // (rig, anim) pairs.
        0 => {
            let n = r.i32(table)? as usize;
            let pairs = table + r.u64(table + 8)? as usize;
            let mut out = vec![u16::MAX; n];
            for i in 0..n {
                let rig = r.u16(pairs + i * 4)?;
                let anim = r.u16(pairs + i * 4 + 2)? as usize;
                if anim >= out.len() {
                    out.resize(anim + 1, u16::MAX);
                }
                out[anim] = rig;
            }
            Ok(out)
        }
        _ => Ok(Vec::new()),
    }
}

#[derive(Clone, Copy)]
struct Factor {
    min: Vec3,
    extent: Vec3,
}

#[inline]
fn factor(r: &R, p: usize) -> Result<Factor> {
    Ok(Factor {
        min: r.vec3(p)?,
        extent: r.vec3(p + 12)?,
    })
}

/// Animated translations: 11/11/10 bits packed in a u32.
#[inline]
fn packed(sample: u32, f: Factor) -> Vec3 {
    let x = (sample >> 21) & 0x7FF;
    let y = (sample >> 10) & 0x7FF;
    let z = sample & 0x3FF;
    Vec3::new(x as f32, y as f32, z as f32) * f.extent + f.min
}

/// Unchanging translations: three u16 (6 bytes).
#[inline]
fn translation(r: &R, p: usize, f: Factor) -> Result<Vec3> {
    let v = Vec3::new(r.u16(p)? as f32, r.u16(p + 2)? as f32, r.u16(p + 4)? as f32);
    Ok(v * f.extent + f.min)
}

/// A quantized tangent-of-quarter-angle vector: three u16.
#[inline]
fn sample_tqa(r: &R, p: usize, f: Factor) -> Result<Vec3> {
    let v = Vec3::new(r.u16(p)? as f32, r.u16(p + 2)? as f32, r.u16(p + 4)? as f32);
    Ok(v * f.extent + f.min)
}

#[inline]
fn rotation(r: &R, p: usize, f: Factor) -> Result<Quat> {
    Ok(tqa(sample_tqa(r, p, f)?))
}

/// Stereographic projection from tangent-of-quarter-angle vector `v` to unit quaternion.
/// `|q|² = (4|v|² + (1 - |v|²)²) / (1 + |v|²)² = 1` identically, so no `sqrt` is needed.
#[inline]
fn tqa(v: Vec3) -> Quat {
    let m = v.length_squared();
    let inv = 1.0 / (m + 1.0);
    let s = inv + inv;
    Quat::from_xyzw(s * v.x, s * v.y, s * v.z, (1.0 - m) * inv)
}

/// Rig bones with unchanging and with animated rotations in a clip.
pub fn rotation_channels(data: &[u8], net: &Network) -> Result<(Vec<usize>, Vec<usize>)> {
    scratch_small(|arena| {
        let r = R { d: data };
        let static_r = indices_in(&r, r.u64(0x48)? as usize, arena)?;
        let dynamic_r = indices_in(&r, r.u64(r.u64(0x58)? as usize)? as usize, arena)?;
        let map = |list: &[u16]| -> Vec<usize> {
            list.iter()
                .filter_map(|&c| net.channels.get(c as usize).map(|b| *b as usize))
                .collect()
        };
        Ok((map(&static_r), map(&dynamic_r)))
    })
}

fn indices_in<'a>(r: &R, p: usize, arena: &'a Arena) -> Result<ArenaVec<'a, u16>> {
    let n = r.i16(p)?.max(0) as usize;
    let mut out = arena.vec_with_capacity(n);
    for i in 0..n {
        out.push(r.u16(p + 2 + i * 2)?);
    }
    Ok(out)
}

struct DynTransTables<'a> {
    bone: &'a [u32],
    eff_min_x: &'a [f32],
    eff_min_y: &'a [f32],
    eff_min_z: &'a [f32],
    ext_x: &'a [f32],
    ext_y: &'a [f32],
    ext_z: &'a [f32],
}

struct DynRotTables<'a> {
    bone: &'a [u32],
    min_x: &'a [f32],
    min_y: &'a [f32],
    min_z: &'a [f32],
    ext_x: &'a [f32],
    ext_y: &'a [f32],
    ext_z: &'a [f32],
    mq_x: &'a [f32],
    mq_y: &'a [f32],
    mq_z: &'a [f32],
    mq_w: &'a [f32],
}

#[inline]
fn apply_dyn_trans_scalar(
    frame_bytes: &[u8],
    t: &DynTransTables,
    start: usize,
    pose: &mut [Transform],
) {
    let len = t.bone.len();
    for i in start..len {
        let b = t.bone[i];
        if b == u32::MAX {
            continue;
        }
        let off = i * 4;
        let sample = u32::from_le_bytes([
            frame_bytes[off],
            frame_bytes[off + 1],
            frame_bytes[off + 2],
            frame_bytes[off + 3],
        ]);
        let x = ((sample >> 21) & 0x7FF) as f32 * t.ext_x[i] + t.eff_min_x[i];
        let y = ((sample >> 10) & 0x7FF) as f32 * t.ext_y[i] + t.eff_min_y[i];
        let z = (sample & 0x3FF) as f32 * t.ext_z[i] + t.eff_min_z[i];
        // Fold Z-up -> Y-up directly into the store.
        pose[b as usize].translation = Vec3::new(x, z, y);
    }
}

#[inline]
fn apply_dyn_rot_scalar(
    frame_bytes: &[u8],
    r: &DynRotTables,
    start: usize,
    pose: &mut [Transform],
) {
    let len = r.bone.len();
    for i in start..len {
        let b = r.bone[i];
        if b == u32::MAX {
            continue;
        }
        let off = i * 6;
        let ux = u16::from_le_bytes([frame_bytes[off], frame_bytes[off + 1]]) as f32;
        let uy = u16::from_le_bytes([frame_bytes[off + 2], frame_bytes[off + 3]]) as f32;
        let uz = u16::from_le_bytes([frame_bytes[off + 4], frame_bytes[off + 5]]) as f32;
        let dx = ux * r.ext_x[i] + r.min_x[i];
        let dy = uy * r.ext_y[i] + r.min_y[i];
        let dz = uz * r.ext_z[i] + r.min_z[i];
        let d = tqa(Vec3::new(dx, dy, dz));
        let mq = Quat::from_xyzw(r.mq_x[i], r.mq_y[i], r.mq_z[i], r.mq_w[i]);
        pose[b as usize].rotation = to_y_up_quat(mq * d);
    }
}

#[cfg(target_arch = "x86_64")]
mod simd_x86 {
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
            let s =
                unsafe { _mm512_loadu_si512(frame_bytes.as_ptr().add(i * 4) as *const __m512i) };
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
            let s =
                unsafe { _mm256_loadu_si256(frame_bytes.as_ptr().add(i * 4) as *const __m256i) };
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
            let fx =
                _mm256_cvtepi32_ps(unsafe { _mm256_loadu_si256(ux.as_ptr() as *const __m256i) });
            let fy =
                _mm256_cvtepi32_ps(unsafe { _mm256_loadu_si256(uy.as_ptr() as *const __m256i) });
            let fz =
                _mm256_cvtepi32_ps(unsafe { _mm256_loadu_si256(uz.as_ptr() as *const __m256i) });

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
}

#[inline]
fn apply_dyn_trans(frame_bytes: &[u8], t: &DynTransTables, pose: &mut [Transform], use_avx2: bool) {
    #[cfg(all(target_arch = "x86_64", target_feature = "avx512f"))]
    {
        let _ = use_avx2;
        if t.bone.len() >= 16 {
            // SAFETY: AVX-512F enabled at compile time.
            unsafe { simd_x86::apply_dyn_trans_avx512(frame_bytes, t, pose) };
            return;
        }
        if t.bone.len() >= 8 {
            // SAFETY: AVX-512F implies AVX2 on x86_64.
            unsafe { simd_x86::apply_dyn_trans_avx2(frame_bytes, t, pose) };
            return;
        }
        if t.bone.len() >= 4 {
            unsafe { simd_x86::apply_dyn_trans_sse2(frame_bytes, t, 0, pose) };
            return;
        }
    }
    #[cfg(all(target_arch = "x86_64", not(target_feature = "avx512f")))]
    {
        if t.bone.len() >= 16 && is_x86_feature_detected!("avx512f") {
            // SAFETY: AVX-512F verified at runtime.
            unsafe { simd_x86::apply_dyn_trans_avx512(frame_bytes, t, pose) };
            return;
        }
        if use_avx2 && t.bone.len() >= 8 {
            // SAFETY: AVX2 availability checked by caller; `frame_bytes.len() >= t.bone.len() * 4`.
            unsafe { simd_x86::apply_dyn_trans_avx2(frame_bytes, t, pose) };
            return;
        }
        if t.bone.len() >= 4 {
            // SAFETY: SSE2 is baseline on x86_64; `frame_bytes.len() >= t.bone.len() * 4`.
            unsafe { simd_x86::apply_dyn_trans_sse2(frame_bytes, t, 0, pose) };
            return;
        }
    }
    let _ = use_avx2;
    apply_dyn_trans_scalar(frame_bytes, t, 0, pose);
}

#[inline]
fn apply_dyn_rot(frame_bytes: &[u8], r: &DynRotTables, pose: &mut [Transform], use_avx2: bool) {
    #[cfg(target_arch = "x86_64")]
    {
        if use_avx2 && r.bone.len() >= 8 {
            // SAFETY: AVX2 availability checked by caller; `frame_bytes.len() >= r.bone.len() * 6`.
            unsafe { simd_x86::apply_dyn_rot_avx2(frame_bytes, r, pose) };
            return;
        }
        if r.bone.len() >= 4 {
            // SAFETY: SSE2 is baseline on x86_64; `frame_bytes.len() >= r.bone.len() * 6`.
            unsafe { simd_x86::apply_dyn_rot_sse2(frame_bytes, r, 0, pose) };
            return;
        }
    }
    let _ = use_avx2;
    apply_dyn_rot_scalar(frame_bytes, r, 0, pose);
}

/// Decode an `.nsa` clip against a network's rig into per-frame local
/// transforms for every rig bone (unanimated bones keep the bind pose).
pub fn animation(data: &[u8], net: &Network) -> Result<Animation> {
    scratch_parser(|arena| {
        let r = R { d: data };
        let duration = r.f32(0x28)?;
        let fps = r.f32(0x2C)?.max(1.0);
        let static_t = indices_in(&r, r.u64(0x40)? as usize, arena)?;
        let static_r = indices_in(&r, r.u64(0x48)? as usize, arena)?;
        let dynamic_t = indices_in(&r, r.u64(r.u64(0x50)? as usize)? as usize, arena)?;
        let dynamic_r = indices_in(&r, r.u64(r.u64(0x58)? as usize)? as usize, arena)?;
        let t_count = r.i32(0x78)?.max(0) as usize;
        let r_count = r.i32(0x7C)?.max(0) as usize;
        let t_factors_base = r.u64(0x80)? as usize;
        let mut t_factors = arena.vec_with_capacity::<Factor>(t_count);
        for i in 0..t_count {
            t_factors.push(factor(&r, t_factors_base + i * 24)?);
        }
        let r_factors_base = r.u64(0x88)? as usize;
        let mut r_factors = arena.vec_with_capacity::<Factor>(r_count);
        for i in 0..r_count {
            r_factors.push(factor(&r, r_factors_base + i * 24)?);
        }
        let bones = &net.skeleton.bones;
        let n = bones.len();
        let bone_of = |channel: u16| -> Option<usize> {
            let b = match net.channels.get(channel as usize) {
                Some(b) => *b as usize,
                None if net.channels.is_empty() => channel as usize,
                None => return None,
            };
            (b < n).then_some(b)
        };
        // Keep `base` directly in Y-up space; convert static and dynamic channels on store.
        let mut base = arena.vec_with_capacity::<Transform>(n);
        for b in bones {
            base.push(b.reference);
        }
        // Static channels: one sample each.
        let seg = r.u64(0x90)? as usize;
        if seg > 0 {
            let tn = r.i32(seg)?.max(0) as usize;
            let rn = r.i32(seg + 4)?.max(0) as usize;
            let tf = factor(&r, seg + 8)?;
            let rf = factor(&r, seg + 32)?;
            let t_at = seg + r.u64(seg + 56)? as usize;
            let r_at = seg + r.u64(seg + 64)? as usize;
            for i in 0..tn.min(static_t.len()) {
                if let Some(b) = bone_of(static_t[i]) {
                    base[b].translation = to_y_up_vec3(translation(&r, t_at + i * 6, tf)?);
                }
            }
            for i in 0..rn.min(static_r.len()) {
                if let Some(b) = bone_of(static_r[i]) {
                    base[b].rotation = to_y_up_quat(rotation(&r, r_at + i * 6, rf)?);
                }
            }
        }
        // Dynamic channels: a sample per frame with per-channel factors.
        let mut frames = 1usize;
        let mut transforms: Option<Vec<Transform>> = None;
        let seg = r.u64(0x08)? as usize;
        if seg > 0 {
            let samples = r.i32(seg)?.max(0) as usize;
            let tn = r.i32(seg + 4)?.max(0) as usize;
            let rn = r.i32(seg + 8)?.max(0) as usize;
            let p = seg + 16;
            let t_frames = seg + r.u64(p)? as usize;
            let t_info = seg + r.u64(p + 8)? as usize;
            let r_frames = seg + r.u64(p + 16)? as usize;
            let r_info = seg + r.u64(p + 24)? as usize;
            // Per channel: an 8-bit mean per axis (against the header's mean
            // range) and the index of the factor set for the per-frame delta.
            let means = factor(&r, 0x60)?;
            let pick = |list: &[Factor], info: usize, i: usize| -> Factor {
                let get = |k: usize| {
                    let idx = data.get(info + i * 6 + 3 + k).copied().unwrap_or(0) as usize;
                    list.get(idx).copied().unwrap_or(Factor {
                        min: Vec3::ZERO,
                        extent: Vec3::ONE,
                    })
                };
                let (a, b, c) = (get(0), get(1), get(2));
                Factor {
                    min: Vec3::new(a.min.x, b.min.y, c.min.z),
                    extent: Vec3::new(a.extent.x, b.extent.y, c.extent.z),
                }
            };
            if samples > 0 {
                frames = samples;
                let dt_len = tn.min(dynamic_t.len());
                let dr_len = rn.min(dynamic_r.len());

                // Precompute SoA dynamic translation tables once outside the frame loop.
                let dt_bone = arena.alloc_slice_fill(u32::MAX, dt_len);
                let dt_eff_min_x = arena.alloc_slice_zeroed::<f32>(dt_len);
                let dt_eff_min_y = arena.alloc_slice_zeroed::<f32>(dt_len);
                let dt_eff_min_z = arena.alloc_slice_zeroed::<f32>(dt_len);
                let dt_ext_x = arena.alloc_slice_zeroed::<f32>(dt_len);
                let dt_ext_y = arena.alloc_slice_zeroed::<f32>(dt_len);
                let dt_ext_z = arena.alloc_slice_zeroed::<f32>(dt_len);
                for i in 0..dt_len {
                    if let Some(b) = bone_of(dynamic_t[i]) {
                        dt_bone[i] = b as u32;
                        let f = pick(&t_factors, t_info, i);
                        let m0 = data.get(t_info + i * 6).copied().unwrap_or(0) as f32;
                        let m1 = data.get(t_info + i * 6 + 1).copied().unwrap_or(0) as f32;
                        let m2 = data.get(t_info + i * 6 + 2).copied().unwrap_or(0) as f32;
                        let mean = Vec3::new(m0, m1, m2) * means.extent + means.min;
                        let eff_min = f.min + mean;
                        dt_eff_min_x[i] = eff_min.x;
                        dt_eff_min_y[i] = eff_min.y;
                        dt_eff_min_z[i] = eff_min.z;
                        dt_ext_x[i] = f.extent.x;
                        dt_ext_y[i] = f.extent.y;
                        dt_ext_z[i] = f.extent.z;
                    }
                }
                let dt_tables = DynTransTables {
                    bone: dt_bone,
                    eff_min_x: dt_eff_min_x,
                    eff_min_y: dt_eff_min_y,
                    eff_min_z: dt_eff_min_z,
                    ext_x: dt_ext_x,
                    ext_y: dt_ext_y,
                    ext_z: dt_ext_z,
                };

                // Precompute SoA dynamic rotation tables (including mean_q) once outside the frame loop.
                let dr_bone = arena.alloc_slice_fill(u32::MAX, dr_len);
                let dr_min_x = arena.alloc_slice_zeroed::<f32>(dr_len);
                let dr_min_y = arena.alloc_slice_zeroed::<f32>(dr_len);
                let dr_min_z = arena.alloc_slice_zeroed::<f32>(dr_len);
                let dr_ext_x = arena.alloc_slice_zeroed::<f32>(dr_len);
                let dr_ext_y = arena.alloc_slice_zeroed::<f32>(dr_len);
                let dr_ext_z = arena.alloc_slice_zeroed::<f32>(dr_len);
                let dr_mq_x = arena.alloc_slice_zeroed::<f32>(dr_len);
                let dr_mq_y = arena.alloc_slice_zeroed::<f32>(dr_len);
                let dr_mq_z = arena.alloc_slice_zeroed::<f32>(dr_len);
                let dr_mq_w = arena.alloc_slice_fill(1.0f32, dr_len);
                for i in 0..dr_len {
                    if let Some(b) = bone_of(dynamic_r[i]) {
                        dr_bone[i] = b as u32;
                        let f = pick(&r_factors, r_info, i);
                        dr_min_x[i] = f.min.x;
                        dr_min_y[i] = f.min.y;
                        dr_min_z[i] = f.min.z;
                        dr_ext_x[i] = f.extent.x;
                        dr_ext_y[i] = f.extent.y;
                        dr_ext_z[i] = f.extent.z;
                        let b0 = data.get(r_info + i * 6).copied().unwrap_or(128) as f32;
                        let b1 = data.get(r_info + i * 6 + 1).copied().unwrap_or(128) as f32;
                        let b2 = data.get(r_info + i * 6 + 2).copied().unwrap_or(128) as f32;
                        let rm = Vec3::new(b0, b1, b2) * (2.0 / 255.0) - Vec3::ONE;
                        let mq = tqa(rm);
                        dr_mq_x[i] = mq.x;
                        dr_mq_y[i] = mq.y;
                        dr_mq_z[i] = mq.z;
                        dr_mq_w[i] = mq.w;
                    }
                }
                let dr_tables = DynRotTables {
                    bone: dr_bone,
                    min_x: dr_min_x,
                    min_y: dr_min_y,
                    min_z: dr_min_z,
                    ext_x: dr_ext_x,
                    ext_y: dr_ext_y,
                    ext_z: dr_ext_z,
                    mq_x: dr_mq_x,
                    mq_y: dr_mq_y,
                    mq_z: dr_mq_z,
                    mq_w: dr_mq_w,
                };

                #[cfg(target_arch = "x86_64")]
                let use_avx2 = is_x86_feature_detected!("avx2");
                #[cfg(not(target_arch = "x86_64"))]
                let use_avx2 = false;

                let r_row_stride = (rn * 6).next_multiple_of(4);
                let mut out = vec![Transform::IDENTITY; samples * n];
                for f in 0..samples {
                    let pose = &mut out[f * n..(f + 1) * n];
                    pose.copy_from_slice(&base);
                    if dt_len > 0 {
                        let row_start = t_frames + f * tn * 4;
                        if let Some(slice) = data.get(row_start..row_start + dt_len * 4) {
                            apply_dyn_trans(slice, &dt_tables, pose, use_avx2);
                        } else {
                            for i in 0..dt_len {
                                let b = dt_tables.bone[i];
                                if b != u32::MAX {
                                    let sample = r.u32(row_start + i * 4)?;
                                    let x = ((sample >> 21) & 0x7FF) as f32 * dt_tables.ext_x[i]
                                        + dt_tables.eff_min_x[i];
                                    let y = ((sample >> 10) & 0x7FF) as f32 * dt_tables.ext_y[i]
                                        + dt_tables.eff_min_y[i];
                                    let z = (sample & 0x3FF) as f32 * dt_tables.ext_z[i]
                                        + dt_tables.eff_min_z[i];
                                    pose[b as usize].translation = Vec3::new(x, z, y);
                                }
                            }
                        }
                    }
                    if dr_len > 0 {
                        let row_start = r_frames + f * r_row_stride;
                        if let Some(slice) = data.get(row_start..row_start + dr_len * 6) {
                            apply_dyn_rot(slice, &dr_tables, pose, use_avx2);
                        } else {
                            for i in 0..dr_len {
                                let b = dr_tables.bone[i];
                                if b != u32::MAX {
                                    let p = row_start + i * 6;
                                    let dx =
                                        r.u16(p)? as f32 * dr_tables.ext_x[i] + dr_tables.min_x[i];
                                    let dy = r.u16(p + 2)? as f32 * dr_tables.ext_y[i]
                                        + dr_tables.min_y[i];
                                    let dz = r.u16(p + 4)? as f32 * dr_tables.ext_z[i]
                                        + dr_tables.min_z[i];
                                    let d = tqa(Vec3::new(dx, dy, dz));
                                    let mq = Quat::from_xyzw(
                                        dr_tables.mq_x[i],
                                        dr_tables.mq_y[i],
                                        dr_tables.mq_z[i],
                                        dr_tables.mq_w[i],
                                    );
                                    pose[b as usize].rotation = to_y_up_quat(mq * d);
                                }
                            }
                        }
                    }
                }
                transforms = Some(out);
            }
        }
        // Root motion: translation and yaw per sample.
        let mut root_motion = None;
        let seg = r.u64(0xB8)? as usize;
        if seg > 0 {
            let samples = r.i32(seg + 0x24)?.max(0) as usize;
            let f = factor(&r, seg + 0x28)?;
            let t_ptr = r.u64(seg + 0x58)? as usize;
            let q_ptr = r.u64(seg + 0x60)? as usize;
            let mut out = Vec::with_capacity(samples);
            for i in 0..samples.min(10_000) {
                let t = if t_ptr > 0 {
                    packed(r.u32(seg + t_ptr + i * 4)?, f)
                } else {
                    Vec3::ZERO
                };
                let yaw = if q_ptr > 0 {
                    let q = rotation(&r, seg + q_ptr + i * 6, f)?;
                    q.to_euler(glam::EulerRot::ZXY).0
                } else {
                    0.0
                };
                // Z-up root motion -> Y-up (the reflection also flips the yaw).
                out.push(Vec4::new(t.x, t.z, t.y, -yaw));
            }
            if !out.is_empty() {
                root_motion = Some(RootMotion {
                    duration,
                    samples: out,
                });
            }
        }
        let transforms = transforms.unwrap_or_else(|| base.to_vec());
        Ok(Animation {
            duration,
            frame_duration: 1.0 / fps,
            track_count: n,
            tracks: Tracks::Interleaved { frames, transforms },
            track_to_bone: Vec::new(),
            additive: false,
            root_motion,
        })
    })
}

/// `a00_16_0720_DmgDown….nsa` -> (160720, "DmgDown…"), `a65_10_1010_…` ->
/// 65101010: the TAE animation id and the clip's name.
pub fn clip_id(name: &str) -> Option<(u64, String)> {
    let base = name.rsplit(['\\', '/']).next()?;
    let stem = base.strip_suffix(".nsa")?;
    let mut parts = stem.splitn(4, '_');
    let prefix: u64 = parts.next()?.strip_prefix('a')?.parse().ok()?;
    let group: u64 = parts.next()?.parse().ok()?;
    let id: u64 = parts.next()?.parse().ok()?;
    let label = parts.next().unwrap_or("");
    let label = label.rsplit_once('_').map(|(l, _)| l).unwrap_or(label);
    let label = label
        .trim_end_matches("_untitled")
        .trim_end_matches("_untit")
        .to_owned();
    Some((prefix * 1_000_000 + group * 10_000 + id, label))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert_eq!(
            clip_id(r"\a00_16_0015_DmgKnockBackLight_2a39c2ff.nsa")
                .unwrap()
                .0,
            160015
        );
        assert_eq!(
            clip_id("a00_00_0000_Idle_untitled_d40e5525.nsa").unwrap().0,
            0
        );
        assert_eq!(
            clip_id(r"\a65_10_1010_Attack_10_1_1_unt_723832d6.nsa")
                .unwrap()
                .0,
            65101010
        );
    }

    #[test]
    fn tqa_is_already_unit_norm() {
        for x in [-2.5f32, -1.0, -0.3, 0.0, 0.25, 0.8, 3.0] {
            for y in [-1.7f32, 0.0, 0.4, 1.5] {
                for z in [-0.9f32, 0.0, 0.6, 2.0] {
                    let v = Vec3::new(x, y, z);
                    let q = tqa(v);
                    let m = v.length_squared();
                    let s = 2.0 / (m + 1.0);
                    let q_ref = Quat::from_xyzw(s * v.x, s * v.y, s * v.z, (1.0 - m) / (1.0 + m))
                        .normalize();
                    assert!((q.length() - 1.0).abs() < 1e-6);
                    assert!(
                        (Vec4::from(q) - Vec4::from(q_ref)).abs().max_element() < 1e-6,
                        "v={v:?} q={q:?} q_ref={q_ref:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn simd_dynamic_trans_and_rot_match_scalar() {
        let count = 21usize;
        let bone: Vec<u32> = (0..count)
            .map(|i| if i == 5 { u32::MAX } else { i as u32 })
            .collect();
        let eff_min_x: Vec<f32> = (0..count).map(|i| -1.0 + i as f32 * 0.1).collect();
        let eff_min_y: Vec<f32> = (0..count).map(|i| -0.5 + i as f32 * 0.07).collect();
        let eff_min_z: Vec<f32> = (0..count).map(|i| 0.2 - i as f32 * 0.05).collect();
        let ext_x: Vec<f32> = (0..count).map(|i| 0.001 * (i as f32 + 1.0)).collect();
        let ext_y: Vec<f32> = (0..count).map(|i| 0.0015 * (i as f32 + 1.0)).collect();
        let ext_z: Vec<f32> = (0..count).map(|i| 0.002 * (i as f32 + 1.0)).collect();
        let dt = DynTransTables {
            bone: &bone,
            eff_min_x: &eff_min_x,
            eff_min_y: &eff_min_y,
            eff_min_z: &eff_min_z,
            ext_x: &ext_x,
            ext_y: &ext_y,
            ext_z: &ext_z,
        };
        let mut t_bytes = Vec::new();
        for i in 0..count {
            let x = ((i as u32 * 97) & 0x7FF) << 21;
            let y = ((i as u32 * 131 + 17) & 0x7FF) << 10;
            let z = (i as u32 * 53 + 9) & 0x3FF;
            t_bytes.extend_from_slice(&(x | y | z).to_le_bytes());
        }

        let mut mq_x = Vec::with_capacity(count);
        let mut mq_y = Vec::with_capacity(count);
        let mut mq_z = Vec::with_capacity(count);
        let mut mq_w = Vec::with_capacity(count);
        for i in 0..count {
            let q = tqa(Vec3::new(
                -0.4 + i as f32 * 0.04,
                0.3 - i as f32 * 0.03,
                -0.2 + i as f32 * 0.02,
            ));
            mq_x.push(q.x);
            mq_y.push(q.y);
            mq_z.push(q.z);
            mq_w.push(q.w);
        }
        let dr = DynRotTables {
            bone: &bone,
            min_x: &eff_min_x,
            min_y: &eff_min_y,
            min_z: &eff_min_z,
            ext_x: &ext_x,
            ext_y: &ext_y,
            ext_z: &ext_z,
            mq_x: &mq_x,
            mq_y: &mq_y,
            mq_z: &mq_z,
            mq_w: &mq_w,
        };
        let mut r_bytes = Vec::new();
        for i in 0..count {
            let ux = (i as u16).wrapping_mul(317).wrapping_add(11);
            let uy = (i as u16).wrapping_mul(521).wrapping_add(29);
            let uz = (i as u16).wrapping_mul(733).wrapping_add(47);
            r_bytes.extend_from_slice(&ux.to_le_bytes());
            r_bytes.extend_from_slice(&uy.to_le_bytes());
            r_bytes.extend_from_slice(&uz.to_le_bytes());
        }

        let mut pose_scalar = vec![Transform::IDENTITY; count];
        let mut pose_simd = vec![Transform::IDENTITY; count];
        apply_dyn_trans_scalar(&t_bytes, &dt, 0, &mut pose_scalar);
        apply_dyn_rot_scalar(&r_bytes, &dr, 0, &mut pose_scalar);

        #[cfg(target_arch = "x86_64")]
        let use_avx2 = is_x86_feature_detected!("avx2");
        #[cfg(not(target_arch = "x86_64"))]
        let use_avx2 = false;
        apply_dyn_trans(&t_bytes, &dt, &mut pose_simd, use_avx2);
        apply_dyn_rot(&r_bytes, &dr, &mut pose_simd, use_avx2);

        for i in 0..count {
            assert!(
                (pose_scalar[i].translation - pose_simd[i].translation).length() < 1e-6,
                "trans mismatch at {i}"
            );
            assert!(
                (Vec4::from(pose_scalar[i].rotation) - Vec4::from(pose_simd[i].rotation))
                    .abs()
                    .max_element()
                    < 1e-6,
                "rot mismatch at {i}"
            );
        }
    }

    #[test]
    fn synthetic_nsa_decodes_static_and_dynamic() {
        let mut buf = vec![0u8; 0x300];
        let write_u16 =
            |b: &mut [u8], p: usize, v: u16| b[p..p + 2].copy_from_slice(&v.to_le_bytes());
        let write_u32 =
            |b: &mut [u8], p: usize, v: u32| b[p..p + 4].copy_from_slice(&v.to_le_bytes());
        let write_u64 =
            |b: &mut [u8], p: usize, v: u64| b[p..p + 8].copy_from_slice(&v.to_le_bytes());
        let write_f32 =
            |b: &mut [u8], p: usize, v: f32| b[p..p + 4].copy_from_slice(&v.to_le_bytes());

        // Header
        write_f32(&mut buf, 0x28, 1.0); // duration
        write_f32(&mut buf, 0x2C, 30.0); // fps
        // static_t at 0x100 (1 channel: bone 0)
        write_u64(&mut buf, 0x40, 0x100);
        write_u16(&mut buf, 0x100, 1);
        write_u16(&mut buf, 0x102, 0);
        // static_r at 0x108 (0 channels)
        write_u64(&mut buf, 0x48, 0x108);
        write_u16(&mut buf, 0x108, 0);
        // dynamic_t indirect pointer at 0x110 -> 0x118 (1 channel: bone 1)
        write_u64(&mut buf, 0x50, 0x110);
        write_u64(&mut buf, 0x110, 0x118);
        write_u16(&mut buf, 0x118, 1);
        write_u16(&mut buf, 0x11A, 1);
        // dynamic_r indirect pointer at 0x120 -> 0x128 (1 channel: bone 1)
        write_u64(&mut buf, 0x58, 0x120);
        write_u64(&mut buf, 0x120, 0x128);
        write_u16(&mut buf, 0x128, 1);
        write_u16(&mut buf, 0x12A, 1);
        // header mean factor at 0x60: min=(0,0,0), extent=(0,0,0)
        // t_count=1, r_count=1
        write_u32(&mut buf, 0x78, 1);
        write_u32(&mut buf, 0x7C, 1);
        // t_factors at 0x130: min=(1,2,3), extent=(1,1,1)
        write_u64(&mut buf, 0x80, 0x130);
        write_f32(&mut buf, 0x130, 1.0);
        write_f32(&mut buf, 0x134, 2.0);
        write_f32(&mut buf, 0x138, 3.0);
        write_f32(&mut buf, 0x13C, 1.0);
        write_f32(&mut buf, 0x140, 1.0);
        write_f32(&mut buf, 0x144, 1.0);
        // r_factors at 0x150: min=(0,0,0), extent=(0,0,0)
        write_u64(&mut buf, 0x88, 0x150);

        // Static segment at 0x170
        let s_seg = 0x170;
        write_u64(&mut buf, 0x90, s_seg as u64);
        write_u32(&mut buf, s_seg, 1); // tn
        write_u32(&mut buf, s_seg + 4, 0); // rn
        // tf: min=(10,20,30), extent=(1,1,1)
        write_f32(&mut buf, s_seg + 8, 10.0);
        write_f32(&mut buf, s_seg + 12, 20.0);
        write_f32(&mut buf, s_seg + 16, 30.0);
        write_f32(&mut buf, s_seg + 20, 1.0);
        write_f32(&mut buf, s_seg + 24, 1.0);
        write_f32(&mut buf, s_seg + 28, 1.0);
        write_u64(&mut buf, s_seg + 56, 72); // t_at
        write_u64(&mut buf, s_seg + 64, 80); // r_at
        // static_t sample: (1, 2, 3) -> Z-up (11, 22, 33) -> Y-up (11, 33, 22)
        write_u16(&mut buf, s_seg + 72, 1);
        write_u16(&mut buf, s_seg + 74, 2);
        write_u16(&mut buf, s_seg + 76, 3);

        // Dynamic segment at 0x200
        let d_seg = 0x200;
        write_u64(&mut buf, 0x08, d_seg as u64);
        write_u32(&mut buf, d_seg, 2); // 2 frames
        write_u32(&mut buf, d_seg + 4, 1); // tn=1
        write_u32(&mut buf, d_seg + 8, 1); // rn=1
        write_u64(&mut buf, d_seg + 16, 48); // t_frames
        write_u64(&mut buf, d_seg + 24, 64); // t_info
        write_u64(&mut buf, d_seg + 32, 72); // r_frames
        write_u64(&mut buf, d_seg + 40, 96); // r_info
        // Frame 0 t sample: (2, 3, 4) -> Z-up (3, 5, 7) -> Y-up (3, 7, 5)
        let f0 = (2u32 << 21) | (3u32 << 10) | 4u32;
        let f1 = (5u32 << 21) | (6u32 << 10) | 7u32;
        write_u32(&mut buf, d_seg + 48, f0);
        write_u32(&mut buf, d_seg + 52, f1);
        // r_info: mean bytes (127, 127, 127) ~ 0, factor indices (0,0,0)
        buf[d_seg + 96] = 128;
        buf[d_seg + 97] = 128;
        buf[d_seg + 98] = 128;

        let net = Network {
            skeleton: Skeleton {
                name: "test".into(),
                bones: vec![
                    Bone {
                        name: "b0".into(),
                        parent: -1,
                        reference: Transform::IDENTITY,
                    },
                    Bone {
                        name: "b1".into(),
                        parent: 0,
                        reference: Transform::IDENTITY,
                    },
                ],
            },
            channels: vec![0, 1],
        };
        let anim = animation(&buf, &net).unwrap();
        assert_eq!(anim.frame_count(), 2);
        let Tracks::Interleaved { frames, transforms } = anim.tracks else {
            panic!("expected interleaved");
        };
        assert_eq!(frames, 2);
        assert_eq!(transforms[0].translation, Vec3::new(11.0, 33.0, 22.0));
        assert_eq!(transforms[1].translation, Vec3::new(3.0, 7.0, 5.0));
        assert_eq!(transforms[2].translation, Vec3::new(11.0, 33.0, 22.0));
        assert_eq!(transforms[3].translation, Vec3::new(6.0, 10.0, 8.0));
    }
}
