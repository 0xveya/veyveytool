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

mod rig;
pub use rig::{Rig, root_motion};
mod camera;
pub use camera::{Camera, View};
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

mod raster;
#[cfg(test)]
use raster::row_span;
use raster::{meters, text_columns};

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
