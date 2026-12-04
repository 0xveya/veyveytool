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
use veyveytool_havok::{Animation, Bone, RootMotion, Skeleton, Tracks, Transform};

struct R<'a> {
    d: &'a [u8],
}

impl R<'_> {
    fn u16(&self, p: usize) -> Result<u16> {
        Ok(u16::from_le_bytes(
            self.d.get(p..p + 2).context("truncated")?.try_into()?,
        ))
    }
    fn i16(&self, p: usize) -> Result<i16> {
        Ok(self.u16(p)? as i16)
    }
    fn u32(&self, p: usize) -> Result<u32> {
        Ok(u32::from_le_bytes(
            self.d.get(p..p + 4).context("truncated")?.try_into()?,
        ))
    }
    fn i32(&self, p: usize) -> Result<i32> {
        Ok(self.u32(p)? as i32)
    }
    fn u64(&self, p: usize) -> Result<u64> {
        Ok(u64::from_le_bytes(
            self.d.get(p..p + 8).context("truncated")?.try_into()?,
        ))
    }
    fn f32(&self, p: usize) -> Result<f32> {
        Ok(f32::from_bits(self.u32(p)?))
    }
    fn vec3(&self, p: usize) -> Result<Vec3> {
        Ok(Vec3::new(self.f32(p)?, self.f32(p + 4)?, self.f32(p + 8)?))
    }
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
fn to_y_up(t: Transform) -> Transform {
    let q = t.rotation;
    Transform {
        translation: Vec3::new(t.translation.x, t.translation.z, t.translation.y),
        rotation: Quat::from_xyzw(-q.x, -q.z, -q.y, q.w),
        scale: t.scale,
    }
}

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
    let hierarchy = start + r.u64(start + 0x20)? as usize;
    let names_table = start + r.u64(start + 0x30)? as usize;
    let bind = start + r.u64(start + 0x38)? as usize;
    let count = r.i32(hierarchy)? as usize;
    ensure!(count > 0 && count < 2000, "bad rig bone count {count}");
    // A zero offset means the array follows the 16-byte header.
    let parents_ptr = r.u64(align(hierarchy + 4, 8))? as usize;
    let parents_at = hierarchy + if parents_ptr == 0 { 16 } else { parents_ptr };
    let parents: Vec<i32> = (0..count)
        .map(|i| r.i32(parents_at + i * 4))
        .collect::<Result<_>>()?;
    let entries = r.i32(names_table)? as usize;
    let offsets_at = names_table + r.u64(names_table + 0x10)? as usize;
    let strings_at = names_table + r.u64(names_table + 0x18)? as usize;
    let names: Vec<String> = (0..entries.min(count))
        .map(|i| Ok(r.cstr(strings_at + r.i32(offsets_at + i * 4)? as usize)))
        .collect::<Result<_>>()?;
    // Bind pose: an attribute holding a transform buffer.
    let buffer_ptr = r.u64(bind + 0x10)? as usize;
    let data = align(bind + buffer_ptr, 0x10);
    let per_element = r.i32(data + 0x10)? as usize;
    let elements = r.i32(data + 0x18)? as usize;
    let descriptors = data + r.u64(data + 0x20)? as usize;
    let pointers = data + r.u64(data + 0x28)? as usize;
    let mut translations = vec![Vec3::ZERO; count];
    let mut rotations = vec![Quat::IDENTITY; count];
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
    Ok(Skeleton {
        name: "morpheme rig".into(),
        bones: (0..count)
            .map(|i| Bone {
                name: names.get(i).cloned().unwrap_or_default(),
                parent: parents[i],
                reference: to_y_up(Transform {
                    translation: translations[i],
                    rotation: rotations[i],
                    scale: Vec3::ONE,
                }),
            })
            .collect(),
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

fn factor(r: &R, p: usize) -> Result<Factor> {
    Ok(Factor {
        min: r.vec3(p)?,
        extent: r.vec3(p + 12)?,
    })
}

/// Animated translations: 11/11/10 bits packed in a u32.
fn packed(sample: u32, f: Factor) -> Vec3 {
    let x = (sample >> 21) & 0x7FF;
    let y = (sample >> 10) & 0x7FF;
    let z = sample & 0x3FF;
    Vec3::new(x as f32, y as f32, z as f32) * f.extent + f.min
}

/// Unchanging translations: three u16 (6 bytes).
fn translation(r: &R, p: usize, f: Factor) -> Result<Vec3> {
    let v = Vec3::new(r.u16(p)? as f32, r.u16(p + 2)? as f32, r.u16(p + 4)? as f32);
    Ok(v * f.extent + f.min)
}

/// A quantized tangent-of-quarter-angle vector: three u16.
fn sample_tqa(r: &R, p: usize, f: Factor) -> Result<Vec3> {
    let v = Vec3::new(r.u16(p)? as f32, r.u16(p + 2)? as f32, r.u16(p + 4)? as f32);
    Ok(v * f.extent + f.min)
}

fn rotation(r: &R, p: usize, f: Factor) -> Result<Quat> {
    Ok(tqa(sample_tqa(r, p, f)?))
}

fn tqa(v: Vec3) -> Quat {
    let m = v.length_squared();
    let s = 2.0 / (m + 1.0);
    Quat::from_xyzw(s * v.x, s * v.y, s * v.z, (1.0 - m) / (1.0 + m)).normalize()
}

/// Rig bones with unchanging and with animated rotations in a clip.
pub fn rotation_channels(data: &[u8], net: &Network) -> Result<(Vec<usize>, Vec<usize>)> {
    let r = R { d: data };
    let static_r = indices(&r, r.u64(0x48)? as usize)?;
    let dynamic_r = indices(&r, r.u64(r.u64(0x58)? as usize)? as usize)?;
    let map = |list: Vec<u16>| -> Vec<usize> {
        list.into_iter()
            .filter_map(|c| net.channels.get(c as usize).map(|b| *b as usize))
            .collect()
    };
    Ok((map(static_r), map(dynamic_r)))
}

fn indices(r: &R, p: usize) -> Result<Vec<u16>> {
    let n = r.i16(p)?.max(0) as usize;
    (0..n).map(|i| r.u16(p + 2 + i * 2)).collect()
}

/// Decode an `.nsa` clip against a network's rig into per-frame local
/// transforms for every rig bone (unanimated bones keep the bind pose).
pub fn animation(data: &[u8], net: &Network) -> Result<Animation> {
    let r = R { d: data };
    let duration = r.f32(0x28)?;
    let fps = r.f32(0x2C)?.max(1.0);
    let static_t = indices(&r, r.u64(0x40)? as usize)?;
    let static_r = indices(&r, r.u64(0x48)? as usize)?;
    let dynamic_t = indices(&r, r.u64(r.u64(0x50)? as usize)? as usize)?;
    let dynamic_r = indices(&r, r.u64(r.u64(0x58)? as usize)? as usize)?;
    let t_count = r.i32(0x78)?.max(0) as usize;
    let r_count = r.i32(0x7C)?.max(0) as usize;
    let t_factors: Vec<Factor> = (0..t_count)
        .map(|i| factor(&r, r.u64(0x80)? as usize + i * 24))
        .collect::<Result<_>>()?;
    let r_factors: Vec<Factor> = (0..r_count)
        .map(|i| factor(&r, r.u64(0x88)? as usize + i * 24))
        .collect::<Result<_>>()?;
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
    // Decode in the rig's Z-up space, convert each pose at the end.
    let from_y_up = |t: Transform| to_y_up(t); // the swap is its own inverse
    let mut base: Vec<Transform> = bones.iter().map(|b| from_y_up(b.reference)).collect();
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
                base[b].translation = translation(&r, t_at + i * 6, tf)?;
            }
        }
        for i in 0..rn.min(static_r.len()) {
            if let Some(b) = bone_of(static_r[i]) {
                base[b].rotation = rotation(&r, r_at + i * 6, rf)?;
            }
        }
    }
    // Dynamic channels: a sample per frame with per-channel factors.
    let mut frames = 1;
    let mut transforms = base.clone();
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
        // Byte `k` (0-2 mean xyz, 3-5 factor set xyz) of channel `i`'s info.
        let at = |info: usize, i: usize, k: usize| info + i * 6 + k;
        let mean = |info: usize, i: usize| -> Vec3 {
            let b = |k: usize| data.get(at(info, i, k)).copied().unwrap_or(0) as f32;
            Vec3::new(b(0), b(1), b(2)) * means.extent + means.min
        };
        // Rotation means are 8-bit over [-1, 1] (tangent-of-quarter-angle).
        let rotation_mean = |info: usize, i: usize| -> Vec3 {
            let b = |k: usize| data.get(at(info, i, k)).copied().unwrap_or(128) as f32;
            Vec3::new(b(0), b(1), b(2)) / 255.0 * 2.0 - Vec3::ONE
        };
        let pick = |list: &[Factor], info: usize, i: usize| -> Result<Factor> {
            let idx = |k: usize| -> Result<usize> {
                Ok(*data.get(at(info, i, 3 + k)).context("factor index")? as usize)
            };
            let get = |k: usize| {
                list.get(idx(k).unwrap_or(0)).copied().unwrap_or(Factor {
                    min: Vec3::ZERO,
                    extent: Vec3::ONE,
                })
            };
            let (a, b, c) = (get(0), get(1), get(2));
            Ok(Factor {
                min: Vec3::new(a.min.x, b.min.y, c.min.z),
                extent: Vec3::new(a.extent.x, b.extent.y, c.extent.z),
            })
        };
        if samples > 0 {
            frames = samples;
            transforms = Vec::with_capacity(samples * n);
            for f in 0..samples {
                let mut pose = base.clone();
                for i in 0..tn.min(dynamic_t.len()) {
                    if let Some(b) = bone_of(dynamic_t[i]) {
                        let sample = r.u32(t_frames + (f * tn + i) * 4)?;
                        pose[b].translation =
                            packed(sample, pick(&t_factors, t_info, i)?) + mean(t_info, i);
                    }
                }
                for i in 0..rn.min(dynamic_r.len()) {
                    if let Some(b) = bone_of(dynamic_r[i]) {
                        // Each frame's samples are padded to 4 bytes.
                        let p = r_frames + f * (rn * 6).next_multiple_of(4) + i * 6;
                        // The 8-bit mean rotation, then the per-frame delta
                        // on top of it (both tangent-of-quarter-angle).
                        let delta = sample_tqa(&r, p, pick(&r_factors, r_info, i)?)?;
                        pose[b].rotation = (tqa(rotation_mean(r_info, i)) * tqa(delta)).normalize();
                    }
                }
                transforms.extend(pose);
            }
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
    let transforms: Vec<Transform> = transforms.into_iter().map(to_y_up).collect();
    Ok(Animation {
        duration,
        frame_duration: 1.0 / fps,
        track_count: n,
        tracks: Tracks::Interleaved { frames, transforms },
        track_to_bone: Vec::new(),
        additive: false,
        root_motion,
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
    #[test]
    fn ids() {
        assert_eq!(
            super::clip_id(r"\a00_16_0015_DmgKnockBackLight_2a39c2ff.nsa")
                .unwrap()
                .0,
            160015
        );
        assert_eq!(
            super::clip_id("a00_00_0000_Idle_untitled_d40e5525.nsa")
                .unwrap()
                .0,
            0
        );
        assert_eq!(
            super::clip_id(r"\a65_10_1010_Attack_10_1_1_unt_723832d6.nsa")
                .unwrap()
                .0,
            65101010
        );
    }
}
