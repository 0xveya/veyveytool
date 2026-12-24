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
use glam::{Quat, Vec3};
use veyveytool_arena::{Arena, ArenaVec, scratch_small};
use veyveytool_havok::{Bone, Skeleton, Transform};

mod clip;
pub use clip::animation;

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
    /// The place an offset at `p` from the start of the file leads to.
    #[inline]
    fn offset(&self, p: usize) -> Result<usize> {
        self.follow(0, p)
    }
    /// The place an offset at `p` from `base` leads to. Offsets of empty lists
    /// can be anything, so only reading there fails.
    #[inline]
    fn follow(&self, base: usize, p: usize) -> Result<usize> {
        /// Past every file, and far from where adding to it wraps around.
        const NOWHERE: u64 = 1 << 48;
        Ok(base + self.u64(p)?.min(NOWHERE) as usize)
    }
    /// How many entries of `size` bytes the count at `p` says are at `at`.
    /// Checked against the file, as a wrong one would allocate gigabytes.
    fn count(&self, p: usize, at: usize, size: usize) -> Result<usize> {
        let count = self.i32(p)?.max(0) as usize;
        ensure!(
            count <= self.d.len().saturating_sub(at) / size,
            "{count} entries don't fit"
        );
        Ok(count)
    }
    fn cstr(&self, p: usize) -> String {
        const LONGEST: usize = 256;
        let rest = self.d.get(p..).unwrap_or_default();
        let rest = &rest[..rest.len().min(LONGEST)];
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
    while data.get(at..).is_some_and(|rest| rest.len() >= 0x30) {
        if r.u32(at)? != 0x18 || !matches!(r.u32(at + 4)?, 6 | 0xA) {
            // Bundles are 4-aligned; skip filler (0xCD) between them.
            at += 4;
            continue;
        }
        let kind = r.u32(at + 8)?;
        let size = usize::try_from(r.u64(at + 0x20)?)?;
        let alignment = r.u32(at + 0x28)? as usize;
        let start = align(at + 0x30, alignment.clamp(1, 64));
        match kind {
            1 if skeleton.is_none() => skeleton = Some(rig(&r, start)?),
            2 if channels.is_empty() => channels = anim_map(&r, start).unwrap_or_default(),
            _ => {}
        }
        at = start.checked_add(size).context("a bundle past the end")?;
    }
    Ok(Network {
        skeleton: skeleton.context("no rig in the morpheme network")?,
        channels,
    })
}

fn rig(r: &R, start: usize) -> Result<Skeleton> {
    scratch_small(|arena| {
        let hierarchy = r.follow(start, start + 0x20)?;
        let names_table = r.follow(start, start + 0x30)?;
        let bind = r.follow(start, start + 0x38)?;
        let count = r.i32(hierarchy)? as usize;
        ensure!(count > 0 && count < 2000, "bad rig bone count {count}");
        // A zero offset means the array follows the 16-byte header.
        let parents_at = match r.follow(hierarchy, align(hierarchy + 4, 8))? {
            at if at == hierarchy => hierarchy + 16,
            at => at,
        };
        let mut parents = arena.vec_with_capacity::<i32>(count);
        for i in 0..count {
            parents.push(r.i32(parents_at + i * 4)?);
        }
        let entries = r.i32(names_table)?.max(0) as usize;
        let offsets_at = r.follow(names_table, names_table + 0x10)?;
        let strings_at = r.follow(names_table, names_table + 0x18)?;
        let name_count = entries.min(count);
        let mut names = arena.vec_with_capacity::<String>(name_count);
        for i in 0..name_count {
            names.push(r.cstr(strings_at + r.u32(offsets_at + i * 4)? as usize));
        }
        // Bind pose: an attribute holding a transform buffer.
        let data = align(r.follow(bind, bind + 0x10)?, 0x10);
        let per_element = r.i32(data + 0x10)?.max(0) as usize;
        let elements = r.i32(data + 0x18)?.max(0) as usize;
        let descriptors = r.follow(data, data + 0x20)?;
        let pointers = r.follow(data, data + 0x28)?;
        let translations = arena.alloc_slice_fill(Vec3::ZERO, count);
        let rotations = arena.alloc_slice_fill(Quat::IDENTITY, count);
        for e in 0..elements.min(8) {
            let kind = r.i32(descriptors + e * 12)?;
            let size = r.i32(descriptors + e * 12 + 4)?.max(12) as usize;
            let base = r.follow(data, pointers + e * 8)?;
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
    let table = r.follow(start, start + 0x20)?;
    match kind {
        // Anim channel -> rig bone table.
        1 => {
            let entries = r.follow(table, table + 8)?;
            let n = r.count(table, entries, 2)?;
            (0..n).map(|i| r.u16(entries + i * 2)).collect()
        }
        // (rig, anim) pairs.
        0 => {
            let pairs = r.follow(table, table + 8)?;
            let n = r.count(table, pairs, 4)?;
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
        let static_r = indices_in(&r, r.offset(0x48)?, arena)?;
        let dynamic_r = indices_in(&r, r.offset(r.offset(0x58)?)?, arena)?;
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
mod simd;

/// `frame_bytes` must hold a sample for every channel of `t`.
fn apply_dyn_trans(frame_bytes: &[u8], t: &DynTransTables, pose: &mut [Transform]) {
    let mut done = 0;
    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("avx512f") {
            // SAFETY: AVX-512F was just detected.
            done = unsafe { simd::avx512::translations(frame_bytes, t, done, pose) };
        }
        if is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 was just detected.
            done = unsafe { simd::avx2::translations(frame_bytes, t, done, pose) };
        }
        // SAFETY: every x86-64 CPU has SSE2.
        done = unsafe { simd::sse2::translations(frame_bytes, t, done, pose) };
    }
    apply_dyn_trans_scalar(frame_bytes, t, done, pose);
}

/// `frame_bytes` must hold a sample for every channel of `r`.
fn apply_dyn_rot(frame_bytes: &[u8], r: &DynRotTables, pose: &mut [Transform]) {
    let mut done = 0;
    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("avx512f") {
            // SAFETY: AVX-512F was just detected.
            done = unsafe { simd::avx512::rotations(frame_bytes, r, done, pose) };
        }
        if is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 was just detected.
            done = unsafe { simd::avx2::rotations(frame_bytes, r, done, pose) };
        }
        // SAFETY: every x86-64 CPU has SSE2.
        done = unsafe { simd::sse2::rotations(frame_bytes, r, done, pose) };
    }
    apply_dyn_rot_scalar(frame_bytes, r, done, pose);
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
mod tests;
