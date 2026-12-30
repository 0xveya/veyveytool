//! The bodies of a character's ragdoll, with which others touch it.
use crate::tagfile::{Obj, Tagfile};
use anyhow::{Context, Result};
use glam::Vec3;

/// A capsule that hangs on a bone.
#[derive(Clone, Debug, PartialEq)]
pub struct Limb {
    /// The name of the bone in the animated skeleton.
    pub bone: String,
    /// In the space of the bone.
    pub ends: [Vec3; 2],
    pub radius: f32,
}

/// The bodies in the order of the file. `None` stands for one with another shape than a
/// capsule or without a bone.
pub fn ragdoll(file: &[u8]) -> Result<Vec<Option<Limb>>> {
    let file = Tagfile::parse_with_compendium(file, None)?;
    let ragdoll = file.first_object("hknpRagdollData").context("No ragdoll")?;
    let bodies = file.array(ragdoll, "boneToBodyMap");
    let bodies = bodies.context("No bones with bodies")?;
    let bodies = file.u32s_at(bodies.pos, bodies.count);
    let names = names(&file, bodies.len());
    let limbs = file.elements(ragdoll, "bodyCinfos").zip(0..);
    let limbs = limbs.map(|(body, nth)| {
        let bone = bodies.iter().position(|body| *body == nth)?;
        let shape = file.ptr(body, "shape")?;
        if !file.is_a(shape.ty, "hknpCapsuleShape") {
            return None;
        }
        let end = |name| {
            let (_, place) = file.field(shape, name)?;
            Some(file.vec4s_at(place, 1).first()?.truncate())
        };
        Some(Limb {
            bone: names.get(bone)?.clone()?,
            ends: [end("a")?, end("b")?],
            radius: file.f32(shape, "convexRadius")?,
        })
    });
    Ok(limbs.collect())
}

/// The bones of the animated skeleton that those of the ragdoll follow.
fn names(file: &Tagfile, bones: usize) -> Vec<Option<String>> {
    let mut names = vec![None; bones];
    let skeleton = |mapping: Obj, name| {
        let skeleton = file.ptr(mapping, name)?;
        let names = file.elements(skeleton, "bones");
        Some(names.map(|bone| file.string(bone, "name")).collect())
    };
    for mapper in file.objects("hkaSkeletonMapper") {
        let Some((Some(ty), pos)) = file.field(mapper, "mapping") else {
            continue;
        };
        let mapping = Obj { ty, pos };
        let own: Option<Vec<Option<String>>> = skeleton(mapping, "skeletonA");
        let animated: Option<Vec<Option<String>>> = skeleton(mapping, "skeletonB");
        let (Some(own), Some(animated)) = (own, animated) else {
            continue;
        };
        // There is one for each direction, and the ragdoll has fewer bones.
        if own.len() != bones || animated.len() <= bones {
            continue;
        }
        for pair in file.elements(mapping, "simpleMappings") {
            let bone = |name| usize::try_from(file.i16(pair, name)?).ok();
            let (Some(from), Some(to)) = (bone("boneA"), bone("boneB")) else {
                continue;
            };
            if let (Some(name @ None), Some(animated)) = (names.get_mut(from), animated.get(to)) {
                *name = animated.clone();
            }
        }
    }
    names
}
