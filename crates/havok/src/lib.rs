//! Havok skeletons and animations from FromSoftware `.hkx` files.
//!
//! - Tagfiles (`TAG0`): Dark Souls Remastered (2015) and Elden Ring (2018, types
//!   in a separate `.compendium`).
//! - Packfiles: Dark Souls PTDE (32-bit) and Dark Souls III (64-bit).
//!
//! Animations are spline-compressed or interleaved tracks bound to skeleton
//! bones, plus optional root motion (`hkaDefaultAnimatedReferenceFrame`).
#![allow(clippy::needless_range_loop, clippy::chunks_exact_to_as_chunks)]
pub mod packfile;
mod spline;
pub mod tagfile;

use anyhow::{Context, Result, bail};
pub use glam::{Mat4, Quat, Vec3, Vec4};
use packfile::Packfile;
pub use spline::SplineAnimation;
use tagfile::{Obj, Tagfile};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Transform {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }

    fn from_floats(f: &[f32]) -> Self {
        let q = Quat::from_xyzw(f[4], f[5], f[6], f[7]);
        Self {
            translation: Vec3::new(f[0], f[1], f[2]),
            rotation: if q.length_squared() > 1e-8 {
                q.normalize()
            } else {
                Quat::IDENTITY
            },
            scale: Vec3::new(f[8], f[9], f[10]),
        }
    }

    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let mut b = other.rotation;
        if self.rotation.dot(b) < 0.0 {
            b = -b;
        }
        Self {
            translation: self.translation.lerp(other.translation, t),
            rotation: self.rotation.lerp(b, t).normalize(),
            scale: self.scale.lerp(other.scale, t),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Bone {
    pub name: String,
    pub parent: i32,
    pub reference: Transform,
}

#[derive(Clone, Debug, Default)]
pub struct Skeleton {
    pub name: String,
    pub bones: Vec<Bone>,
}

#[derive(Clone, Debug)]
pub enum Tracks {
    Spline(SplineAnimation),
    /// Frame-major transforms: `frames × tracks`.
    Interleaved {
        frames: usize,
        transforms: Vec<Transform>,
    },
}

/// Root motion samples: xyz translation and yaw (radians) per frame.
#[derive(Clone, Debug)]
pub struct RootMotion {
    pub duration: f32,
    pub samples: Vec<Vec4>,
}

impl RootMotion {
    pub fn at(&self, time: f32) -> Vec4 {
        match self.samples.len() {
            0 => Vec4::ZERO,
            1 => self.samples[0],
            n => {
                let f = (time / self.duration.max(1e-6)).clamp(0.0, 1.0) * (n - 1) as f32;
                let i = (f as usize).min(n - 2);
                self.samples[i].lerp(self.samples[i + 1], f - i as f32)
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Animation {
    pub duration: f32,
    pub frame_duration: f32,
    pub track_count: usize,
    pub tracks: Tracks,
    /// Track -> skeleton bone (empty = identity).
    pub track_to_bone: Vec<i16>,
    pub additive: bool,
    pub root_motion: Option<RootMotion>,
}

impl Animation {
    pub fn frame_count(&self) -> usize {
        match &self.tracks {
            Tracks::Spline(s) => s.frames,
            Tracks::Interleaved { frames, .. } => *frames,
        }
    }

    fn bone_of(&self, track: usize) -> Option<usize> {
        if self.track_to_bone.is_empty() {
            Some(track)
        } else {
            usize::try_from(*self.track_to_bone.get(track)?).ok()
        }
    }

    /// Local bone transforms of `skeleton` at `time` seconds; bones without a
    /// track keep their reference pose.
    pub fn pose(&self, skeleton: &Skeleton, time: f32) -> Vec<Transform> {
        let mut pose: Vec<Transform> = skeleton.bones.iter().map(|b| b.reference).collect();
        let frame_time = if self.frame_duration > 0.0 {
            self.frame_duration
        } else {
            self.duration / self.frame_count().saturating_sub(1).max(1) as f32
        };
        let frame = time.max(0.0) / frame_time.max(1e-6);
        let reference = |track: usize| {
            self.bone_of(track)
                .and_then(|b| skeleton.bones.get(b))
                .map(|b| b.reference)
                .unwrap_or(Transform::IDENTITY)
        };
        let tracks = match &self.tracks {
            Tracks::Spline(s) => s.sample(frame, &reference),
            Tracks::Interleaved { frames, transforms } => {
                let n = self.track_count.max(1);
                let last = frames.saturating_sub(1);
                let f = frame.min(last as f32);
                let a = (f as usize).min(last);
                let b = (a + 1).min(last);
                let t = f - a as f32;
                (0..n)
                    .map(|i| {
                        let ta = transforms
                            .get(a * n + i)
                            .copied()
                            .unwrap_or(Transform::IDENTITY);
                        let tb = transforms.get(b * n + i).copied().unwrap_or(ta);
                        ta.lerp(&tb, t)
                    })
                    .collect()
            }
        };
        for (track, t) in tracks.into_iter().enumerate() {
            if let Some(slot) = self.bone_of(track).and_then(|b| pose.get_mut(b)) {
                *slot = if self.additive {
                    Transform {
                        translation: slot.translation + t.translation,
                        rotation: (slot.rotation * t.rotation).normalize(),
                        scale: slot.scale * t.scale,
                    }
                } else {
                    t
                };
            }
        }
        pose
    }
}

impl Skeleton {
    /// Model-space matrices of a local pose.
    /// World transforms for a local pose. Parents may come after their children.
    /// A bone whose parent is itself or outside the skeleton is a root, and so is
    /// every bone on a parent loop; bones hanging off a loop chain to it normally.
    pub fn world(&self, pose: &[Transform]) -> Vec<Mat4> {
        let n = self.bones.len();
        let local = |i: usize| pose.get(i).unwrap_or(&self.bones[i].reference).matrix();
        let parent = |i: usize| {
            usize::try_from(self.bones[i].parent)
                .ok()
                .filter(|p| *p < n && *p != i)
        };
        // Fast path: every parent precedes its child (the usual Havok order).
        if (0..n).all(|i| parent(i).is_none_or(|p| p < i)) {
            let mut out: Vec<Mat4> = Vec::with_capacity(n);
            for i in 0..n {
                let m = match parent(i) {
                    Some(p) => out[p] * local(i),
                    None => local(i),
                };
                out.push(m);
            }
            return out;
        }
        let mut out: Vec<Option<Mat4>> = vec![None; n];
        let mut chain = Vec::new();
        // Position of each bone in the current walk (usize::MAX when not on it),
        // so loop detection stays linear.
        let mut on_chain = vec![usize::MAX; n];
        for start in 0..n {
            // Walk up to a resolved ancestor or a root, then resolve back down.
            let mut at = Some(start);
            while let Some(i) = at {
                if out[i].is_some() {
                    break;
                }
                if on_chain[i] != usize::MAX {
                    for bone in chain.drain(on_chain[i]..) {
                        out[bone] = Some(local(bone));
                        on_chain[bone] = usize::MAX;
                    }
                    break;
                }
                on_chain[i] = chain.len();
                chain.push(i);
                at = parent(i);
            }
            let mut above = at.and_then(|i| out[i]);
            while let Some(i) = chain.pop() {
                on_chain[i] = usize::MAX;
                let m = match above {
                    Some(p) => p * local(i),
                    None => local(i),
                };
                out[i] = Some(m);
                above = Some(m);
            }
        }
        out.into_iter()
            .map(|m| m.unwrap_or(Mat4::IDENTITY))
            .collect()
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|b| b.name == name)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Hkx {
    pub skeleton: Option<Skeleton>,
    pub animation: Option<Animation>,
}

/// Parse an `.hkx`; Elden Ring tagfiles need their `.compendium`.
pub fn parse(data: &[u8], compendium: Option<&[u8]>) -> Result<Hkx> {
    if Tagfile::is(data) {
        from_tagfile(&Tagfile::parse(data, compendium)?)
    } else if Packfile::is(data) {
        from_packfile(&Packfile::parse(data)?)
    } else {
        bail!("not a Havok file")
    }
}

/// Does this tagfile reference a compendium for its types?
pub fn needs_compendium(data: &[u8]) -> bool {
    Tagfile::is(data) && data.windows(4).take(4096).any(|w| w == b"TCRF")
}

fn from_tagfile(t: &Tagfile) -> Result<Hkx> {
    let mut out = Hkx::default();
    if let Some(s) = t.objects("hkaSkeleton").first() {
        let parents: Vec<i16> = t
            .array(*s, "parentIndices")
            .map(|item| {
                (0..item.count)
                    .filter_map(|i| t.i16_at(item.pos + i * 2))
                    .collect()
            })
            .unwrap_or_default();
        let poses: Vec<Transform> = t
            .array(*s, "referencePose")
            .map(|item| {
                (0..item.count)
                    .filter_map(|i| t.floats_at(item.pos + i * 48, 12))
                    .map(|f| Transform::from_floats(&f))
                    .collect()
            })
            .unwrap_or_default();
        let bones = t
            .array(*s, "bones")
            .map(|item| t.elements(item))
            .unwrap_or_default();
        out.skeleton = Some(Skeleton {
            name: t.string(*s, "name").unwrap_or_default(),
            bones: bones
                .iter()
                .enumerate()
                .map(|(i, b)| Bone {
                    name: t.string(*b, "name").unwrap_or_default(),
                    parent: parents.get(i).copied().unwrap_or(-1) as i32,
                    reference: poses.get(i).copied().unwrap_or(Transform::IDENTITY),
                })
                .collect(),
        });
    }
    let binding = t.objects("hkaAnimationBinding").first().copied();
    let anim = binding
        .and_then(|b| t.ptr(b, "animation"))
        .or_else(|| t.objects("hkaAnimation").first().copied());
    if let Some(a) = anim {
        let ty = t.ty(a.ty).name.clone();
        let tracks_n = t.u32(a, "numberOfTransformTracks").unwrap_or(0) as usize;
        let duration = t.f32(a, "duration").unwrap_or(0.0);
        let u32s = |o: Obj, name: &str| -> Vec<u32> {
            t.array(o, name)
                .map(|item| {
                    (0..item.count)
                        .filter_map(|i| t.u32_at(item.pos + i * 4))
                        .collect()
                })
                .unwrap_or_default()
        };
        let (tracks, frame_duration) = if t.is_a(a.ty, "hkaSplineCompressedAnimation") {
            let data = t.array(a, "data").context("spline data")?;
            let bytes = t_bytes(t, data.pos, data.count)?;
            let frames = t.u32(a, "numFrames").unwrap_or(0) as usize;
            let spline = SplineAnimation::parse(
                bytes,
                tracks_n,
                t.u32(a, "numBlocks").unwrap_or(1) as usize,
                &u32s(a, "blockOffsets"),
                frames,
                t.u32(a, "maxFramesPerBlock").unwrap_or(256) as usize,
            )?;
            (
                Tracks::Spline(spline),
                t.f32(a, "frameDuration").unwrap_or(0.0),
            )
        } else if t.is_a(a.ty, "hkaInterleavedUncompressedAnimation") {
            let item = t.array(a, "transforms").context("transforms")?;
            let transforms: Vec<Transform> = (0..item.count)
                .filter_map(|i| t.floats_at(item.pos + i * 48, 12))
                .map(|f| Transform::from_floats(&f))
                .collect();
            let frames = transforms.len() / tracks_n.max(1);
            (Tracks::Interleaved { frames, transforms }, 0.0)
        } else {
            bail!("unsupported animation type {ty}");
        };
        let track_to_bone = binding
            .and_then(|b| t.array(b, "transformTrackToBoneIndices"))
            .map(|item| {
                (0..item.count)
                    .filter_map(|i| t.i16_at(item.pos + i * 2))
                    .collect()
            })
            .unwrap_or_default();
        let additive = binding.and_then(|b| t.u32(b, "blendHint")).unwrap_or(0) & 0xFF != 0;
        let root_motion = t.ptr(a, "extractedMotion").and_then(|m| {
            let item = t.array(m, "referenceFrameSamples")?;
            Some(RootMotion {
                duration: t.f32(m, "duration").unwrap_or(duration),
                samples: (0..item.count)
                    .filter_map(|i| t.floats_at(item.pos + i * 16, 4))
                    .map(|f| Vec4::new(f[0], f[1], f[2], f[3]))
                    .collect(),
            })
        });
        out.animation = Some(Animation {
            duration,
            frame_duration,
            track_count: tracks_n,
            tracks,
            track_to_bone,
            additive,
            root_motion,
        });
    }
    Ok(out)
}

fn t_bytes<'a>(t: &Tagfile<'a>, pos: usize, n: usize) -> Result<&'a [u8]> {
    t.bytes(pos, n).context("array out of range")
}

fn from_packfile(p: &Packfile) -> Result<Hkx> {
    let mut out = Hkx::default();
    let ptr = p.pointer;
    let arr = p.array_len();
    let base = ptr * 2; // vtable + reference count
    if let Some(s) = p.find("hkaSkeleton") {
        let name = p.cstring(s + base).unwrap_or_default();
        let parents_at = s + base + ptr;
        let bones_at = parents_at + arr;
        let pose_at = bones_at + arr;
        let (pa, pn) = p.array(parents_at).unwrap_or((0, 0));
        let (ba, bn) = p.array(bones_at).unwrap_or((0, 0));
        let (ta, tn) = p.array(pose_at).unwrap_or((0, 0));
        let bone_size = if ptr == 8 { 16 } else { 8 };
        out.skeleton = Some(Skeleton {
            name,
            bones: (0..bn)
                .map(|i| Bone {
                    name: p.cstring(ba + i * bone_size).unwrap_or_default(),
                    parent: if i < pn {
                        p.i16(pa + i * 2).unwrap_or(-1) as i32
                    } else {
                        -1
                    },
                    reference: if i < tn {
                        p.floats(ta + i * 48, 12)
                            .map(|f| Transform::from_floats(&f))
                            .unwrap_or(Transform::IDENTITY)
                    } else {
                        Transform::IDENTITY
                    },
                })
                .collect(),
        });
    }
    let binding = p.find("hkaAnimationBinding");
    let (anim, class) = [
        "hkaSplineCompressedAnimation",
        "hkaInterleavedUncompressedAnimation",
    ]
    .iter()
    .find_map(|c| p.find(c).map(|a| (a, *c)))
    .map(|(a, c)| (Some(a), c))
    .unwrap_or((None, ""));
    if let Some(a) = anim {
        let duration = p.f32(a + base + 4).unwrap_or(0.0);
        let tracks_n = p.u32(a + base + 8).unwrap_or(0) as usize;
        let motion_at = a + base + 16;
        let after = motion_at + ptr + arr; // extractedMotion, annotationTracks
        let (tracks, frame_duration) = if class == "hkaSplineCompressedAnimation" {
            let frames = p.u32(after).unwrap_or(0) as usize;
            let blocks = p.u32(after + 4).unwrap_or(1) as usize;
            let per_block = p.u32(after + 8).unwrap_or(256) as usize;
            let frame_duration = p.f32(after + 24).unwrap_or(0.0);
            let arrays = after + if ptr == 8 { 32 } else { 28 };
            let (bo, bon) = p.array(arrays).unwrap_or((0, 0));
            let offsets: Vec<u32> = (0..bon).filter_map(|i| p.u32(bo + i * 4)).collect();
            let (da, dn) = p.array(arrays + arr * 4).context("spline data")?;
            let bytes = p.bytes(da, dn).context("spline data")?;
            let s = SplineAnimation::parse(bytes, tracks_n, blocks, &offsets, frames, per_block)?;
            (Tracks::Spline(s), frame_duration)
        } else {
            let (ta, tn) = p.array(after).unwrap_or((0, 0));
            let transforms: Vec<Transform> = (0..tn)
                .filter_map(|i| p.floats(ta + i * 48, 12))
                .map(|f| Transform::from_floats(&f))
                .collect();
            let frames = transforms.len() / tracks_n.max(1);
            (Tracks::Interleaved { frames, transforms }, 0.0)
        };
        let (track_to_bone, additive) = match binding {
            Some(b) => {
                let at = b + base + ptr * 2;
                let (ia, n) = p.array(at).unwrap_or((0, 0));
                let map = (0..n).filter_map(|i| p.i16(ia + i * 2)).collect();
                let hint_at = if ptr == 8 { at + arr * 3 } else { at + arr * 2 };
                (map, p.u32(hint_at).unwrap_or(0) & 0xFF != 0)
            }
            None => (Vec::new(), false),
        };
        let root_motion = p.object_ptr(motion_at).and_then(|m| {
            let up = m + ptr * 4;
            let duration = p.f32(up + 32).unwrap_or(duration);
            let samples_at = up + if ptr == 8 { 40 } else { 36 };
            let (sa, sn) = p.array(samples_at)?;
            Some(RootMotion {
                duration,
                samples: (0..sn)
                    .filter_map(|i| p.floats(sa + i * 16, 4))
                    .map(|f| Vec4::new(f[0], f[1], f[2], f[3]))
                    .collect(),
            })
        });
        out.animation = Some(Animation {
            duration,
            frame_duration,
            track_count: tracks_n,
            tracks,
            track_to_bone,
            additive,
            root_motion,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bone(parent: i32, x: f32) -> Bone {
        Bone {
            name: String::new(),
            parent,
            reference: Transform {
                translation: Vec3::new(x, 0.0, 0.0),
                // A quarter turn about Z, so a wrong multiplication order moves points.
                rotation: Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
                scale: Vec3::ONE,
            },
        }
    }

    fn skeleton(bones: Vec<Bone>) -> Skeleton {
        Skeleton {
            name: String::new(),
            bones,
        }
    }

    fn close(a: &[Mat4], b: &[Mat4]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.abs_diff_eq(*b, 1e-4))
    }

    #[test]
    fn children_listed_before_parents_match_the_parent_first_order() {
        // Same hierarchy twice: root R, middle M (child of R), leaf L (child of M).
        let parent_first = skeleton(vec![bone(-1, 10.0), bone(0, 100.0), bone(1, 1.0)]);
        let child_first = skeleton(vec![bone(2, 1.0), bone(-1, 10.0), bone(1, 100.0)]);
        let a = parent_first.world(&[]);
        let b = child_first.world(&[]);
        assert!(close(&[b[1], b[2], b[0]], &a));
        let r = parent_first.bones[0].reference.matrix();
        let m = parent_first.bones[1].reference.matrix();
        let l = parent_first.bones[2].reference.matrix();
        assert!(close(&a, &[r, r * m, r * m * l]));
    }

    #[test]
    fn loop_members_are_roots_and_their_children_chain() {
        // 0 <-> 1 loop, 2 hangs off 1, 3 has an out-of-range parent.
        let s = skeleton(vec![bone(1, 1.0), bone(0, 2.0), bone(1, 4.0), bone(9, 8.0)]);
        let world = s.world(&[]);
        let local = |i: usize| s.bones[i].reference.matrix();
        assert!(close(
            &world,
            &[local(0), local(1), local(1) * local(2), local(3)]
        ));
    }
}
