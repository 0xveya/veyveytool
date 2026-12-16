//! A small CPU renderer for enemy models: FLVER meshes skinned by Havok
//! animation poses, drawn flat-shaded with a depth buffer into a BGRA buffer
//! (the format GPUI images use), plus a ground grid, distance rings around
//! the enemy's start position, a player marker and an optional skeleton.
//!
//! Coordinates are the games' (Y up, left-handed, enemies face -Z); the view
//! mirrors Z so the model is not drawn mirrored.
#![allow(clippy::needless_range_loop, clippy::chunks_exact_to_as_chunks)]
pub use glam;
use glam::{Mat4, Vec3, Vec4, Vec4Swizzles};
use std::collections::HashMap;
use std::sync::Arc;
use veyveytool_flver::world_matrices;
pub use veyveytool_flver::{Flver, Mesh};
pub use veyveytool_havok::{Animation, Skeleton};
pub use veyveytool_sfx::{Blend, Sprite};
pub use veyveytool_textures::Texture;

pub struct Rig {
    pub flver: Flver,
    pub skeleton: Option<Skeleton>,
    /// FLVER bone -> Havok bone with the same name.
    map: Vec<Option<usize>>,
    inv_bind: Vec<Mat4>,
    bind: Vec<Mat4>,
    parents: Vec<i16>,
    /// Twist bones the skeleton does not drive -> the FLVER bone they
    /// follow (`LThighTwist` -> `L_Thigh`).
    twists: Vec<Option<usize>>,
    /// Albedo texture per mesh.
    pub textures: Vec<Option<Arc<Texture>>>,
}

impl Rig {
    /// Mask groups used by the model's meshes, sorted.
    pub fn masks(&self) -> Vec<u8> {
        let mut m: Vec<u8> = self.flver.meshes.iter().filter_map(|m| m.mask()).collect();
        m.sort_unstable();
        m.dedup();
        m
    }

    /// Default mask groups: weapons on, alternate forms, cloaks and damage off.
    pub fn default_masks(&self) -> Vec<u8> {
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
        }
    }

    /// Attach albedo textures from TPF contents (`name -> dds bytes`):
    /// the material's diffuse texture, or `<model>_<material>_a` (Elden
    /// Ring materials list their textures in separate matbin files).
    /// Returns how many meshes got a texture.
    pub fn attach_textures(
        &mut self,
        dds: &HashMap<String, Vec<u8>>,
        model: &str,
        max: u32,
    ) -> usize {
        self.attach_textures_with(dds, model, max, &HashMap::new())
    }

    /// Like [`Rig::attach_textures`], with albedo names by material
    /// definition base name first (Elden Ring MATBINs).
    pub fn attach_textures_with(
        &mut self,
        dds: &HashMap<String, Vec<u8>>,
        model: &str,
        max: u32,
        hints: &HashMap<String, String>,
    ) -> usize {
        let mut decoded: HashMap<String, Option<Arc<Texture>>> = HashMap::new();
        let model = model.to_lowercase();
        let mut count = 0;
        // Last resort for unnamed materials: the model's body/largest albedo.
        let fallback = [format!("{model}_body_a"), format!("{model}_a")]
            .into_iter()
            .find(|k| dds.contains_key(k) || dds.contains_key(&format!("{k}_l")))
            .or_else(|| {
                dds.iter()
                    .filter(|(k, _)| {
                        k.starts_with(model.as_str()) && k.ends_with("_a") && !k.contains("arts")
                    })
                    .max_by_key(|(_, v)| v.len())
                    .map(|(k, _)| k.clone())
            });
        for (i, mesh) in self.flver.meshes.iter().enumerate() {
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
            let found = candidates.iter().find_map(|c| {
                if let Some(t) = decoded.get(c) {
                    return t.clone();
                }
                let tex = dds
                    .get(c)
                    .or_else(|| dds.get(&format!("{c}_l")))
                    .and_then(|bytes| veyveytool_textures::decode_dds(c, bytes, max).ok())
                    .map(Arc::new);
                decoded.insert(c.clone(), tex.clone());
                tex
            });
            if found.is_some() {
                count += 1;
            }
            self.textures[i] = found;
        }
        count
    }

    /// Model-space positions of the dummy polys with reference id `id`
    /// (hitbox and effect anchors): placed in their parent bone's bind
    /// space and carried by their attach bone's animation.
    pub fn dummies(&self, bones: &[Mat4], id: i16) -> Vec<Vec3> {
        let skin = |b: i16| {
            usize::try_from(b)
                .ok()
                .and_then(|i| bones.get(i).zip(self.inv_bind.get(i)))
                .map(|(m, inv)| *m * *inv)
        };
        self.flver
            .dummies
            .iter()
            .filter(|d| d.reference_id == id)
            .map(|d| {
                let parent = usize::try_from(d.parent_bone)
                    .ok()
                    .and_then(|i| self.bind.get(i))
                    .copied()
                    .unwrap_or(Mat4::IDENTITY);
                let rest = parent * d.position.extend(1.0);
                let follow = skin(d.attach_bone)
                    .or_else(|| skin(d.parent_bone))
                    .unwrap_or(Mat4::IDENTITY);
                (follow * rest).xyz()
            })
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
        let skin = |b: i16| {
            usize::try_from(b)
                .ok()
                .and_then(|i| bones.get(i).zip(self.inv_bind.get(i)))
                .map(|(m, inv)| *m * *inv)
        };
        self.flver
            .dummies
            .iter()
            .filter(|d| d.reference_id == id)
            .map(|d| {
                let parent = usize::try_from(d.parent_bone)
                    .ok()
                    .and_then(|i| self.bind.get(i))
                    .copied()
                    .unwrap_or(Mat4::IDENTITY);
                let follow = skin(d.attach_bone)
                    .or_else(|| skin(d.parent_bone))
                    .unwrap_or(Mat4::IDENTITY);
                let m = follow * parent;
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
        let skin = |b: i16| {
            usize::try_from(b)
                .ok()
                .and_then(|i| bones.get(i).zip(self.inv_bind.get(i)))
                .map(|(m, inv)| *m * *inv)
        };
        self.flver
            .dummies
            .iter()
            .filter(|d| d.reference_id == id)
            .map(|d| {
                let parent = usize::try_from(d.parent_bone)
                    .ok()
                    .and_then(|i| self.bind.get(i))
                    .copied()
                    .unwrap_or(Mat4::IDENTITY);
                let follow = skin(d.attach_bone)
                    .or_else(|| skin(d.parent_bone))
                    .unwrap_or(Mat4::IDENTITY);
                let m = follow * parent;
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
    #[veyveytool_arena::scratch(frame, arena = arena)]
    pub fn bones_at(&self, anim: Option<&Animation>, time: f32) -> Vec<Mat4> {
        // The bind pose is the model's own: some skeletons keep their
        // reference pose elsewhere (Dark Souls III's Ancient Wyvern).
        let (Some(a), Some(s)) = (anim, &self.skeleton) else {
            // Computed once in `Rig::new` (same as `flver.bind_pose()`).
            return self.bind.clone();
        };
        let nb = s.bones.len();
        let mut pose = veyveytool_arena::filled(arena, veyveytool_havok::Transform::IDENTITY, nb);
        a.pose_into(s, time, &mut pose);
        let mut hk = veyveytool_arena::filled(arena, Mat4::IDENTITY, nb);
        s.world_into(&pose, &mut hk);
        // Bones the skeleton drives take its matrices; the rest follow their
        // FLVER parent with their own local transform.
        #[scratch]
        let fixed: Vec<Option<Mat4>> = self
            .map
            .iter()
            .map(|m| m.and_then(|i| hk.get(i).copied()))
            .collect();
        #[scratch]
        let parents: Vec<i16> = self
            .parents
            .iter()
            .enumerate()
            .map(|(i, p)| if fixed[i].is_some() { -1 } else { *p })
            .collect();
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: Vec3,
    pub fov: f32,
    /// Orthographic projection (Blender's numpad 5).
    pub ortho: bool,
}

/// Blender-style preset views (numpad 1/3/7 and Ctrl for the opposite side).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// Facing the enemy's front.
    Front,
    Back,
    /// The enemy's right side.
    Right,
    Left,
    Top,
    Bottom,
}

impl Camera {
    /// A three-quarter view that fits a model of these bounds.
    pub fn fit(bounds: (Vec3, Vec3)) -> Self {
        let (lo, hi) = bounds;
        let height = (hi.y - lo.y).clamp(1.0, 40.0);
        // Wide models (wingspans) frame by their width too.
        let span = height
            .max((hi.x - lo.x) * 0.35)
            .max((hi.z - lo.z) * 0.35)
            .min(60.0);
        // From the side, between the enemy and a player a few meters in
        // front of it (the view's +Z), so lunges stay in frame.
        Self {
            yaw: 1.9,
            pitch: 0.32,
            distance: (span * 2.6).clamp(8.0, 90.0),
            target: Vec3::new(0.0, height * 0.4, 2.5),
            fov: 0.8,
            ortho: false,
        }
    }

    pub fn eye(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        self.target + Vec3::new(sy * cp, sp, cy * cp) * self.distance
    }

    #[allow(deprecated)]
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let up = if self.pitch.abs() > 1.5 {
            Vec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos()) * self.pitch.signum()
        } else {
            Vec3::Y
        };
        let view = Mat4::look_at_rh(self.eye(), self.target, up);
        // Keep whole maps in view when zoomed far out; the near plane grows
        // with the distance so depth precision holds up.
        let far = (self.distance * 8.0).max(500.0);
        let proj = if self.ortho {
            let h = self.distance * (self.fov * 0.5).tan();
            let w = h * aspect.max(0.1);
            Mat4::orthographic_rh(-w, w, -h, h, -far, far)
        } else {
            let near = (self.distance * 0.002).clamp(0.05, 5.0);
            Mat4::perspective_rh(self.fov, aspect.max(0.1), near, far)
        };
        proj * view * Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0))
    }

    /// The game-space ground point (y = 0) under a screen position.
    pub fn ground_point(&self, x: f32, y: f32, width: f32, height: f32) -> Option<Vec3> {
        let inv = self.view_proj(width / height).inverse();
        let nx = x / width * 2.0 - 1.0;
        let ny = 1.0 - y / height * 2.0;
        let near = inv.project_point3(Vec3::new(nx, ny, 0.0));
        let far = inv.project_point3(Vec3::new(nx, ny, 1.0));
        let dir = far - near;
        if dir.y.abs() < 1e-6 {
            return None;
        }
        let t = -near.y / dir.y;
        (t > 0.0).then(|| near + dir * t)
    }

    /// This camera shifted so it looks at a game-space ground point instead
    /// of the enemy's start (follow mode).
    pub fn following(&self, focus: Vec3) -> Self {
        let mut c = *self;
        // Jumps and leaps lift the view too; the bob of a walk does not.
        let up = focus.y.signum() * (focus.y.abs() - 0.5).max(0.0);
        c.target += Vec3::new(focus.x, up, -focus.z);
        c
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.01;
        self.pitch = (self.pitch + dy * 0.01).clamp(-1.56, 1.56);
    }

    /// Snap to a preset view around the current target.
    pub fn set_view(&mut self, view: View) {
        use std::f32::consts::{FRAC_PI_2, PI};
        let (yaw, pitch) = match view {
            View::Front => (0.0, 0.0),
            View::Back => (PI, 0.0),
            View::Right => (-FRAC_PI_2, 0.0),
            View::Left => (FRAC_PI_2, 0.0),
            View::Top => (0.0, 1.56),
            View::Bottom => (0.0, -1.56),
        };
        self.yaw = yaw;
        self.pitch = pitch;
    }

    /// Look from a game-space eye position at a game-space point (e.g. from
    /// the stand-in player's head at the enemy).
    pub fn look_from(&mut self, eye: Vec3, at: Vec3) {
        let flip = Vec3::new(1.0, 1.0, -1.0);
        let (eye, at) = (eye * flip, at * flip);
        let d = eye - at;
        self.distance = d.length().max(0.5);
        self.target = at;
        self.yaw = d.x.atan2(d.z);
        self.pitch = (d.y / self.distance).clamp(-1.0, 1.0).asin();
        self.ortho = false;
    }

    pub fn zoom(&mut self, steps: f32) {
        self.distance = (self.distance * (-steps * 0.1).exp()).clamp(0.5, 300.0);
    }

    /// Zoom around the cursor's point on the target plane.
    pub fn zoom_at(&mut self, steps: f32, x: f32, y: f32, width: f32, height: f32) {
        let old_distance = self.distance;
        self.zoom(steps);
        let forward = (self.target - self.eye()).normalize_or_zero();
        let right = Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin());
        let up = right.cross(forward);
        let half = (old_distance - self.distance) * (self.fov * 0.5).tan();
        let nx = 2.0 * x / width.max(1.0) - 1.0;
        let ny = 1.0 - 2.0 * y / height.max(1.0);
        self.target += (right * nx * width / height.max(1.0) + up * ny) * half;
    }

    /// Move the target in the view plane by screen pixels.
    pub fn pan(&mut self, dx: f32, dy: f32, height: f32) {
        let eye = self.eye();
        let forward = (self.target - eye).normalize_or_zero();
        let right = Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin());
        let up = right.cross(forward);
        let scale = self.distance * (self.fov * 0.5).tan() * 2.0 / height.max(1.0);
        self.target += (-right * dx + up * dy) * scale;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
    /// Distance rings (meters) around the enemy's start position.
    pub rings: Vec<f32>,
    /// The stand-in player: distance (m) from the enemy's start and angle
    /// (degrees clockwise from the enemy's front, 180 = behind).
    pub player: Option<(f32, f32)>,
    /// Show the enemy's 90° front cone on the ground.
    pub front_cone: bool,
    pub skeleton: bool,
    pub dummies: bool,
    pub grid: bool,
    /// Active attack hitboxes (DSAnimStudio-style): spheres or capsules
    /// between dummy polys.
    pub hitboxes: Vec<HitShape>,
    /// Bullets in flight and their explosions.
    pub blasts: Vec<Blast>,
    /// The game's own effects (Elden Ring particles), drawn as textured
    /// sprites with the textures in `sprite_textures`.
    pub sprites: Vec<Sprite>,
    pub sprite_textures: SpriteTextures,
    /// Where the selected act can be picked, drawn on the ground.
    pub zones: Vec<GroundZone>,
    /// Label the distance rings ("4 m") and each zone's distances.
    pub distance_labels: bool,
    /// Spokes every 45° around the enemy's start, labeled clockwise from its
    /// front (0° in front, 90° right, 180° behind), and zone edge angles.
    pub angle_guides: bool,
    /// Mask groups (`#NN#` materials) to draw; unmasked meshes always draw.
    pub masks: Vec<u8>,
    pub textures: bool,
    /// Effect meshes (weapon-art petals, auras), hidden by default.
    pub effects: bool,
    pub background: [u8; 3],
    pub model: [u8; 3],
    pub accent: [u8; 3],
    pub line: [u8; 3],
}

impl Default for Overlay {
    fn default() -> Self {
        Self {
            rings: vec![2.0, 4.0, 6.0, 8.0],
            player: None,
            front_cone: true,
            skeleton: false,
            dummies: false,
            grid: true,
            masks: Vec::new(),
            hitboxes: Vec::new(),
            blasts: Vec::new(),
            sprites: Vec::new(),
            sprite_textures: SpriteTextures::default(),
            zones: Vec::new(),
            distance_labels: false,
            angle_guides: false,
            textures: true,
            effects: false,
            background: [24, 26, 30],
            model: [170, 180, 196],
            accent: [240, 150, 60],
            line: [70, 76, 86],
        }
    }
}

/// A ring sector on the ground around the enemy's start: distances `from..to`
/// (meters) within the angles `start..end` (degrees clockwise from the
/// enemy's front, may wrap). `strength` (0–1) tints it more.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundZone {
    pub from: f32,
    pub to: f32,
    pub start: f32,
    pub end: f32,
    pub strength: f32,
}

impl GroundZone {
    /// Points along the sector's arc at `radius`, one every 5° or so.
    fn arc(&self, radius: f32, y: f32) -> Vec<Vec3> {
        let span = self.span();
        let steps = (span / 5.0).ceil().max(1.0) as usize;
        (0..=steps)
            .map(|i| {
                let p = player_position(radius, self.start + span * i as f32 / steps as f32);
                Vec3::new(p.x, y, p.z)
            })
            .collect()
    }

    /// The sector as ground triangles just below y = 0, so grid lines and
    /// outlines drawn at y = 0 stay on top. Each `layer` (the zone's index)
    /// sits a few millimeters above the previous one so overlapping zones
    /// don't z-fight.
    pub fn fill(&self, layer: usize) -> Vec<[Vec3; 3]> {
        let y = -0.03 + 0.004 * layer.min(6) as f32;
        let inner = self.arc(self.from.max(0.0), y);
        let outer = self.arc(self.to.max(self.from + 0.1), y);
        (0..inner.len().saturating_sub(1))
            .flat_map(|i| {
                [
                    [inner[i], outer[i], outer[i + 1]],
                    [inner[i], outer[i + 1], inner[i + 1]],
                ]
            })
            .collect()
    }

    /// Fill color: the overlay's background mixed toward its accent, more
    /// for likelier zones.
    pub fn tint(&self, overlay: &Overlay) -> [u8; 3] {
        let k = 0.12 + 0.33 * self.strength.clamp(0.0, 1.0);
        [0, 1, 2].map(|i| {
            let (bg, ac) = (overlay.background[i] as f32, overlay.accent[i] as f32);
            (bg + (ac - bg) * k) as u8
        })
    }

    fn span(&self) -> f32 {
        let span = (self.end - self.start).rem_euclid(360.0);
        if span == 0.0 { 360.0 } else { span }
    }
}

/// One hit of an attack: a sphere at `dmy1` or a capsule to `dmy2`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitShape {
    pub radius: f32,
    pub dmy1: i16,
    pub dmy2: i16,
    pub color: [u8; 3],
    /// A projectile: also draw its launch direction (this many meters).
    pub launch: f32,
}

/// A bullet away from the body: a projectile in flight or an explosion,
/// drawn as a translucent glowing sphere with its footprint on the ground.
/// Positions are in the model's space, like the skeleton.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blast {
    pub center: Vec3,
    pub radius: f32,
    pub color: [u8; 3],
    /// 0–1: fades out after the bullet is gone.
    pub alpha: f32,
    /// Where it was fired from (a projectile's trail).
    pub from: Option<Vec3>,
}

/// How effect colors (HDR, often 10–50× white) map to the screen: the
/// fraction `1 - e^(-c × exposure)`, close to how the games' tone mapping
/// shows them in a dim arena.
pub const EFFECT_EXPOSURE: f32 = 0.15;

/// The frame's effects ready to draw, in world space and draw order (for the
/// CPU renderer or a GPU pass, which must match).
#[derive(Clone, Debug, Default)]
pub struct EffectDraws {
    /// The frame's view-projection.
    pub vp: Mat4,
    /// Explosion glows ([`Blast`]s), drawn first.
    pub glows: Vec<Glow>,
    /// Particles, far to near.
    pub quads: Vec<Quad>,
}

#[derive(Clone, Copy, Debug)]
pub struct Glow {
    pub center: Vec3,
    pub radius: f32,
    pub color: [u8; 3],
    pub alpha: f32,
}

/// A particle as a quad: corners clockwise from the top left.
#[derive(Clone, Copy, Debug)]
pub struct Quad {
    pub corners: [Vec3; 4],
    pub uvs: [[f32; 2]; 4],
    /// HDR color and alpha.
    pub color: [f32; 4],
    /// A key of [`Overlay::sprite_textures`]; anything else draws a soft dot.
    pub texture: i32,
    pub blend: Blend,
}

impl EffectDraws {
    pub fn new(overlay: &Overlay, root: Mat4, vp: Mat4) -> Self {
        let glows = overlay
            .blasts
            .iter()
            .filter(|b| b.alpha > 0.0)
            .map(|b| Glow {
                center: root.transform_point3(b.center),
                radius: b.radius.max(0.08),
                color: b.color,
                alpha: b.alpha,
            })
            .collect();
        // Camera-facing axes: the view-projection's first two rows.
        let row = |r: usize| Vec3::new(vp.x_axis[r], vp.y_axis[r], vp.z_axis[r]);
        let camera = [row(0).normalize_or(Vec3::X), row(1).normalize_or(Vec3::Y)];
        let mut order: Vec<(f32, Quad)> = overlay
            .sprites
            .iter()
            .map(|s| {
                let center = root.transform_point3(s.center);
                let [mut right, mut up] = s
                    .plane
                    .map(|[r, u]| [root.transform_vector3(r), root.transform_vector3(u)])
                    .unwrap_or(camera);
                let (sin, cos) = s.rotation.sin_cos();
                (right, up) = (right * cos + up * sin, up * cos - right * sin);
                let (hw, hh) = (s.size[0] / 2.0, s.size[1] / 2.0);
                let corner = |x: f32, y: f32| center + right * (x * hw) + up * (y * hh);
                let [u0, v0, u1, v1] = s.uv;
                let quad = Quad {
                    corners: [
                        corner(-1.0, 1.0),
                        corner(1.0, 1.0),
                        corner(1.0, -1.0),
                        corner(-1.0, -1.0),
                    ],
                    uvs: [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
                    color: s.color,
                    texture: s.texture,
                    blend: s.blend,
                };
                ((vp * center.extend(1.0)).w, quad)
            })
            .collect();
        order.sort_by(|a, b| b.0.total_cmp(&a.0));
        Self {
            vp,
            glows,
            quads: order.into_iter().map(|(_, q)| q).collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.glows.is_empty() && self.quads.is_empty()
    }
}

/// Composites a frame's effects over `color` (BGRA at the renderer's size)
/// elsewhere, e.g. on the GPU; returns false to have the CPU draw them.
pub type EffectPass<'a> = &'a mut dyn FnMut(&mut [u8], &EffectDraws) -> bool;

/// Effect textures by id, shared between frames (compared by identity).
#[derive(Clone, Default)]
pub struct SpriteTextures(pub Arc<HashMap<i32, Texture>>);

impl PartialEq for SpriteTextures {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for SpriteTextures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SpriteTextures({})", self.0.len())
    }
}

pub struct Renderer {
    pub width: usize,
    pub height: usize,
    /// BGRA, row-major.
    pub color: Vec<u8>,
    depth: Vec<f32>,
    skinned: Vec<Vec3>,
}

struct Target<'a> {
    w: usize,
    h: usize,
    color: &'a mut [u8],
    depth: &'a mut [f32],
}

impl Target<'_> {
    fn project(&self, vp: &Mat4, p: Vec3) -> Option<Vec3> {
        self.project4(vp, p).map(|v| v.xyz())
    }

    /// Screen x, y, depth and 1/w (for perspective-correct texturing).
    fn project4(&self, vp: &Mat4, p: Vec3) -> Option<Vec4> {
        let c = *vp * Vec4::new(p.x, p.y, p.z, 1.0);
        if c.w <= 0.05 {
            return None;
        }
        let n = c.xyz() / c.w;
        Some(Vec4::new(
            (n.x * 0.5 + 0.5) * self.w as f32,
            (0.5 - n.y * 0.5) * self.h as f32,
            n.z,
            1.0 / c.w,
        ))
    }

    /// A flat triangle in world space, clipped at the near plane so a ground
    /// zone reaching behind the camera still fills up to the screen's edge.
    fn clipped_triangle(&mut self, vp: &Mat4, triangle: [Vec3; 3], rgb: [u8; 3]) {
        const NEAR: f32 = 0.0501;
        let clip = triangle.map(|p| *vp * p.extend(1.0));
        let mut poly = [Vec4::ZERO; 4];
        let mut n = 0;
        for i in 0..3 {
            let (a, b) = (clip[i], clip[(i + 1) % 3]);
            if a.w > NEAR {
                poly[n] = a;
                n += 1;
            }
            if (a.w > NEAR) != (b.w > NEAR) {
                poly[n] = a + (b - a) * ((NEAR - a.w) / (b.w - a.w));
                n += 1;
            }
        }
        let (w, h) = (self.w as f32, self.h as f32);
        let screen = |c: Vec4| {
            let v = c.xyz() / c.w;
            Vec3::new((v.x * 0.5 + 0.5) * w, (0.5 - v.y * 0.5) * h, v.z)
        };
        for i in 1..n.saturating_sub(1) {
            let (a, b, c) = (screen(poly[0]), screen(poly[i]), screen(poly[i + 1]));
            self.triangle(a, b, c, rgb);
        }
    }

    /// `label` centered on (x, y) in the built-in pixel font, `scale` pixels
    /// per font pixel, with a one-pixel `outline` so it reads on any ground.
    /// Drawn over everything (no depth test).
    fn text(&mut self, x: f32, y: f32, label: &str, rgb: [u8; 3], outline: [u8; 3], scale: usize) {
        // One entry per font column: the glyph's rows and which of its five
        // columns, `None` for gaps. Spaces are narrower than glyphs.
        let mut columns: Vec<Option<([u8; 7], u32)>> = Vec::new();
        for c in label.chars() {
            if !columns.is_empty() {
                columns.push(None);
            }
            if c == ' ' {
                columns.extend([None, None]);
            } else {
                columns.extend((0..5).map(|i| Some((glyph(c), i))));
            }
        }
        let width = columns.len() * scale;
        let left = x as i64 - width as i64 / 2;
        let top = y as i64 - (7 * scale) as i64 / 2;
        let ink = |gx: i64, gy: i64| -> bool {
            if gx < 0 || !(0..7).contains(&gy) {
                return false;
            }
            columns
                .get(gx as usize)
                .copied()
                .flatten()
                .is_some_and(|(g, column)| g[gy as usize] & (0b10000 >> column) != 0)
        };
        let s = scale as i64;
        let cols = columns.len() as i64;
        for py in -1..7 * s + 1 {
            for px in -1..cols * s + 1 {
                let (sx, sy) = (left + px, top + py);
                if sx < 0 || sy < 0 || sx >= self.w as i64 || sy >= self.h as i64 {
                    continue;
                }
                let on = |dx: i64, dy: i64| {
                    let (fx, fy) = (px + dx, py + dy);
                    fx >= 0 && fy >= 0 && ink(fx / s, fy / s)
                };
                let color = if on(0, 0) {
                    rgb
                } else if on(-1, 0) || on(1, 0) || on(0, -1) || on(0, 1) {
                    outline
                } else {
                    continue;
                };
                let i = sy as usize * self.w + sx as usize;
                let c = &mut self.color[i * 4..i * 4 + 4];
                c[0] = color[2];
                c[1] = color[1];
                c[2] = color[0];
                c[3] = 255;
            }
        }
    }

    fn put(&mut self, x: usize, y: usize, z: f32, rgb: [u8; 3]) {
        let i = y * self.w + x;
        if z < self.depth[i] {
            self.depth[i] = z;
            let c = &mut self.color[i * 4..i * 4 + 4];
            c[0] = rgb[2];
            c[1] = rgb[1];
            c[2] = rgb[0];
            c[3] = 255;
        }
    }

    fn triangle(&mut self, a: Vec3, b: Vec3, c: Vec3, rgb: [u8; 3]) {
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-6 {
            return;
        }
        let minx = a.x.min(b.x).min(c.x).floor().max(0.0) as i64;
        let maxx = a.x.max(b.x).max(c.x).ceil().min(self.w as f32 - 1.0) as i64;
        let miny = a.y.min(b.y).min(c.y).floor().max(0.0) as i64;
        let maxy = a.y.max(b.y).max(c.y).ceil().min(self.h as f32 - 1.0) as i64;
        if minx > maxx || miny > maxy {
            return;
        }
        let inv = 1.0 / area;
        let corners = [[a.x, a.y], [b.x, b.y], [c.x, c.y]];
        for y in miny..=maxy {
            let py = y as f32 + 0.5;
            let Some((x0, x1)) = row_span(corners, inv, py, minx, maxx) else {
                continue;
            };
            for x in x0..=x1 {
                let px = x as f32 + 0.5;
                let w0 = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) * inv;
                let w1 = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) * inv;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * a.z + w1 * b.z + w2 * c.z;
                self.put(x as usize, y as usize, z, rgb);
            }
        }
    }

    /// A textured triangle: perspective-correct UVs, alpha-tested texels
    /// scaled by the flat shading factor `k`.
    #[allow(clippy::too_many_arguments)]
    fn textured(&mut self, p: [Vec4; 3], uv: [[f32; 2]; 3], tex: &Texture, k: f32, cutout: bool) {
        let [a, b, c] = p;
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-6 {
            return;
        }
        let minx = a.x.min(b.x).min(c.x).floor().max(0.0) as i64;
        let maxx = a.x.max(b.x).max(c.x).ceil().min(self.w as f32 - 1.0) as i64;
        let miny = a.y.min(b.y).min(c.y).floor().max(0.0) as i64;
        let maxy = a.y.max(b.y).max(c.y).ceil().min(self.h as f32 - 1.0) as i64;
        if minx > maxx || miny > maxy {
            return;
        }
        let inv = 1.0 / area;
        let (ua, ub, uc) = (uv[0][0] * a.w, uv[1][0] * b.w, uv[2][0] * c.w);
        let (va, vb, vc) = (uv[0][1] * a.w, uv[1][1] * b.w, uv[2][1] * c.w);
        let corners = [[a.x, a.y], [b.x, b.y], [c.x, c.y]];
        for y in miny..=maxy {
            let py = y as f32 + 0.5;
            let Some((x0, x1)) = row_span(corners, inv, py, minx, maxx) else {
                continue;
            };
            for x in x0..=x1 {
                let px = x as f32 + 0.5;
                let w0 = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) * inv;
                let w1 = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) * inv;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * a.z + w1 * b.z + w2 * c.z;
                let i = y as usize * self.w + x as usize;
                if z >= self.depth[i] {
                    continue;
                }
                let iw = w0 * a.w + w1 * b.w + w2 * c.w;
                let u = (w0 * ua + w1 * ub + w2 * uc) / iw;
                let v = (w0 * va + w1 * vb + w2 * vc) / iw;
                let t = tex.sample(u, v);
                if cutout && t[3] < 96 {
                    continue;
                }
                self.put(x as usize, y as usize, z, shade([t[0], t[1], t[2]], k));
            }
        }
    }

    fn line(&mut self, vp: &Mat4, p: Vec3, q: Vec3, rgb: [u8; 3], bias: f32) {
        let (Some(a), Some(b)) = (self.project(vp, p), self.project(vp, q)) else {
            return;
        };
        let steps = (b.x - a.x).abs().max((b.y - a.y).abs()).ceil().min(4000.0) as usize + 1;
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let x = a.x + (b.x - a.x) * t;
            let y = a.y + (b.y - a.y) * t;
            if x < 0.0 || y < 0.0 || x >= self.w as f32 || y >= self.h as f32 {
                continue;
            }
            let z = a.z + (b.z - a.z) * t - bias;
            self.put(x as usize, y as usize, z, rgb);
        }
    }

    /// A wire sphere: three great circles, drawn over the model.
    fn sphere(&mut self, vp: &Mat4, c: Vec3, r: f32, rgb: [u8; 3]) {
        let n = 32;
        for axis in 0..3 {
            for i in 0..n {
                let a0 = i as f32 / n as f32 * std::f32::consts::TAU;
                let a1 = (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
                let at = |a: f32| match axis {
                    0 => c + Vec3::new(a.cos(), a.sin(), 0.0) * r,
                    1 => c + Vec3::new(a.cos(), 0.0, a.sin()) * r,
                    _ => c + Vec3::new(0.0, a.cos(), a.sin()) * r,
                };
                self.line(vp, at(a0), at(a1), rgb, 1.0);
            }
        }
    }

    /// A filled sphere blended over the frame, brighter toward its rim like
    /// an explosion's glow, hidden where the scene is in front of it.
    fn glow_sphere(&mut self, vp: &Mat4, c: Vec3, r: f32, rgb: [u8; 3], alpha: f32) {
        if r <= 0.0 || alpha <= 0.0 {
            return;
        }
        let (w, h) = (self.w as f32, self.h as f32);
        // Screen rectangle: the projected bounding box, or the whole screen
        // when the sphere reaches behind the camera.
        let mut rect = Some((f32::MAX, f32::MAX, f32::MIN, f32::MIN));
        for i in 0..8 {
            let corner = c + Vec3::new(
                if i & 1 == 0 { -r } else { r },
                if i & 2 == 0 { -r } else { r },
                if i & 4 == 0 { -r } else { r },
            );
            match (self.project(vp, corner), rect.as_mut()) {
                (Some(p), Some(b)) => {
                    b.0 = b.0.min(p.x);
                    b.1 = b.1.min(p.y);
                    b.2 = b.2.max(p.x);
                    b.3 = b.3.max(p.y);
                }
                _ => rect = None,
            }
        }
        let (x0, y0, x1, y1) = rect.unwrap_or((0.0, 0.0, w, h));
        let (x0, y0) = (x0.max(0.0) as usize, y0.max(0.0) as usize);
        let (x1, y1) = (x1.min(w).ceil() as usize, y1.min(h).ceil() as usize);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let inv = vp.inverse();
        let unproject = |x: f32, y: f32, z: f32| {
            let v = inv * Vec4::new(x / w * 2.0 - 1.0, 1.0 - y / h * 2.0, z, 1.0);
            v.xyz() / v.w
        };
        let r2 = r * r;
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let o = unproject(px, py, 0.0);
                let d = (unproject(px, py, 1.0) - o).normalize_or_zero();
                let oc = o - c;
                let b = oc.dot(d);
                let disc = b * b - (oc.length_squared() - r2);
                if disc <= 0.0 {
                    continue;
                }
                let root = disc.sqrt();
                if -b + root <= 0.0 {
                    continue;
                }
                let (near, inside) = if -b - root > 0.0 {
                    (-b - root, false)
                } else {
                    (-b + root, true)
                };
                let p = o + d * near;
                let clip = *vp * p.extend(1.0);
                let z = clip.z / clip.w;
                let i = y * self.w + x;
                let a = if inside {
                    // Seen from inside: a faint veil.
                    alpha * 0.1
                } else if z < self.depth[i] {
                    let edge = 1.0 - ((p - c) / r).dot(-d).abs();
                    alpha * (0.16 + 0.6 * edge * edge)
                } else {
                    continue;
                };
                let px = &mut self.color[i * 4..i * 4 + 3];
                for (k, dst) in px.iter_mut().enumerate() {
                    let src = rgb[2 - k] as f32;
                    *dst = (*dst as f32 + (src - *dst as f32) * a) as u8;
                }
            }
        }
    }

    /// An effect particle, blended over the frame and hidden behind the scene.
    fn sprite(&mut self, vp: &Mat4, q: &Quad, tex: Option<&Texture>) {
        let points = q.corners;
        let mut screen = [Vec3::ZERO; 4];
        for (i, p) in points.iter().enumerate() {
            match self.project(vp, *p) {
                Some(q) => screen[i] = q,
                None => return,
            }
        }
        let uvs = q.uvs;
        let [[u0, v0], _, [u1, v1], _] = uvs;
        for tri in [[0usize, 1, 2], [0, 2, 3]] {
            let [a, b, c] = tri.map(|i| screen[i]);
            let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            if area.abs() < 1e-6 {
                continue;
            }
            let x0 = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
            let x1 = (a.x.max(b.x).max(c.x).ceil() as usize).min(self.w);
            let y0 = a.y.min(b.y).min(c.y).floor().max(0.0) as usize;
            let y1 = (a.y.max(b.y).max(c.y).ceil() as usize).min(self.h);
            if x0 >= x1 || y0 >= y1 || (x1 - x0) * (y1 - y0) > self.w * self.h * 2 {
                continue;
            }
            let [ua, ub, uc] = tri.map(|i| uvs[i]);
            for y in y0..y1 {
                let py = y as f32 + 0.5;
                for x in x0..x1 {
                    let px = x as f32 + 0.5;
                    let w0 = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) / area;
                    let w1 = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let i = y * self.w + x;
                    let z = a.z * w0 + b.z * w1 + c.z * w2;
                    if z >= self.depth[i] {
                        continue;
                    }
                    let u = ua[0] * w0 + ub[0] * w1 + uc[0] * w2;
                    let v = ua[1] * w0 + ub[1] * w1 + uc[1] * w2;
                    let texel = match tex {
                        Some(t) => {
                            let p = t.sample(u, v);
                            [p[0], p[1], p[2], p[3]].map(|c| c as f32 / 255.0)
                        }
                        None => {
                            // A soft round dot.
                            let du = (u - (u0 + u1) / 2.0) / ((u1 - u0) / 2.0);
                            let dv = (v - (v0 + v1) / 2.0) / ((v1 - v0) / 2.0);
                            let k = (1.0 - (du * du + dv * dv)).max(0.0);
                            [1.0, 1.0, 1.0, k * k]
                        }
                    };
                    let a_ = (texel[3] * q.color[3]).clamp(0.0, 1.0);
                    if a_ <= 0.002 {
                        continue;
                    }
                    let px = &mut self.color[i * 4..i * 4 + 3];
                    for (k, dst) in px.iter_mut().enumerate() {
                        // The frame is BGRA. Effect colors are HDR (bright
                        // ones go far above 1): tone-map them, and add light
                        // as a screen so stacked glows saturate softly
                        // instead of burning to white.
                        let ch = 2 - k;
                        let hdr = (texel[ch] * q.color[ch]).max(0.0);
                        let src = 1.0 - (-hdr * EFFECT_EXPOSURE).exp();
                        let d = *dst as f32 / 255.0;
                        let out = match q.blend {
                            Blend::Add => d + (1.0 - d) * src * a_,
                            Blend::Subtract => d - src * a_,
                            Blend::Multiply => d * (1.0 - a_ + a_ * src),
                            Blend::Alpha => d + (src - d) * a_,
                        };
                        *dst = (out.clamp(0.0, 1.0) * 255.0) as u8;
                    }
                }
            }
        }
    }

    /// The four side lines of a capsule between two sphere centers.
    fn capsule_sides(&mut self, vp: &Mat4, p: Vec3, q: Vec3, r: f32, rgb: [u8; 3]) {
        let axis = (q - p).normalize_or(Vec3::Y);
        let side = axis.any_orthonormal_vector();
        let other = axis.cross(side);
        for o in [side, -side, other, -other] {
            self.line(vp, p + o * r, q + o * r, rgb, 1.0);
        }
    }

    fn circle(&mut self, vp: &Mat4, center: Vec3, radius: f32, rgb: [u8; 3]) {
        let n = 96;
        for i in 0..n {
            let a0 = i as f32 / n as f32 * std::f32::consts::TAU;
            let a1 = (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
            let p = center + Vec3::new(a0.cos(), 0.0, a0.sin()) * radius;
            let q = center + Vec3::new(a1.cos(), 0.0, a1.sin()) * radius;
            self.line(vp, p, q, rgb, 0.0005);
        }
    }
}

/// Width of a guide label in font pixels: five per glyph, two per space,
/// one between characters.
fn text_columns(label: &str) -> usize {
    let n = label.chars().count();
    label
        .chars()
        .map(|c| if c == ' ' { 2 } else { 5 })
        .sum::<usize>()
        + n.saturating_sub(1)
}

/// "4", "3.5": meters for guide labels.
fn meters(m: f32) -> String {
    let tenths = (m * 10.0).round() / 10.0;
    if tenths.fract() == 0.0 {
        format!("{}", tenths as i64)
    } else {
        format!("{tenths:.1}")
    }
}

/// A 5×7 glyph (rows top to bottom, 5 bits each) for guide labels: digits,
/// `.`, `m`, `°` and dashes; anything else is blank.
fn glyph(c: char) -> [u8; 7] {
    match c {
        '0' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
        '.' => [0, 0, 0, 0, 0, 0b01100, 0b01100],
        'm' => [0, 0, 0b11010, 0b10101, 0b10101, 0b10101, 0b10101],
        '°' => [0b01100, 0b10010, 0b10010, 0b01100, 0, 0, 0],
        '-' | '–' => [0, 0, 0, 0b11111, 0, 0, 0],
        _ => [0; 7],
    }
}

/// The columns of row `py` (a pixel-center y) that can be inside the
/// triangle, from its three edge functions (linear in x), widened by a pixel
/// so the exact per-pixel test still decides the edges. Large thin
/// triangles (ground zones fanning out from the enemy) then cost their
/// covered pixels instead of their whole bounding box.
fn row_span(p: [[f32; 2]; 3], inv: f32, py: f32, minx: i64, maxx: i64) -> Option<(i64, i64)> {
    let (mut lo, mut hi) = (minx as f32, maxx as f32);
    // w_i(px) = slope * px + offset for the edge opposite corner i.
    let mut edge = |slope: f32, offset: f32| {
        if slope.abs() < 1e-12 {
            if offset < -1e-6 {
                hi = lo - 1.0;
            }
            return;
        }
        let at = -offset / slope - 0.5;
        if slope > 0.0 {
            lo = lo.max((at - 1.0).floor());
        } else {
            hi = hi.min((at + 1.0).ceil());
        }
    };
    let [a, b, c] = p;
    let (s0, o0) = (
        (b[1] - c[1]) * inv,
        (b[0] * (c[1] - py) - (b[1] - py) * c[0]) * inv,
    );
    let (s1, o1) = (
        (c[1] - a[1]) * inv,
        (c[0] * (a[1] - py) - (c[1] - py) * a[0]) * inv,
    );
    edge(s0, o0);
    edge(s1, o1);
    edge(-(s0 + s1), 1.0 - o0 - o1);
    if lo > hi {
        return None;
    }
    Some((lo as i64, hi as i64))
}

/// Meshes that are effects rather than the body (`c2120_Arts_Petal`).
/// Whether a material uses its albedo alpha as a cut-out (hair, fur, cloth
/// edges, 1-bit alpha). Elsewhere the alpha channel is a mask for something
/// else (Elden Ring's detail blends), and testing it punches holes.
pub fn is_cutout(material: &str, mtd: &str) -> bool {
    let m = format!("{material} {mtd}").to_lowercase();
    [
        "alp", "1bit", "hair", "fur", "edge", "cloth", "leaf", "lace", "fringe", "feather", "rope",
        "mane", "twoside", "2side", "_a]", "[a", "snow", "decal", "dirt", "moss",
    ]
    .iter()
    .any(|k| m.contains(k))
}

pub fn is_effect(material: &str) -> bool {
    let m = material.to_lowercase();
    ["arts_", "_arts", "effect", "_fx", "fx_", "aura", "glow"]
        .iter()
        .any(|k| m.contains(k))
}

/// Ground position of the stand-in player (enemies face -Z; their right is -X).
pub fn player_position(distance: f32, angle_deg: f32) -> Vec3 {
    let a = angle_deg.to_radians();
    Vec3::new(-a.sin() * distance, 0.0, -a.cos() * distance)
}

/// Distance and angle of a ground point, the inverse of [`player_position`].
pub fn player_polar(p: Vec3) -> (f32, f32) {
    let d = Vec3::new(p.x, 0.0, p.z).length();
    let mut a = (-p.x).atan2(-p.z).to_degrees();
    if a < 0.0 {
        a += 360.0;
    }
    (d, a)
}

/// A 1.75 m low-poly mannequin standing at `feet`, facing `facing`.
fn mannequin(feet: Vec3, facing: Vec3) -> Vec<(Vec3, Vec3, Vec3)> {
    let fwd = Vec3::new(facing.x, 0.0, facing.z).normalize_or(Vec3::Z);
    let right = Vec3::Y.cross(fwd).normalize_or(Vec3::X);
    // 7 boxes x 6 faces x 2 triangles.
    let mut tris = Vec::with_capacity(84);
    let mut boxy = |center: Vec3, half: Vec3| {
        let corner = |sx: f32, sy: f32, sz: f32| {
            feet + right * (center.x + sx * half.x)
                + Vec3::Y * (center.y + sy * half.y)
                + fwd * (center.z + sz * half.z)
        };
        let faces = [
            [(-1., -1., 1.), (1., -1., 1.), (1., 1., 1.), (-1., 1., 1.)],
            [
                (1., -1., -1.),
                (-1., -1., -1.),
                (-1., 1., -1.),
                (1., 1., -1.),
            ],
            [
                (-1., -1., -1.),
                (-1., -1., 1.),
                (-1., 1., 1.),
                (-1., 1., -1.),
            ],
            [(1., -1., 1.), (1., -1., -1.), (1., 1., -1.), (1., 1., 1.)],
            [(-1., 1., 1.), (1., 1., 1.), (1., 1., -1.), (-1., 1., -1.)],
            [
                (-1., -1., -1.),
                (1., -1., -1.),
                (1., -1., 1.),
                (-1., -1., 1.),
            ],
        ];
        for f in faces {
            let q = f.map(|(x, y, z)| corner(x, y, z));
            tris.push((q[0], q[1], q[2]));
            tris.push((q[0], q[2], q[3]));
        }
    };
    boxy(Vec3::new(-0.11, 0.45, 0.0), Vec3::new(0.08, 0.45, 0.09)); // legs
    boxy(Vec3::new(0.11, 0.45, 0.0), Vec3::new(0.08, 0.45, 0.09));
    boxy(Vec3::new(0.0, 1.22, 0.0), Vec3::new(0.22, 0.32, 0.12)); // torso
    boxy(Vec3::new(0.0, 1.66, 0.0), Vec3::new(0.1, 0.11, 0.1)); // head
    boxy(Vec3::new(-0.3, 1.2, 0.08), Vec3::new(0.06, 0.3, 0.07)); // arms
    boxy(Vec3::new(0.3, 1.2, 0.08), Vec3::new(0.06, 0.3, 0.07));
    boxy(Vec3::new(-0.3, 0.92, 0.45), Vec3::new(0.03, 0.03, 0.4)); // sword
    tris
}

/// DS2 embeds invisible shadow-caster proxy meshes (`Shadow.mtd`,
/// `Shadow_Alp_1bit.mtd`) inside character and map FLVERs; they never render
/// to the color buffer in-game.
pub fn is_shadow_proxy(mtd: &str) -> bool {
    let file = mtd.rsplit(['/', '\\']).next().unwrap_or(mtd);
    let stem = file
        .strip_suffix(".mtd")
        .or_else(|| file.strip_suffix(".MTD"))
        .unwrap_or(file);
    let lower = stem.to_ascii_lowercase();
    lower == "shadow" || lower.starts_with("shadow_")
}

/// Whether `overlay` shows `mesh` (mask groups, effect meshes, shadow proxies).
pub fn visible(mesh: &Mesh, overlay: &Overlay) -> bool {
    !(is_shadow_proxy(&mesh.mtd)
        || mesh.mask().is_some_and(|m| !overlay.masks.contains(&m))
        || (!overlay.effects && is_effect(&mesh.material)))
}

/// `mesh`'s vertices skinned by `skin` (bone x inverse bind) and moved by `root`.
pub fn skin_into(mesh: &Mesh, skin: &[Mat4], root: Mat4, out: &mut Vec<Vec3>) {
    out.extend(mesh.vertices.iter().map(|v| {
        let p = Vec4::new(v.position.x, v.position.y, v.position.z, 1.0);
        let mut acc = Vec4::ZERO;
        let mut total = 0.0;
        for k in 0..4 {
            let w = v.weights[k];
            if w > 0.0
                && let Some(m) = skin.get(v.bones[k] as usize)
            {
                acc += *m * p * w;
                total += w;
            }
        }
        let local = if total > 0.0 {
            acc.xyz() / total
        } else {
            v.position
        };
        (root * local.extend(1.0)).xyz()
    }));
}

/// The light direction the renderer shades with for `camera`.
pub fn light_dir(camera: &Camera) -> Vec3 {
    let light = (camera.eye() - camera.target).normalize_or_zero() * Vec3::new(1.0, 1.0, -1.0);
    (light + Vec3::new(0.3, 0.8, 0.2)).normalize_or_zero()
}

pub fn shade(rgb: [u8; 3], k: f32) -> [u8; 3] {
    rgb.map(|c| (c as f32 * k).clamp(0.0, 255.0) as u8)
}

impl Renderer {
    pub fn new(width: usize, height: usize) -> Self {
        let mut r = Self {
            width: 0,
            height: 0,
            color: Vec::new(),
            depth: Vec::new(),
            skinned: Vec::new(),
        };
        r.resize(width, height);
        r
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        let (w, h) = (width.clamp(16, 4096), height.clamp(16, 4096));
        if (w, h) != (self.width, self.height) {
            self.width = w;
            self.height = h;
            self.color = vec![0; w * h * 4];
            self.depth = vec![f32::INFINITY; w * h];
        }
    }

    /// Draw `rig` posed by `bones` (from [`Rig::bones_at`]) moved by `root`.
    pub fn draw(
        &mut self,
        rig: &Rig,
        bones: &[Mat4],
        root: Mat4,
        camera: &Camera,
        overlay: &Overlay,
    ) {
        self.draw_inner(rig, bones, root, camera, overlay, None, None);
    }

    /// Like [`Renderer::draw`], with the model's meshes already rasterized
    /// elsewhere (a GPU pass): `color` (BGRA, background included) and `depth`
    /// (NDC z, `INFINITY` where empty) at this renderer's size, act zone
    /// fills included ([`GroundZone::fill`]). The grid, rings, zone
    /// outlines, stand-in player, bones, dummies and hitboxes are drawn on
    /// top with the same depth test, so the result matches the CPU path.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_over(
        &mut self,
        rig: &Rig,
        bones: &[Mat4],
        root: Mat4,
        camera: &Camera,
        overlay: &Overlay,
        color: &[u8],
        depth: &[f32],
    ) {
        self.draw_inner(
            rig,
            bones,
            root,
            camera,
            overlay,
            Some((color, depth)),
            None,
        );
    }

    /// Like [`Renderer::draw_over`], with the effects composited by `effects`
    /// (a GPU pass) unless it returns false.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_over_with(
        &mut self,
        rig: &Rig,
        bones: &[Mat4],
        root: Mat4,
        camera: &Camera,
        overlay: &Overlay,
        color: &[u8],
        depth: &[f32],
        effects: EffectPass,
    ) {
        self.draw_inner(
            rig,
            bones,
            root,
            camera,
            overlay,
            Some((color, depth)),
            Some(effects),
        );
    }

    #[veyveytool_arena::scratch]
    #[allow(clippy::too_many_arguments)]
    fn draw_inner(
        &mut self,
        rig: &Rig,
        bones: &[Mat4],
        root: Mat4,
        camera: &Camera,
        overlay: &Overlay,
        meshes: Option<(&[u8], &[f32])>,
        effects: Option<EffectPass>,
    ) {
        match meshes {
            Some((color, depth))
                if color.len() == self.color.len() && depth.len() == self.depth.len() =>
            {
                self.color.copy_from_slice(color);
                self.depth.copy_from_slice(depth);
            }
            _ => {
                let bg = overlay.background;
                for px in self.color.chunks_exact_mut(4) {
                    px.copy_from_slice(&[bg[2], bg[1], bg[0], 255]);
                }
                self.depth.fill(f32::INFINITY);
            }
        }
        let gpu_meshes = meshes.is_some();
        let vp = camera.view_proj(self.width as f32 / self.height as f32);
        #[scratch]
        let skin: Vec<Mat4> = bones
            .iter()
            .zip(&rig.inv_bind)
            .map(|(m, inv)| *m * *inv)
            .collect();
        let light = light_dir(camera);
        let mut skinned = std::mem::take(&mut self.skinned);
        let mut t = Target {
            w: self.width,
            h: self.height,
            color: &mut self.color,
            depth: &mut self.depth,
        };
        // Act zones: a tint just below the ground (so grid lines stay on
        // top), outlined after the rings. A GPU pass has filled them already.
        if !gpu_meshes {
            for (layer, zone) in overlay.zones.iter().enumerate() {
                let tint = zone.tint(overlay);
                for triangle in zone.fill(layer) {
                    t.clipped_triangle(&vp, triangle, tint);
                }
            }
        }
        if overlay.grid {
            for i in -10..=10 {
                let f = i as f32;
                let rgb = if i == 0 {
                    shade(overlay.line, 1.4)
                } else {
                    overlay.line
                };
                t.line(
                    &vp,
                    Vec3::new(f, 0.0, -10.0),
                    Vec3::new(f, 0.0, 10.0),
                    rgb,
                    0.0,
                );
                t.line(
                    &vp,
                    Vec3::new(-10.0, 0.0, f),
                    Vec3::new(10.0, 0.0, f),
                    rgb,
                    0.0,
                );
            }
        }
        for r in &overlay.rings {
            t.circle(&vp, Vec3::ZERO, *r, shade(overlay.line, 1.8));
        }
        let reach = overlay.rings.last().copied().unwrap_or(8.0);
        if overlay.angle_guides {
            for i in 0..8 {
                let a = i as f32 * 45.0;
                let rgb = if i == 0 {
                    shade(overlay.line, 2.6)
                } else {
                    shade(overlay.line, 1.5)
                };
                t.line(
                    &vp,
                    player_position(0.4, a),
                    player_position(reach + 0.3, a),
                    rgb,
                    0.0005,
                );
            }
        }
        for zone in &overlay.zones {
            let edge = shade(overlay.accent, 0.55 + 0.45 * zone.strength.clamp(0.0, 1.0));
            let inner = zone.arc(zone.from.max(0.0), 0.0);
            let outer = zone.arc(zone.to.max(zone.from + 0.1), 0.0);
            for arc in [&inner, &outer] {
                for pair in arc.windows(2) {
                    t.line(&vp, pair[0], pair[1], edge, 0.0006);
                }
            }
            if zone.span() < 360.0 {
                for (a, b) in [
                    (inner[0], outer[0]),
                    (inner[inner.len() - 1], outer[outer.len() - 1]),
                ] {
                    t.line(&vp, a, b, edge, 0.0006);
                }
            }
        }
        if overlay.front_cone {
            let reach = overlay.rings.last().copied().unwrap_or(6.0);
            for a in [-45.0f32, 45.0] {
                t.line(
                    &vp,
                    Vec3::ZERO,
                    player_position(reach, a),
                    shade(overlay.line, 2.2),
                    0.0005,
                );
            }
        }
        if let Some((d, angle)) = overlay.player {
            let feet = player_position(d, angle);
            t.line(&vp, Vec3::ZERO, feet, shade(overlay.accent, 0.6), 0.0005);
            t.circle(&vp, feet, 0.45, overlay.accent);
            let facing = (Vec3::ZERO - feet).normalize_or(Vec3::Z);
            for (a, b, c) in mannequin(feet, facing) {
                let (Some(pa), Some(pb), Some(pc)) =
                    (t.project(&vp, a), t.project(&vp, b), t.project(&vp, c))
                else {
                    continue;
                };
                let n = (b - a).cross(c - a).normalize_or_zero();
                t.triangle(
                    pa,
                    pb,
                    pc,
                    shade(overlay.accent, 0.45 + 0.55 * n.dot(light).abs()),
                );
            }
        }
        for (mesh_index, mesh) in rig.flver.meshes.iter().enumerate() {
            if gpu_meshes || !visible(mesh, overlay) {
                continue;
            }
            skinned.clear();
            skin_into(mesh, &skin, root, &mut skinned);
            #[scratch]
            let projected: Vec<Option<Vec4>> =
                skinned.iter().map(|p| t.project4(&vp, *p)).collect();
            let cutout = is_cutout(&mesh.material, &mesh.mtd);
            let texture = rig
                .textures
                .get(mesh_index)
                .cloned()
                .flatten()
                .filter(|_| overlay.textures);
            for tri in &mesh.triangles {
                let [i, j, k] = tri.map(|i| i as usize);
                let (Some(a), Some(b), Some(c)) = (projected[i], projected[j], projected[k]) else {
                    continue;
                };
                let n = (skinned[j] - skinned[i])
                    .cross(skinned[k] - skinned[i])
                    .normalize_or_zero();
                let shade_k = 0.35 + 0.65 * n.dot(light).abs();
                match &texture {
                    Some(tex) => t.textured(
                        [a, b, c],
                        [
                            mesh.vertices[i].uv,
                            mesh.vertices[j].uv,
                            mesh.vertices[k].uv,
                        ],
                        tex,
                        shade_k * 1.3,
                        cutout,
                    ),
                    None => t.triangle(a.xyz(), b.xyz(), c.xyz(), shade(overlay.model, shade_k)),
                }
            }
        }
        if overlay.skeleton {
            for (i, b) in rig.flver.bones.iter().enumerate() {
                if let Some(p) = usize::try_from(b.parent).ok().filter(|p| *p < bones.len()) {
                    let a = (root * bones[i].w_axis).xyz();
                    let c = (root * bones[p].w_axis).xyz();
                    t.line(&vp, a, c, overlay.accent, 1.0);
                }
            }
        }
        if overlay.dummies {
            for d in &rig.flver.dummies {
                for p in rig.dummies(bones, d.reference_id) {
                    let p = (root * p.extend(1.0)).xyz();
                    t.line(
                        &vp,
                        p - Vec3::X * 0.05,
                        p + Vec3::X * 0.05,
                        [90, 200, 255],
                        1.0,
                    );
                    t.line(
                        &vp,
                        p - Vec3::Y * 0.05,
                        p + Vec3::Y * 0.05,
                        [90, 200, 255],
                        1.0,
                    );
                }
            }
        }
        for hit in &overlay.hitboxes {
            let place = |id: i16| -> Vec<Vec3> {
                rig.dummies(bones, id % 1000)
                    .into_iter()
                    .map(|p| (root * p.extend(1.0)).xyz())
                    .collect()
            };
            let a = place(hit.dmy1);
            let b = if hit.dmy2 >= 0 {
                place(hit.dmy2)
            } else {
                Vec::new()
            };
            if hit.launch > 0.0 {
                for (p, dir) in rig.dummy_frames(bones, hit.dmy1 % 1000) {
                    let p = (root * p.extend(1.0)).xyz();
                    let dir = root.transform_vector3(dir).normalize_or(Vec3::NEG_Z);
                    t.line(&vp, p, p + dir * hit.launch, hit.color, 1.0);
                    t.sphere(&vp, p + dir * hit.launch, hit.radius * 0.5, hit.color);
                }
            }
            for (i, p) in a.iter().enumerate() {
                t.sphere(&vp, *p, hit.radius, hit.color);
                if let Some(q) = b.get(i).or(b.first()) {
                    t.sphere(&vp, *q, hit.radius, hit.color);
                    t.capsule_sides(&vp, *p, *q, hit.radius, hit.color);
                }
            }
        }
        for blast in &overlay.blasts {
            let c = (root * blast.center.extend(1.0)).xyz();
            if let Some(from) = blast.from {
                let a = (root * from.extend(1.0)).xyz();
                t.line(&vp, a, c, shade(blast.color, 0.8), 1.0);
            }
            let r = blast.radius.max(0.08);
            // Where it reaches the ground.
            if c.y.abs() < r {
                let ground = (r * r - c.y * c.y).sqrt();
                if ground > 0.25 && blast.alpha > 0.3 {
                    t.circle(&vp, Vec3::new(c.x, 0.0, c.z), ground, blast.color);
                }
            }
        }
        let draws = EffectDraws::new(overlay, root, vp);
        if !draws.is_empty() && !effects.is_some_and(|pass| pass(t.color, &draws)) {
            for g in &draws.glows {
                t.glow_sphere(&vp, g.center, g.radius, g.color, g.alpha);
            }
            let textures = overlay.sprite_textures.0.clone();
            for q in &draws.quads {
                t.sprite(&vp, q, textures.get(&q.texture));
            }
        }
        // Guide labels last, over everything.
        let scale = ((self.height as f32 / 300.0).round() as usize).max(1);
        let text = [228, 230, 236];
        // In priority order: zones (the act's ranges), rings, angles. A
        // label that would overlap one already drawn is left out, so zooming
        // out thins them instead of piling them up.
        let mut labels: Vec<(Vec3, String, [u8; 3])> = Vec::new();
        // Rings are labeled on the side facing the camera a little to one
        // side (so the enemy doesn't cover them), whole-circle zones as far
        // to the other side.
        let (_, toward) = player_polar(camera.eye());
        for zone in &overlay.zones {
            let span = zone.span();
            let outer = zone.to.max(zone.from + 0.1);
            let label = shade(overlay.accent, 1.35);
            if overlay.distance_labels {
                let mid = zone.start + span / 2.0;
                let at = if span < 360.0 { mid } else { toward - 30.0 };
                labels.push((
                    player_position(outer - 0.45, at),
                    format!("{}–{} m", meters(zone.from.max(0.0)), meters(zone.to)),
                    label,
                ));
            }
            if overlay.angle_guides && span < 360.0 {
                for a in [zone.start, zone.end] {
                    labels.push((
                        player_position(outer + 0.45, a),
                        format!("{}°", a.rem_euclid(360.0).round() as u32),
                        label,
                    ));
                }
            }
        }
        if overlay.distance_labels {
            for r in &overlay.rings {
                labels.push((
                    player_position(r + 0.25, toward + 30.0),
                    format!("{} m", meters(*r)),
                    text,
                ));
            }
        }
        if overlay.angle_guides {
            for i in 0..8 {
                let a = i as f32 * 45.0;
                labels.push((
                    player_position(reach + 0.9, a),
                    format!("{}°", a as u32),
                    text,
                ));
            }
        }
        let mut placed: Vec<[f32; 4]> = Vec::new();
        for (p, label, rgb) in labels {
            let Some(at) = t.project(&vp, p) else {
                continue;
            };
            let (w, h) = (
                (text_columns(&label) * scale) as f32 / 2.0 + 2.0,
                (7 * scale) as f32 / 2.0 + 2.0,
            );
            let rect = [at.x - w, at.y - h, at.x + w, at.y + h];
            if placed
                .iter()
                .any(|r| rect[0] < r[2] && r[0] < rect[2] && rect[1] < r[3] && r[1] < rect[3])
            {
                continue;
            }
            placed.push(rect);
            t.text(at.x, at.y, &label, rgb, overlay.background, scale);
        }
        self.skinned = skinned;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every pixel the full bounding-box test covers lies inside the row span.
    #[test]
    fn row_span_keeps_every_covered_pixel() {
        let (w, h) = (64i64, 48i64);
        let mut seed = 0x2545_f491u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % 2000) as f32 / 10.0 - 70.0
        };
        // Random triangles, plus thin slivers fanning far off screen.
        let mut triangles: Vec<[[f32; 2]; 3]> = (0..400)
            .map(|_| [[next(), next()], [next(), next()], [next(), next()]])
            .collect();
        triangles.push([[32.0, 24.0], [-500.0, 900.0], [-480.0, 905.0]]);
        triangles.push([[0.5, 0.5], [63.5, 0.6], [0.5, 0.7]]);
        for [a, b, c] in triangles {
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if area.abs() < 1e-6 {
                continue;
            }
            let inv = 1.0 / area;
            for y in 0..h {
                let py = y as f32 + 0.5;
                let span = row_span([a, b, c], inv, py, 0, w - 1);
                for x in 0..w {
                    let px = x as f32 + 0.5;
                    let w0 = ((b[0] - px) * (c[1] - py) - (b[1] - py) * (c[0] - px)) * inv;
                    let w1 = ((c[0] - px) * (a[1] - py) - (c[1] - py) * (a[0] - px)) * inv;
                    let w2 = 1.0 - w0 - w1;
                    if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                        let (x0, x1) = span.expect("covered row has a span");
                        assert!((x0..=x1).contains(&x), "{x} outside {x0}..={x1}");
                    }
                }
            }
        }
    }

    /// A zone reaching behind the camera still fills to the screen's edge.
    #[test]
    fn ground_zone_behind_the_camera_still_fills() {
        let zone = GroundZone {
            from: 0.0,
            to: 30.0,
            start: 0.0,
            end: 0.0,
            strength: 1.0,
        };
        let mut camera = Camera::fit((Vec3::splat(-1.0), Vec3::splat(1.0)));
        camera.look_from(Vec3::new(0.0, 1.5, 4.0), Vec3::ZERO);
        let overlay = Overlay {
            zones: vec![zone],
            grid: false,
            rings: Vec::new(),
            front_cone: false,
            background: [0, 0, 0],
            accent: [255, 0, 0],
            ..Overlay::default()
        };
        let mut t = Renderer::new(80, 60);
        let mut target = Target {
            w: t.width,
            h: t.height,
            color: &mut t.color,
            depth: &mut t.depth,
        };
        let vp = camera.view_proj(80.0 / 60.0);
        let tint = zone.tint(&overlay);
        for triangle in zone.fill(0) {
            target.clipped_triangle(&vp, triangle, tint);
        }
        // The bottom row (ground just in front of the camera) is tinted.
        let row = 59 * 80 * 4;
        assert!((0..80).all(|x| t.color[row + x * 4 + 2] == tint[0]));
    }
}
