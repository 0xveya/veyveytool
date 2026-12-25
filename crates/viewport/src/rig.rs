use super::*;
use rayon::prelude::*;
use std::collections::HashSet;
use veyveytool_arena::{Arena, CollectIn as _, filled, scratch_frame};
use veyveytool_flver::Dummy;

pub struct Rig {
    pub flver: Flver,
    pub skeleton: Option<Skeleton>,
    /// FLVER bone -> Havok bone with the same name.
    map: Vec<Option<usize>>,
    pub(super) inv_bind: Vec<Mat4>,
    bind: Vec<Mat4>,
    parents: Vec<i16>,
    /// Twist bones the skeleton does not drive -> the FLVER bone they
    /// follow (`LThighTwist` -> `L_Thigh`).
    twists: Vec<Option<usize>>,
    /// Albedo texture per mesh.
    pub textures: Vec<Option<Arc<Texture>>>,
    /// How strongly the textures are lit, more for a dark model.
    pub light: f32,
}

/// The light on a model that is bright enough by itself.
const LIGHT: f32 = 1.3;
/// How bright the textures of such a model are on average, at least.
const BRIGHT: f32 = 75.;
/// The most light, so that what is meant to be dark still looks like it.
const MOST_LIGHT: f32 = 3.;

/// The light for textures with this average brightness.
fn light_for(brightness: f32) -> f32 {
    (LIGHT * BRIGHT / brightness.max(1.)).clamp(LIGHT, MOST_LIGHT)
}

/// The groups up to the first gap: forms start at round numbers, such as
/// 0 to 2 and 9 to 11 for Dark Souls III's Demon in Pain.
fn first_form(masks: &[u8]) -> Vec<u8> {
    let follows = |pair: &[u8]| pair[1] - pair[0] == 1;
    let more = masks.windows(2).take_while(|pair| follows(pair)).count();
    masks.iter().take(more + 1).copied().collect()
}

impl Rig {
    /// Mask groups used by the model's meshes, sorted.
    pub fn masks(&self) -> Vec<u8> {
        let mut m: Vec<u8> = self.flver.meshes.iter().filter_map(|m| m.mask()).collect();
        m.sort_unstable();
        m.dedup();
        m
    }

    /// Whether anything of the model is drawn with these mask groups on.
    pub fn shows(&self, masks: &[u8]) -> bool {
        let mut groups = self.flver.meshes.iter().map(|mesh| mesh.mask());
        groups.any(|group| group.is_none_or(|group| masks.contains(&group)))
    }

    /// Default mask groups: weapons on, alternate forms, cloaks and damage off.
    /// A model that would be invisible shows its first form.
    pub fn default_masks(&self) -> Vec<u8> {
        let weapons = self.weapon_masks();
        if self.shows(&weapons) {
            return weapons;
        }
        first_form(&self.masks())
    }

    fn weapon_masks(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for mesh in &self.flver.meshes {
            let Some(m) = mesh.mask() else { continue };
            let name = mesh.material.to_lowercase();
            if name.contains("weapon") && !out.contains(&m) {
                out.push(m);
            }
        }
        out
    }

    pub fn new(flver: Flver, skeleton: Option<Skeleton>) -> Self {
        let map: Vec<Option<usize>> = flver
            .bones
            .iter()
            .map(|b| skeleton.as_ref().and_then(|s| s.find(&b.name)))
            .collect();
        let bind = flver.bind_pose();
        let inv_bind = bind.iter().map(|m| m.inverse()).collect();
        let parents = flver.bones.iter().map(|b| b.parent).collect();
        let textures = vec![None; flver.meshes.len()];
        let twists = twist_drivers(&flver, &map);
        Self {
            flver,
            skeleton,
            map,
            inv_bind,
            bind,
            parents,
            twists,
            textures,
            light: LIGHT,
        }
    }

    /// Attach albedo textures from TPF contents (`name -> dds bytes`):
    /// the material's diffuse texture, or `<model>_<material>_a` (Elden
    /// Ring materials list their textures in separate matbin files).
    /// Returns how many meshes got a texture.
    pub fn attach_textures(
        &mut self,
        dds: &HashMap<String, impl AsRef<[u8]> + Sync>,
        model: &str,
        max: u32,
    ) -> usize {
        self.attach_textures_with(dds, model, max, &HashMap::new())
    }

    /// Like [`Rig::attach_textures`], with albedo names by material
    /// definition base name first (Elden Ring MATBINs).
    pub fn attach_textures_with(
        &mut self,
        dds: &HashMap<String, impl AsRef<[u8]> + Sync>,
        model: &str,
        max: u32,
        hints: &HashMap<String, String>,
    ) -> usize {
        let model = model.to_lowercase();
        // Last resort for unnamed materials: the model's body/largest albedo.
        let fallback = [format!("{model}_body_a"), format!("{model}_a")]
            .into_iter()
            .find(|k| dds.contains_key(k) || dds.contains_key(&format!("{k}_l")))
            .or_else(|| {
                dds.iter()
                    .filter(|(k, _)| {
                        k.starts_with(model.as_str()) && k.ends_with("_a") && !k.contains("arts")
                    })
                    .max_by_key(|(_, v)| v.as_ref().len())
                    .map(|(k, _)| k.clone())
            });
        let candidates = |mesh: &Mesh| {
            let mtd = mesh.mtd.rsplit(['\\', '/']).next().unwrap_or(&mesh.mtd);
            let mtd = mtd
                .rsplit_once('.')
                .map(|(b, _)| b)
                .unwrap_or(mtd)
                .to_lowercase();
            let mut candidates: Vec<String> = hints.get(&mtd).cloned().into_iter().collect();
            candidates.extend(
                mesh.textures
                    .iter()
                    .filter(|(kind, path)| {
                        let k = kind.to_lowercase();
                        (k.contains("diffuse") || k.contains("albedo") || k.ends_with("_a"))
                            && !path.is_empty()
                    })
                    .map(|(_, path)| {
                        let base = path.rsplit(['\\', '/']).next().unwrap_or(path);
                        base.rsplit_once('.')
                            .map(|(b, _)| b)
                            .unwrap_or(base)
                            .to_lowercase()
                    }),
            );
            let mat = mesh.material.to_lowercase();
            let mat = match mat.strip_prefix('#').and_then(|r| r.split_once('#')) {
                Some((_, rest)) => rest.trim_start_matches('_').to_owned(),
                None => mat,
            };
            let mat = mat
                .strip_prefix(&format!("{model}_"))
                .unwrap_or(&mat)
                .to_owned();
            // `BD_Cloth` -> c2100_bd_cloth_a, then c2100_bd_a.
            let tokens: Vec<&str> = mat.split('_').filter(|t| !t.is_empty()).collect();
            for n in (1..=tokens.len()).rev() {
                candidates.push(format!("{model}_{}_a", tokens[..n].join("_")));
            }
            if mat.contains("cloak") || mat.contains("cloth") {
                candidates.push(format!("{model}_cloth_a"));
            }
            // A texture named after a word of the material (hair -> hair2_a).
            for t in tokens.iter().filter(|t| t.len() >= 4) {
                if let Some(k) = dds
                    .keys()
                    .find(|k| k.starts_with(model.as_str()) && k.ends_with("_a") && k.contains(t))
                {
                    candidates.push(k.clone());
                }
            }
            candidates.extend(fallback.clone());
            candidates
        };
        let candidates: Vec<Vec<String>> = self.flver.meshes.iter().map(candidates).collect();

        let bytes = |name: &String| dds.get(name).or_else(|| dds.get(&format!("{name}_l")));
        let decode = |name: &String| {
            bytes(name)
                .and_then(|dds| veyveytool_textures::decode_dds(name, dds.as_ref(), max).ok())
                .map(Arc::new)
        };
        // Nearly every mesh gets the first one there is, so those are decoded
        // at the same time.
        let first: HashSet<&String> = candidates
            .iter()
            .filter_map(|names| names.iter().find(|name| bytes(name).is_some()))
            .collect();
        let mut decoded: HashMap<&String, Option<Arc<Texture>>> = first
            .into_par_iter()
            .map(|name| (name, decode(name)))
            .collect();
        for (texture, names) in self.textures.iter_mut().zip(&candidates) {
            *texture = names
                .iter()
                .find_map(|name| decoded.entry(name).or_insert_with(|| decode(name)).clone());
        }
        self.light = self.brightness().map_or(LIGHT, light_for);
        self.textures.iter().flatten().count()
    }

    /// How bright the textures are where the model shows them. They often have
    /// black parts that nothing uses.
    fn brightness(&self) -> Option<f32> {
        /// Triangles looked at, out of as many.
        const EVERY: usize = 8;
        let masks = self.default_masks();
        let (mut sum, mut count) = (0., 0.);
        for (mesh, texture) in self.flver.meshes.iter().zip(&self.textures) {
            let Some(texture) = texture else { continue };
            if mesh.mask().is_some_and(|mask| !masks.contains(&mask)) {
                continue;
            }
            for corners in mesh.triangles.iter().step_by(EVERY) {
                let [a, b, c] = corners.map(|at| mesh.vertices[at as usize].uv);
                let middle = [0, 1].map(|axis| (a[axis] + b[axis] + c[axis]) / 3.);
                let [r, g, b, a] = texture.sample(middle[0], middle[1]).map(f32::from);
                if a >= 96. {
                    sum += r * 0.3 + g * 0.6 + b * 0.1;
                    count += 1.;
                }
            }
        }
        (count > 0.).then_some(sum / count)
    }

    /// Model-space positions of every dummy poly.
    pub fn all_dummies<'a>(&'a self, bones: &'a [Mat4]) -> impl Iterator<Item = Vec3> + 'a {
        self.all_placed(bones)
            .map(|(d, m)| m.transform_point3(d.position))
    }

    /// The dummy polys with reference id `id` and where each one's parent
    /// bone is: in bind pose, carried by the attach bone's animation.
    fn placed<'a>(&'a self, bones: &'a [Mat4], id: i16) -> impl Iterator<Item = (&'a Dummy, Mat4)> {
        self.all_placed(bones)
            .filter(move |(d, _)| d.reference_id == id)
    }

    /// Every dummy poly, placed as [`Self::placed`] does.
    fn all_placed<'a>(&'a self, bones: &'a [Mat4]) -> impl Iterator<Item = (&'a Dummy, Mat4)> {
        let skin = |b: i16| {
            usize::try_from(b)
                .ok()
                .and_then(|i| bones.get(i).zip(self.inv_bind.get(i)))
                .map(|(m, inv)| *m * *inv)
        };
        (self.flver.dummies.iter()).map(move |d| {
            let parent = usize::try_from(d.parent_bone)
                .ok()
                .and_then(|i| self.bind.get(i))
                .copied()
                .unwrap_or(Mat4::IDENTITY);
            let follow = skin(d.attach_bone)
                .or_else(|| skin(d.parent_bone))
                .unwrap_or(Mat4::IDENTITY);
            (d, follow * parent)
        })
    }

    /// Model-space positions of the dummy polys with reference id `id`
    /// (hitbox and effect anchors).
    pub fn dummies(&self, bones: &[Mat4], id: i16) -> Vec<Vec3> {
        self.placed(bones, id)
            .map(|(d, m)| m.transform_point3(d.position))
            .collect()
    }

    /// Where the body is in the world (pelvis/hips/spine bone, else the
    /// root), so a follow camera can keep the enemy in frame while attacks
    /// carry it around.
    pub fn focus(&self, bones: &[Mat4], root: Mat4) -> Vec3 {
        let pick = ["pelvis", "hips", "spine", "root", "master"]
            .iter()
            .find_map(|want| {
                self.flver
                    .bones
                    .iter()
                    .position(|b| b.name.to_lowercase() == *want)
                    .or_else(|| {
                        self.flver
                            .bones
                            .iter()
                            .position(|b| b.name.to_lowercase().contains(want))
                    })
            });
        match pick.and_then(|i| bones.get(i)) {
            Some(m) => (root * m.w_axis).xyz(),
            None => root.w_axis.xyz(),
        }
    }

    /// Where the body starts an animation (its first frame, no root
    /// motion): the follow camera's reference. Not the skeleton's
    /// reference pose, which some models keep somewhere else entirely
    /// (Dark Souls III's Ancient Wyvern).
    pub fn rest_focus(&self, anim: Option<&Animation>) -> Vec3 {
        self.focus(&self.bones_at(anim, 0.0), Mat4::IDENTITY)
    }

    /// Positions and forward directions of the dummy polys with id `id`.
    pub fn dummy_frames(&self, bones: &[Mat4], id: i16) -> Vec<(Vec3, Vec3)> {
        self.placed(bones, id)
            .map(|(d, m)| {
                (
                    (m * d.position.extend(1.0)).xyz(),
                    m.transform_vector3(d.forward).normalize_or(Vec3::NEG_Z),
                )
            })
            .collect()
    }

    /// Model-space frames of dummy poly `id`: x right, y up, z forward,
    /// placed at the dummy (effects attach to these).
    pub fn dummy_basis(&self, bones: &[Mat4], id: i16) -> Vec<Mat4> {
        self.placed(bones, id)
            .map(|(d, m)| {
                let z = m.transform_vector3(d.forward).normalize_or(Vec3::Z);
                let up = m.transform_vector3(d.upward);
                let x = up.cross(z).normalize_or(z.any_orthonormal_vector());
                let y = z.cross(x);
                Mat4::from_cols(
                    x.extend(0.0),
                    y.extend(0.0),
                    z.extend(0.0),
                    m.transform_point3(d.position).extend(1.0),
                )
            })
            .collect()
    }

    /// How many FLVER bones an animation can drive.
    pub fn mapped_bones(&self) -> usize {
        self.map.iter().filter(|m| m.is_some()).count()
    }

    /// Model-space matrices of the FLVER bones at `time` (bind pose without
    /// an animation). Root motion is not included.
    pub fn bones_at(&self, anim: Option<&Animation>, time: f32) -> Vec<Mat4> {
        // The bind pose is the model's own: some skeletons keep their
        // reference pose elsewhere (Dark Souls III's Ancient Wyvern).
        let (Some(a), Some(s)) = (anim, &self.skeleton) else {
            // Computed once in `Rig::new` (same as `flver.bind_pose()`).
            return self.bind.clone();
        };
        scratch_frame(|arena| self.animated(a, s, time, arena))
    }

    fn animated(&self, a: &Animation, s: &Skeleton, time: f32, arena: &Arena) -> Vec<Mat4> {
        let nb = s.bones.len();
        let mut pose = filled(arena, veyveytool_havok::Transform::IDENTITY, nb);
        a.pose_into(s, time, &mut pose);
        let mut hk = filled(arena, Mat4::IDENTITY, nb);
        s.world_into(&pose, &mut hk);
        // Bones the skeleton drives take its matrices; the rest follow their
        // FLVER parent with their own local transform.
        let fixed = self
            .map
            .iter()
            .map(|m| m.and_then(|i| hk.get(i).copied()))
            .collect_in(arena);
        let parents = self
            .parents
            .iter()
            .enumerate()
            .map(|(i, p)| if fixed[i].is_some() { -1 } else { *p })
            .collect_in(arena);
        let mut world = world_matrices(&parents, |i| {
            fixed[i].unwrap_or_else(|| self.flver.bones[i].local())
        });
        // Twist bones ride along with the limb they twist (Dark Souls II
        // rigs leave them out; parented to the spine they would stretch
        // thighs and arms).
        for (i, driver) in self.twists.iter().enumerate() {
            if let Some(d) = *driver {
                world[i] = world[d] * self.inv_bind[d] * self.bind[i];
            }
        }
        world
    }

    pub fn skin(&self, bones: &[Mat4]) -> Vec<Mat4> {
        bones
            .iter()
            .zip(&self.inv_bind)
            .map(|(m, inv)| *m * *inv)
            .collect()
    }

    /// Bind-pose bounds of the meshes drawn with these mask groups.
    pub fn bounds(&self, masks: &[u8]) -> (Vec3, Vec3) {
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for m in &self.flver.meshes {
            if m.mask().is_some_and(|k| !masks.contains(&k)) {
                continue;
            }
            for v in &m.vertices {
                lo = lo.min(v.position);
                hi = hi.max(v.position);
            }
        }
        if lo.x > hi.x {
            return self.flver.bounds;
        }
        (lo, hi)
    }
}

/// Root motion of an animation at `time` as a model transform.
/// For FLVER twist bones without a skeleton bone, the limb bone they
/// follow: the name without "Twist", compared without `_` and with
/// `Up`/`Fore` matching `Upper`/`Forearm`.
fn twist_drivers(flver: &Flver, map: &[Option<usize>]) -> Vec<Option<usize>> {
    let key = |n: &str| {
        n.to_lowercase()
            .replace('_', "")
            .replace("upperarm", "uparm")
            .replace("forearm", "fore")
    };
    flver
        .bones
        .iter()
        .enumerate()
        .map(|(i, b)| {
            if map[i].is_some() || !b.name.to_lowercase().contains("twist") {
                return None;
            }
            let want = key(&b.name).replace("twist", "");
            flver
                .bones
                .iter()
                .position(|o| o.name != b.name && key(&o.name) == want)
                .filter(|d| map[*d].is_some())
        })
        .collect()
}

pub fn root_motion(anim: Option<&Animation>, time: f32) -> Mat4 {
    match anim.and_then(|a| a.root_motion.as_ref()) {
        Some(r) => {
            let s = r.at(time);
            Mat4::from_translation(s.xyz()) * Mat4::from_rotation_y(s.w)
        }
        None => Mat4::IDENTITY,
    }
}

#[cfg(test)]
mod tests {
    use super::{LIGHT, MOST_LIGHT, first_form, light_for};

    #[test]
    fn only_dark_models_get_more_light() {
        assert_eq!(light_for(120.), LIGHT);
        assert!(light_for(50.) > LIGHT && light_for(50.) < MOST_LIGHT);
        assert_eq!(light_for(0.), MOST_LIGHT);
    }

    #[test]
    fn the_first_form_ends_at_a_gap() {
        assert_eq!(first_form(&[0, 1, 2, 9, 10, 11]), [0, 1, 2]);
        assert_eq!(first_form(&[3, 9]), [3]);
        assert!(first_form(&[]).is_empty());
    }
}
