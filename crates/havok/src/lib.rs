//! Havok skeletons and animations from FromSoftware `.hkx` files.
//!
//! - Tagfiles (`TAG0`): Dark Souls Remastered (2015) and Elden Ring (2018, types
//!   in a separate `.compendium`).
//! - Packfiles: Dark Souls PTDE (32-bit) and Dark Souls III (64-bit).
//!
//! Animations are spline-compressed or interleaved tracks bound to skeleton
//! bones, plus optional root motion (`hkaDefaultAnimatedReferenceFrame`).
#![allow(clippy::needless_range_loop, clippy::chunks_exact_to_as_chunks)]
mod look;
mod packfile;
mod ragdoll;
mod spline;
mod tagfile;

use anyhow::{Context, Result, bail};
pub use glam::{Mat4, Quat, Vec3, Vec4};
pub use look::{LookAt, LookChain, look_ats};
use packfile::Packfile;
pub use ragdoll::{Limb, ragdoll};
pub use spline::SplineAnimation;
pub use tagfile::Compendium;
use tagfile::{Obj, Tagfile};
use veyveytool_arena::{scratch_frame, scratch_small};
use veyveytool_formats::budget::Budget;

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

    #[inline]
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }

    #[inline]
    pub(crate) fn from_bytes_le(b: &[u8; 48]) -> Self {
        let f = |i: usize| {
            let off = i * 4;
            f32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
        };
        let q = Quat::from_xyzw(f(4), f(5), f(6), f(7));
        Self {
            translation: Vec3::new(f(0), f(1), f(2)),
            rotation: if q.length_squared() > 1e-8 {
                q.normalize()
            } else {
                Quat::IDENTITY
            },
            scale: Vec3::new(f(8), f(9), f(10)),
        }
    }

    #[inline]
    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let b = if self.rotation.dot(other.rotation) < 0.0 {
            -other.rotation
        } else {
            other.rotation
        };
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

    #[inline]
    fn bone_of(&self, track: usize) -> Option<usize> {
        if self.track_to_bone.is_empty() {
            Some(track)
        } else {
            usize::try_from(*self.track_to_bone.get(track)?).ok()
        }
    }

    /// Writes local bone transforms of `skeleton` at `time` seconds into `out`
    /// without allocating. Bones without a track keep their reference pose.
    pub fn pose_into(&self, skeleton: &Skeleton, time: f32, out: &mut [Transform]) {
        let count = skeleton.bones.len().min(out.len());
        let out = &mut out[..count];
        for (dst, bone) in out.iter_mut().zip(&skeleton.bones) {
            *dst = bone.reference;
        }
        self.pose_into_initialized(skeleton, time, out);
    }

    #[inline]
    fn pose_into_initialized(&self, skeleton: &Skeleton, time: f32, out: &mut [Transform]) {
        let frame_time = if self.frame_duration > 0.0 {
            self.frame_duration
        } else {
            self.duration / self.frame_count().saturating_sub(1).max(1) as f32
        };
        let frame = time.max(0.0) / frame_time.max(1e-6);
        match &self.tracks {
            Tracks::Spline(s) => {
                s.sample_into_impl(
                    frame,
                    out,
                    &self.track_to_bone,
                    &skeleton.bones,
                    self.additive,
                );
            }
            Tracks::Interleaved { frames, transforms } => {
                let n = self.track_count.max(1);
                let last = frames.saturating_sub(1);
                let f = frame.min(last as f32);
                let a = (f as usize).min(last);
                let b = (a + 1).min(last);
                let t = f - a as f32;
                let row_a = a * n;
                let row_b = b * n;
                let additive = self.additive;
                // The count comes from the file; only these can have a bone.
                let mapped = if self.track_to_bone.is_empty() {
                    out.len()
                } else {
                    self.track_to_bone.len()
                };
                for track in 0..n.min(mapped) {
                    let Some(bone) = self.bone_of(track) else {
                        continue;
                    };
                    let Some(slot) = out.get_mut(bone) else {
                        continue;
                    };
                    let Some(&ta) = transforms.get(row_a + track) else {
                        continue;
                    };
                    let tb = transforms.get(row_b + track).copied().unwrap_or(ta);
                    let sampled = if a == b || t == 0.0 {
                        ta
                    } else {
                        ta.lerp(&tb, t)
                    };
                    *slot = if additive {
                        Transform {
                            translation: slot.translation + sampled.translation,
                            rotation: (slot.rotation * sampled.rotation).normalize(),
                            scale: slot.scale * sampled.scale,
                        }
                    } else {
                        sampled
                    };
                }
            }
        }
    }

    /// Local bone transforms of `skeleton` at `time` seconds; bones without a
    /// track keep their reference pose.
    pub fn pose(&self, skeleton: &Skeleton, time: f32) -> Vec<Transform> {
        let mut out: Vec<Transform> = skeleton.bones.iter().map(|b| b.reference).collect();
        self.pose_into_initialized(skeleton, time, &mut out);
        out
    }
}

impl Skeleton {
    /// Model-space matrices of a local pose written directly into `out` (zero
    /// global allocations). Parents may come after their children. A bone whose
    /// parent is itself or outside the skeleton is a root, and so is every bone
    /// on a parent loop; bones hanging off a loop chain to it normally.
    pub fn world_into(&self, pose: &[Transform], out: &mut [Mat4]) {
        let n = self.bones.len().min(out.len());
        let out = &mut out[..n];
        let local = |i: usize| pose.get(i).unwrap_or(&self.bones[i].reference).matrix();
        let parent = |i: usize| {
            usize::try_from(self.bones[i].parent)
                .ok()
                .filter(|p| *p < n && *p != i)
        };
        // Fast path: every parent precedes its child (the usual Havok order).
        if (0..n).all(|i| parent(i).is_none_or(|p| p < i)) {
            for i in 0..n {
                out[i] = match parent(i) {
                    Some(p) => out[p] * local(i),
                    None => local(i),
                };
            }
            return;
        }
        scratch_frame(|arena| {
            let resolved = arena.alloc_slice_zeroed::<u8>(n);
            let mut chain = arena.vec_with_capacity::<usize>(n.min(64));
            let on_chain = arena.alloc_slice_fill(usize::MAX, n);
            for start in 0..n {
                if resolved[start] != 0 {
                    continue;
                }
                let mut at = Some(start);
                while let Some(i) = at {
                    if resolved[i] != 0 {
                        break;
                    }
                    if on_chain[i] != usize::MAX {
                        for bone in chain.drain(on_chain[i]..) {
                            out[bone] = local(bone);
                            resolved[bone] = 1;
                            on_chain[bone] = usize::MAX;
                        }
                        break;
                    }
                    on_chain[i] = chain.len();
                    chain.push(i);
                    at = parent(i);
                }
                let mut above = at.filter(|&i| resolved[i] != 0).map(|i| out[i]);
                while let Some(i) = chain.pop() {
                    on_chain[i] = usize::MAX;
                    let m = match above {
                        Some(p) => p * local(i),
                        None => local(i),
                    };
                    out[i] = m;
                    resolved[i] = 1;
                    above = Some(m);
                }
            }
        });
    }

    /// Model-space matrices of a local pose.
    /// World transforms for a local pose. Parents may come after their children.
    /// A bone whose parent is itself or outside the skeleton is a root, and so is
    /// every bone on a parent loop; bones hanging off a loop chain to it normally.
    pub fn world(&self, pose: &[Transform]) -> Vec<Mat4> {
        let n = self.bones.len();
        let parent = |i: usize| {
            usize::try_from(self.bones[i].parent)
                .ok()
                .filter(|p| *p < n && *p != i)
        };
        if (0..n).all(|i| parent(i).is_none_or(|p| p < i)) {
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                let local = pose.get(i).unwrap_or(&self.bones[i].reference).matrix();
                let m = match parent(i) {
                    Some(p) => out[p] * local,
                    None => local,
                };
                out.push(m);
            }
            return out;
        }
        let mut out = vec![Mat4::IDENTITY; n];
        self.world_into(pose, &mut out);
        out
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

/// Parse a `TCM0` compendium once so it can be reused across many `.hkx` files
/// via [`parse_with_compendium`].
pub fn parse_compendium(data: &[u8]) -> Result<Compendium> {
    Compendium::parse(data)
}

/// Parse an `.hkx` borrowing an already-parsed [`Compendium`] (zero type reparsing).
pub fn parse_with_compendium(data: &[u8], compendium: Option<&Compendium>) -> Result<Hkx> {
    if Tagfile::is(data) {
        from_tagfile(&Tagfile::parse_with_compendium(data, compendium)?)
    } else if Packfile::is(data) {
        scratch_small(|arena| from_packfile(&Packfile::parse(data, arena)?, arena))
    } else {
        bail!("not a Havok file")
    }
}

/// Parse an `.hkx`; Elden Ring tagfiles need their `.compendium`.
pub fn parse(data: &[u8], compendium: Option<&[u8]>) -> Result<Hkx> {
    if Tagfile::is(data) {
        from_tagfile(&Tagfile::parse(data, compendium)?)
    } else if Packfile::is(data) {
        scratch_small(|arena| from_packfile(&Packfile::parse(data, arena)?, arena))
    } else {
        bail!("not a Havok file")
    }
}

/// Does this tagfile reference a compendium for its types?
pub fn needs_compendium(data: &[u8]) -> bool {
    Tagfile::is(data) && tagfile::has_tcrf_section(data)
}

/// What the names of all bones may take, as many can share one.
const MAX_NAMES: usize = 16 << 20;

fn from_tagfile(t: &Tagfile) -> Result<Hkx> {
    let mut out = Hkx::default();
    if let Some(s) = t.first_object("hkaSkeleton") {
        let parents = t
            .array(s, "parentIndices")
            .map(|item| t.i16s_at(item.pos, item.count))
            .unwrap_or_default();
        let poses = t
            .array(s, "referencePose")
            .map(|item| t.transforms_at(item.pos, item.count))
            .unwrap_or_default();
        let bones = if let Some(item) = t.array(s, "bones")
            && let Some(bone_ty) = item.ty
        {
            let bone_size = t.size(bone_ty);
            let name_off = t.field_offset(bone_ty, "name").map(|(_, off)| off);
            let names = Budget::new(MAX_NAMES);
            let count = item.count.min(t.room(item.pos, bone_size));
            let mut list = Vec::with_capacity(count);
            for i in 0..count {
                let bone_pos = item.pos + i * bone_size;
                let name = name_off
                    .and_then(|off| t.string_at(bone_pos + off))
                    .unwrap_or_default();
                names.take(name.len())?;
                list.push(Bone {
                    name,
                    parent: parents.get(i).copied().unwrap_or(-1) as i32,
                    reference: poses.get(i).copied().unwrap_or(Transform::IDENTITY),
                });
            }
            list
        } else {
            Vec::new()
        };
        out.skeleton = Some(Skeleton {
            name: t.string(s, "name").unwrap_or_default(),
            bones,
        });
    }
    let binding = t.first_object("hkaAnimationBinding");
    let anim = binding
        .and_then(|b| t.ptr(b, "animation"))
        .or_else(|| t.first_object("hkaAnimation"));
    if let Some(a) = anim {
        let tracks_n = t.u32(a, "numberOfTransformTracks").unwrap_or(0) as usize;
        let duration = t.f32(a, "duration").unwrap_or(0.0);
        let u32s = |o: Obj, name: &str| -> Vec<u32> {
            t.array(o, name)
                .map(|item| t.u32s_at(item.pos, item.count))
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
            let transforms = t.transforms_at(item.pos, item.count);
            let frames = transforms.len() / tracks_n.max(1);
            (Tracks::Interleaved { frames, transforms }, 0.0)
        } else {
            bail!("unsupported animation type {}", t.ty(a.ty).name);
        };
        let track_to_bone = binding
            .and_then(|b| t.array(b, "transformTrackToBoneIndices"))
            .map(|item| t.i16s_at(item.pos, item.count))
            .unwrap_or_default();
        let additive = binding.and_then(|b| t.u32(b, "blendHint")).unwrap_or(0) & 0xFF != 0;
        let root_motion = t.ptr(a, "extractedMotion").and_then(|m| {
            let item = t.array(m, "referenceFrameSamples")?;
            Some(RootMotion {
                duration: t.f32(m, "duration").unwrap_or(duration),
                samples: t.vec4s_at(item.pos, item.count),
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

fn from_packfile<'a>(p: &Packfile<'_, 'a>, arena: &'a veyveytool_arena::Arena) -> Result<Hkx> {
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
        let names = Budget::new(MAX_NAMES);
        let bn = bn.min(p.room(ba, bone_size));
        let mut bones = Vec::with_capacity(bn);
        for i in 0..bn {
            let name = p.cstring(ba + i * bone_size).unwrap_or_default();
            names.take(name.len())?;
            bones.push(Bone {
                name,
                parent: if i < pn {
                    p.i16(pa + i * 2).unwrap_or(-1) as i32
                } else {
                    -1
                },
                reference: if i < tn {
                    p.transform(ta + i * 48).unwrap_or(Transform::IDENTITY)
                } else {
                    Transform::IDENTITY
                },
            });
        }
        out.skeleton = Some(Skeleton { name, bones });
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
            let offsets = p.u32s_in(bo, bon, arena);
            let (da, dn) = p.array(arrays + arr * 4).context("spline data")?;
            let bytes = p.bytes(da, dn).context("spline data")?;
            let s = SplineAnimation::parse(bytes, tracks_n, blocks, &offsets, frames, per_block)?;
            (Tracks::Spline(s), frame_duration)
        } else {
            let (ta, tn) = p.array(after).unwrap_or((0, 0));
            let transforms = p.transforms(ta, tn);
            let frames = transforms.len() / tracks_n.max(1);
            (Tracks::Interleaved { frames, transforms }, 0.0)
        };
        let (track_to_bone, additive) = match binding {
            Some(b) => {
                let at = b + base + ptr * 2;
                let (ia, n) = p.array(at).unwrap_or((0, 0));
                let map = p.i16s(ia, n);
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
                samples: p.vec4s(sa, sn),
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

        let mut reuse = vec![Mat4::ZERO; 3];
        child_first.world_into(&[], &mut reuse);
        assert!(close(&reuse, &b));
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

    #[test]
    fn pose_into_interleaved_and_additive() {
        let skel = skeleton(vec![bone(-1, 1.0), bone(0, 2.0)]);
        let t0 = Transform {
            translation: Vec3::new(0.0, 0.0, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        let t1 = Transform {
            translation: Vec3::new(2.0, 4.0, 6.0),
            rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            scale: Vec3::splat(2.0),
        };
        let anim = Animation {
            duration: 1.0,
            frame_duration: 1.0,
            track_count: 1,
            tracks: Tracks::Interleaved {
                frames: 2,
                transforms: vec![t0, t1],
            },
            track_to_bone: vec![1],
            additive: false,
            root_motion: None,
        };
        let mut out = vec![Transform::IDENTITY; 2];
        anim.pose_into(&skel, 0.5, &mut out);
        assert_eq!(out[0], skel.bones[0].reference);
        assert!((out[1].translation - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-5);
        assert!((out[1].scale - Vec3::splat(1.5)).length() < 1e-5);
        assert_eq!(anim.pose(&skel, 0.5), out);
    }

    #[test]
    fn tracks_without_samples_keep_the_reference_pose() {
        let skel = skeleton(vec![bone(-1, 1.0), bone(0, 2.0)]);
        let reference: Vec<_> = skel.bones.iter().map(|b| b.reference).collect();
        for track_to_bone in [vec![], vec![1]] {
            let anim = Animation {
                duration: 1.0,
                frame_duration: 1.0,
                // Would take minutes if each were looked at.
                track_count: usize::MAX,
                tracks: Tracks::Interleaved {
                    frames: 0,
                    transforms: Vec::new(),
                },
                track_to_bone,
                additive: false,
                root_motion: None,
            };
            assert_eq!(anim.pose(&skel, 0.5), reference);
        }
    }

    #[test]
    fn needs_compendium_detects_tcrf_section() {
        let mut buf = Vec::new();
        // TAG0 root with 2 children: SDKV (8 bytes) + TCRF (8 bytes) -> total 24 bytes
        buf.extend_from_slice(&24u32.to_be_bytes());
        buf.extend_from_slice(b"TAG0");
        buf.extend_from_slice(&(0x4000_0008u32).to_be_bytes());
        buf.extend_from_slice(b"SDKV");
        buf.extend_from_slice(&(0x4000_0008u32).to_be_bytes());
        buf.extend_from_slice(b"TCRF");
        assert!(needs_compendium(&buf));

        // Without TCRF
        let mut buf2 = Vec::new();
        buf2.extend_from_slice(&16u32.to_be_bytes());
        buf2.extend_from_slice(b"TAG0");
        buf2.extend_from_slice(&(0x4000_0008u32).to_be_bytes());
        buf2.extend_from_slice(b"SDKV");
        assert!(!needs_compendium(&buf2));
    }
}
