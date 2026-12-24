//! Compressed clips (`.nsa`): channels that hold still, channels sampled
//! every frame, and root motion.
use crate::{
    DynRotTables, DynTransTables, Factor, Network, R, apply_dyn_rot, apply_dyn_rot_scalar,
    apply_dyn_trans, apply_dyn_trans_scalar, factor, indices_in, packed, rotation, to_y_up_quat,
    to_y_up_vec3, tqa, translation,
};
use anyhow::{Result, ensure};
use glam::{Vec3, Vec4};
use veyveytool_arena::{Arena, ArenaVec, scratch_parser};
use veyveytool_havok::{Animation, RootMotion, Tracks, Transform};

const TRANSLATION_BYTES: usize = 4;
/// Of all frames of a clip together: 20 minutes of a rig of 200 bones.
const MAX_TRANSFORMS: usize = 1 << 23;
const ROTATION_BYTES: usize = 6;
/// Per animated channel: a mean and a factor index for each axis.
const INFO_BYTES: usize = 6;

/// Decode an `.nsa` clip against a network's rig into per-frame local
/// transforms for every rig bone (unanimated bones keep the bind pose).
pub fn animation(data: &[u8], net: &Network) -> Result<Animation> {
    scratch_parser(|arena| {
        let r = R { d: data };
        let duration = r.f32(0x28)?;
        let fps = r.f32(0x2C)?.max(1.0);
        let clip = Clip::read(r, net, arena)?;
        let pose = clip.still_pose()?;
        let (frames, transforms) = match clip.sampled_frames(&pose)? {
            Some(sampled) => sampled,
            None => (1, pose.to_vec()),
        };
        Ok(Animation {
            duration,
            frame_duration: 1.0 / fps,
            track_count: net.skeleton.bones.len(),
            tracks: Tracks::Interleaved { frames, transforms },
            track_to_bone: Vec::new(),
            additive: false,
            root_motion: root_motion(&clip.r, duration)?,
        })
    })
}

struct Clip<'d, 'n, 'a> {
    r: R<'d>,
    net: &'n Network,
    arena: &'a Arena,
    static_t: ArenaVec<'a, u16>,
    static_r: ArenaVec<'a, u16>,
    dynamic_t: ArenaVec<'a, u16>,
    dynamic_r: ArenaVec<'a, u16>,
    t_factors: ArenaVec<'a, Factor>,
    r_factors: ArenaVec<'a, Factor>,
}

impl<'d, 'n, 'a> Clip<'d, 'n, 'a> {
    fn read(r: R<'d>, net: &'n Network, arena: &'a Arena) -> Result<Self> {
        let factors = |count: usize, base: usize| -> Result<ArenaVec<'a, Factor>> {
            let base = r.offset(base)?;
            let count = r.count(count, base, 24)?;
            let mut out = arena.vec_with_capacity(count);
            for i in 0..count {
                out.push(factor(&r, base + i * 24)?);
            }
            Ok(out)
        };
        Ok(Self {
            static_t: indices_in(&r, r.offset(0x40)?, arena)?,
            static_r: indices_in(&r, r.offset(0x48)?, arena)?,
            dynamic_t: indices_in(&r, r.offset(r.offset(0x50)?)?, arena)?,
            dynamic_r: indices_in(&r, r.offset(r.offset(0x58)?)?, arena)?,
            t_factors: factors(0x78, 0x80)?,
            r_factors: factors(0x7C, 0x88)?,
            r,
            net,
            arena,
        })
    }

    fn bone_of(&self, channel: u16) -> Option<usize> {
        let channels = &self.net.channels;
        let b = match channels.get(channel as usize) {
            Some(b) => *b as usize,
            None if channels.is_empty() => channel as usize,
            None => return None,
        };
        (b < self.net.skeleton.bones.len()).then_some(b)
    }

    /// The bind pose with the channels that hold one value, already Y-up.
    fn still_pose(&self) -> Result<ArenaVec<'a, Transform>> {
        let r = &self.r;
        let bones = &self.net.skeleton.bones;
        let mut pose = self.arena.vec_with_capacity::<Transform>(bones.len());
        for b in bones {
            pose.push(b.reference);
        }
        let seg = r.offset(0x90)?;
        if seg == 0 {
            return Ok(pose);
        }
        let tn = r.i32(seg)?.max(0) as usize;
        let rn = r.i32(seg + 4)?.max(0) as usize;
        let tf = factor(r, seg + 8)?;
        let rf = factor(r, seg + 32)?;
        let t_at = r.follow(seg, seg + 56)?;
        let r_at = r.follow(seg, seg + 64)?;
        for (i, &channel) in self.static_t.iter().take(tn).enumerate() {
            if let Some(b) = self.bone_of(channel) {
                pose[b].translation = to_y_up_vec3(translation(r, t_at + i * 6, tf)?);
            }
        }
        for (i, &channel) in self.static_r.iter().take(rn).enumerate() {
            if let Some(b) = self.bone_of(channel) {
                pose[b].rotation = to_y_up_quat(rotation(r, r_at + i * 6, rf)?);
            }
        }
        Ok(pose)
    }

    /// `pose` with the animated channels of each frame, and the frame count.
    fn sampled_frames(&self, pose: &[Transform]) -> Result<Option<(usize, Vec<Transform>)>> {
        let r = &self.r;
        let seg = r.offset(0x08)?;
        if seg == 0 {
            return Ok(None);
        }
        let samples = r.i32(seg)?.max(0) as usize;
        let tn = r.i32(seg + 4)?.max(0) as usize;
        let rn = r.i32(seg + 8)?.max(0) as usize;
        let t_frames = r.follow(seg, seg + 16)?;
        let t_info = r.follow(seg, seg + 24)?;
        let r_frames = r.follow(seg, seg + 32)?;
        let r_info = r.follow(seg, seg + 40)?;
        let means = factor(r, 0x60)?;
        // Without channels that move, every frame is the still pose.
        if samples == 0 || tn + rn == 0 {
            return Ok(None);
        }
        // Built once, outside the frame loop.
        let t_tables = self.translation_tables(tn, t_info, means);
        let r_tables = self.rotation_tables(rn, r_info);

        let t_stride = tn * TRANSLATION_BYTES;
        let r_stride = (rn * ROTATION_BYTES).next_multiple_of(4);
        let t_row = t_tables.bone.len() * TRANSLATION_BYTES;
        let r_row = r_tables.bone.len() * ROTATION_BYTES;
        let bones = pose.len();
        // The last row may be cut off.
        ensure!(
            samples as u128 * t_stride.max(r_stride) as u128
                <= r.d.len() as u128 + t_stride.max(r_stride) as u128,
            "{samples} frames don't fit"
        );
        let transforms = samples.saturating_mul(bones);
        ensure!(
            transforms <= MAX_TRANSFORMS,
            "{samples} frames of {bones} bones"
        );
        let mut out = vec![Transform::IDENTITY; transforms];
        for f in 0..samples {
            let frame = &mut out[f * bones..(f + 1) * bones];
            frame.copy_from_slice(pose);
            if t_row > 0 {
                let start = t_frames + f * t_stride;
                if let Some(row) = r.d.get(start..start + t_row) {
                    apply_dyn_trans(row, &t_tables, frame);
                } else {
                    let row = self.short_row(start, t_tables.bone, TRANSLATION_BYTES)?;
                    apply_dyn_trans_scalar(row, &t_tables, 0, frame);
                }
            }
            if r_row > 0 {
                let start = r_frames + f * r_stride;
                if let Some(row) = r.d.get(start..start + r_row) {
                    apply_dyn_rot(row, &r_tables, frame);
                } else {
                    let row = self.short_row(start, r_tables.bone, ROTATION_BYTES)?;
                    apply_dyn_rot_scalar(row, &r_tables, 0, frame);
                }
            }
        }
        Ok(Some((samples, out)))
    }

    /// A row the file ends in, zero-filled: fine as long as only channels
    /// the rig has no bone for are missing.
    fn short_row(&self, start: usize, bones: &[u32], sample: usize) -> Result<&'a [u8]> {
        let found = self.r.d.get(start..).unwrap_or_default();
        let needed = bones
            .iter()
            .rposition(|b| *b != u32::MAX)
            .map_or(0, |last| (last + 1) * sample);
        ensure!(found.len() >= needed, "truncated");
        let row = self.arena.alloc_slice_zeroed::<u8>(bones.len() * sample);
        row[..needed].copy_from_slice(&found[..needed]);
        Ok(row)
    }

    fn translation_tables(&self, count: usize, info: usize, means: Factor) -> DynTransTables<'a> {
        let info = ChannelInfo {
            data: self.r.d,
            at: info,
            factors: &self.t_factors,
        };
        let len = count.min(self.dynamic_t.len());
        let bone = self.arena.alloc_slice_fill(u32::MAX, len);
        let mut min = Axes::zeroed(self.arena, len);
        let mut extent = Axes::zeroed(self.arena, len);
        for (i, &channel) in self.dynamic_t[..len].iter().enumerate() {
            if let Some(b) = self.bone_of(channel) {
                bone[i] = b as u32;
                let f = info.factor(i);
                min.set(i, f.min + (info.mean(i, 0) * means.extent + means.min));
                extent.set(i, f.extent);
            }
        }
        DynTransTables {
            bone,
            eff_min_x: min.x,
            eff_min_y: min.y,
            eff_min_z: min.z,
            ext_x: extent.x,
            ext_y: extent.y,
            ext_z: extent.z,
        }
    }

    fn rotation_tables(&self, count: usize, info: usize) -> DynRotTables<'a> {
        let info = ChannelInfo {
            data: self.r.d,
            at: info,
            factors: &self.r_factors,
        };
        let len = count.min(self.dynamic_r.len());
        let bone = self.arena.alloc_slice_fill(u32::MAX, len);
        let mut min = Axes::zeroed(self.arena, len);
        let mut extent = Axes::zeroed(self.arena, len);
        let mut mean = Axes::zeroed(self.arena, len);
        let mean_w = self.arena.alloc_slice_fill(1.0f32, len);
        for (i, &channel) in self.dynamic_r[..len].iter().enumerate() {
            if let Some(b) = self.bone_of(channel) {
                bone[i] = b as u32;
                let f = info.factor(i);
                min.set(i, f.min);
                extent.set(i, f.extent);
                let q = tqa(info.mean(i, 128) * (2.0 / 255.0) - Vec3::ONE);
                mean.set(i, Vec3::new(q.x, q.y, q.z));
                mean_w[i] = q.w;
            }
        }
        DynRotTables {
            bone,
            min_x: min.x,
            min_y: min.y,
            min_z: min.z,
            ext_x: extent.x,
            ext_y: extent.y,
            ext_z: extent.z,
            mq_x: mean.x,
            mq_y: mean.y,
            mq_z: mean.z,
            mq_w: mean_w,
        }
    }
}

/// How each animated channel is scaled: per axis an 8-bit mean, then the
/// index of the factor set for the per-frame delta.
struct ChannelInfo<'d> {
    data: &'d [u8],
    at: usize,
    factors: &'d [Factor],
}

impl ChannelInfo<'_> {
    fn mean(&self, channel: usize, missing: u8) -> Vec3 {
        let at = self.at + channel * INFO_BYTES;
        let byte = |k: usize| self.data.get(at + k).copied().unwrap_or(missing) as f32;
        Vec3::new(byte(0), byte(1), byte(2))
    }

    fn factor(&self, channel: usize) -> Factor {
        let axis = |k: usize| {
            let at = self.at + channel * INFO_BYTES + 3 + k;
            let index = self.data.get(at).copied().unwrap_or(0) as usize;
            self.factors.get(index).copied().unwrap_or(Factor {
                min: Vec3::ZERO,
                extent: Vec3::ONE,
            })
        };
        let (a, b, c) = (axis(0), axis(1), axis(2));
        Factor {
            min: Vec3::new(a.min.x, b.min.y, c.min.z),
            extent: Vec3::new(a.extent.x, b.extent.y, c.extent.z),
        }
    }
}

/// One vector per channel, an array per axis for the SIMD loops.
struct Axes<'a> {
    x: &'a mut [f32],
    y: &'a mut [f32],
    z: &'a mut [f32],
}

impl<'a> Axes<'a> {
    fn zeroed(arena: &'a Arena, len: usize) -> Self {
        Self {
            x: arena.alloc_slice_zeroed(len),
            y: arena.alloc_slice_zeroed(len),
            z: arena.alloc_slice_zeroed(len),
        }
    }

    fn set(&mut self, i: usize, v: Vec3) {
        self.x[i] = v.x;
        self.y[i] = v.y;
        self.z[i] = v.z;
    }
}

/// Translation and yaw per sample.
fn root_motion(r: &R, duration: f32) -> Result<Option<RootMotion>> {
    let seg = r.offset(0xB8)?;
    if seg == 0 {
        return Ok(None);
    }
    let samples = r.i32(seg + 0x24)?.max(0) as usize;
    let f = factor(r, seg + 0x28)?;
    // At the segment itself when there is none.
    let t_at = r.follow(seg, seg + 0x58)?;
    let q_at = r.follow(seg, seg + 0x60)?;
    let samples = samples.min(10_000);
    let mut out = Vec::with_capacity(samples);
    for i in 0..samples {
        let t = if t_at > seg {
            packed(r.u32(t_at + i * 4)?, f)
        } else {
            Vec3::ZERO
        };
        let yaw = if q_at > seg {
            let q = rotation(r, q_at + i * 6, f)?;
            q.to_euler(glam::EulerRot::ZXY).0
        } else {
            0.0
        };
        // Z-up root motion -> Y-up (the reflection also flips the yaw).
        out.push(Vec4::new(t.x, t.z, t.y, -yaw));
    }
    Ok((!out.is_empty()).then_some(RootMotion {
        duration,
        samples: out,
    }))
}

#[cfg(test)]
mod tests;
