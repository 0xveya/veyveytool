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
pub use veyveytool_flver::{Flver, Mesh};
use veyveytool_flver::{Vertex, world_matrices};
pub use veyveytool_havok::{Animation, Skeleton};
pub use veyveytool_sfx::{Blend, Sprite};
pub use veyveytool_textures::Texture;

mod rig;
pub use rig::{BoneTurn, Posing, Rig, root_motion};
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
    /// How far the grid goes in every direction, in meters. It always covers the rings and
    /// goes around the enemy.
    pub floor: f32,
    /// Active attack hitboxes (DSAnimStudio-style): spheres or capsules
    /// between dummy polys.
    pub hitboxes: Vec<HitShape>,
    /// Bullets in flight and their explosions.
    pub blasts: Vec<Blast>,
    /// What a weapon just went over.
    pub trail: Trail,
    /// Bodies and hitboxes that aren't parts of the model.
    pub figures: Vec<Figure>,
    /// The model once more in another pose.
    pub ghost: Option<Ghost>,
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

impl Overlay {
    /// How far the angle guides reach, in meters: the outermost ring.
    fn guide_reach(&self) -> f32 {
        self.rings.last().copied().unwrap_or(8.0)
    }

    /// The same model with nothing around it.
    pub fn bare(&self) -> Self {
        Self {
            rings: Vec::new(),
            front_cone: false,
            grid: false,
            masks: self.masks.clone(),
            textures: self.textures,
            effects: self.effects,
            ..Self::default()
        }
    }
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
            floor: 10.0,
            masks: Vec::new(),
            hitboxes: Vec::new(),
            blasts: Vec::new(),
            trail: Trail::default(),
            figures: Vec::new(),
            ghost: None,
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

impl Blast {
    /// Whether it is still there and isn't only fading.
    pub fn is_there(&self) -> bool {
        self.alpha >= 1.
    }
}

/// Something made of capsules.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub color: [u8; 3],
    /// Whether it has a surface that hides what is behind it. Otherwise only its outlines are
    /// drawn, over the model.
    pub is_solid: bool,
    /// The two ends of each capsule in the world, not the model's space, and its radius.
    pub parts: Vec<([Vec3; 2], f32)>,
}

/// The model in another pose, see-through and all in one color. What is in front of it hides
/// it, and it hides nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct Ghost {
    /// Like those in [`Scene::bones`].
    pub bones: Arc<Vec<Mat4>>,
    pub root: Mat4,
    pub color: [u8; 3],
}

impl Ghost {
    /// How much of its color it has.
    const STRENGTH: f32 = 0.6;

    /// A scene with nothing but the ghost, as [`MeshPass::ghost`] needs it. `overlay` is
    /// [`Overlay::bare`].
    pub fn scene<'a>(
        &'a self,
        rig: &'a Rig,
        camera: &'a Camera,
        overlay: &'a Overlay,
    ) -> Scene<'a> {
        /// It is this many meters farther away, so that it doesn't flicker through the model
        /// where both are at the same place.
        const BEHIND: f32 = 0.05;
        // The view mirrors Z.
        let away = (camera.target - camera.eye()) * Vec3::new(1.0, 1.0, -1.0);
        let behind = Mat4::from_translation(away.normalize_or_zero() * BEHIND);
        Scene {
            rig,
            bones: &self.bones,
            root: behind * self.root,
            camera,
            overlay,
        }
    }
}

/// The surface that something went over, tinted wherever nothing is in front of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trail {
    pub color: [u8; 3],
    /// The corners of each part, one after the other around it, and how much of the color
    /// it has (0–1). They are in the world, not the model's space. Where parts overlap, the
    /// strongest one counts.
    pub parts: Vec<([Vec3; 4], f32)>,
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

mod labels;
mod raster;
mod renderer;
pub use renderer::{MeshPass, Renderer, Scene, shrink};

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

/// Meshes that are effects rather than the body (`c2120_Arts_Petal`).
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
    out.extend(mesh.vertices.iter().map(|v| skinned(v, skin, root)));
}

fn skinned(v: &Vertex, skin: &[Mat4], root: Mat4) -> Vec3 {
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
}

/// The light direction the renderer shades with for `camera`.
pub fn light_dir(camera: &Camera) -> Vec3 {
    let light = (camera.eye() - camera.target).normalize_or_zero() * Vec3::new(1.0, 1.0, -1.0);
    (light + Vec3::new(0.3, 0.8, 0.2)).normalize_or_zero()
}

pub fn shade(rgb: [u8; 3], k: f32) -> [u8; 3] {
    rgb.map(|c| (c as f32 * k).clamp(0.0, 255.0) as u8)
}

#[cfg(test)]
mod tests {
    use super::raster::row_span;
    use super::renderer::Target;
    use super::{
        Arc, Camera, Flver, Ghost, GroundZone, Mat4, Mesh, Overlay, Renderer, Rig, Trail, Vec3,
    };

    /// A narrow view still shows what is at the sides of a wide one.
    #[test]
    fn a_narrow_view_cuts_nothing_off_at_the_sides() {
        let camera = Camera::fit((Vec3::splat(-1.0), Vec3::splat(1.0)));
        assert_eq!(camera.shown_in(1600.0, 900.0), camera);
        let side = |width: f32, height: f32| {
            let shown = camera.shown_in(width, height);
            let at = shown.view_proj(width / height).project_point3(Vec3::ZERO);
            assert!(at.x.abs() < 1.0, "{width} x {height}: {at}");
            at.x
        };
        assert!((side(300.0, 900.0) - side(125.0, 100.0)).abs() < 1e-3);
    }

    /// The whole attack is in view, and as near as that allows.
    #[test]
    fn a_framed_view_just_fits_everything() {
        // A tall body and a swing that reaches far to its front and left.
        let points = [
            [-1.0, 0.0, 0.0],
            [1.0, 5.0, 0.5],
            [6.0, 1.0, -9.0],
            [0.0, 7.0, -3.0],
        ];
        let points = points.map(Vec3::from_array);
        let camera = Camera::fit((Vec3::splat(-1.0), Vec3::splat(1.0)));
        let framed = camera.framing(points, 4.0 / 3.0);
        assert_eq!((framed.yaw, framed.pitch), (camera.yaw, camera.pitch));
        let view = framed.view_proj(4.0 / 3.0);
        let seen = points.map(|point| view.project_point3(point));
        let widest = seen.map(|at| at.x.abs()).into_iter().fold(0.0, f32::max);
        let highest = seen.map(|at| at.y.abs()).into_iter().fold(0.0, f32::max);
        assert!((widest.max(highest) - 1.0).abs() < 1e-3, "{seen:?}");
    }

    /// Parts that overlap don't add up, and what is in front of them hides them.
    #[test]
    fn a_trail_is_as_strong_as_its_strongest_part() {
        let square = |z: f32| {
            [[-1.0, 0.0], [1.0, 0.0], [1.0, 2.0], [-1.0, 2.0]].map(|[x, y]| Vec3::new(x, y, z))
        };
        let mut wall = Mesh {
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            ..Mesh::default()
        };
        wall.vertices.resize_with(4, Default::default);
        // It covers the right half of what the camera sees of the trail.
        for (vertex, corner) in wall.vertices.iter_mut().zip(square(1.0)) {
            vertex.position = Vec3::new(corner.x.max(0.0), corner.y, corner.z);
        }
        let flver = Flver {
            version: 0x20010,
            bones: Vec::new(),
            dummies: Vec::new(),
            meshes: vec![wall],
            bounds: (Vec3::splat(-1.0), Vec3::splat(2.0)),
        };
        let mut camera = Camera::fit((Vec3::splat(-1.0), Vec3::splat(1.0)));
        camera.look_from(Vec3::new(0.0, 1.0, 5.0), Vec3::Y);
        let overlay = Overlay {
            trail: Trail {
                color: [255, 0, 0],
                parts: vec![(square(0.0), 0.5), (square(-0.1), 0.2)],
            },
            grid: false,
            rings: Vec::new(),
            front_cone: false,
            background: [0, 0, 0],
            model: [0, 0, 200],
            ..Overlay::default()
        };
        let mut renderer = Renderer::new(60, 60);
        renderer.draw(
            &Rig::new(flver, None),
            &[],
            Mat4::IDENTITY,
            &camera,
            &overlay,
        );
        let red = |x: f32| {
            let at = camera.view_proj(1.0).project_point3(Vec3::new(x, 1.0, 0.0));
            let at = ((at.x + 1.0) * 30.0) as usize;
            renderer.color[(30 * 60 + at) * 4 + 2]
        };
        assert_eq!((red(-0.5), red(0.5)), (128, 0));
    }

    #[test]
    fn a_ghost_shows_where_nothing_is_in_front_of_it() {
        let mut wall = Mesh {
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            ..Mesh::default()
        };
        wall.vertices.resize_with(4, Default::default);
        let corners = [[-1.0, 0.0], [1.0, 0.0], [1.0, 2.0], [-1.0, 2.0]];
        for (vertex, [x, y]) in wall.vertices.iter_mut().zip(corners) {
            vertex.position = Vec3::new(x, y, 0.0);
        }
        let flver = Flver {
            version: 0x20010,
            bones: Vec::new(),
            dummies: Vec::new(),
            meshes: vec![wall],
            bounds: (Vec3::splat(-1.0), Vec3::splat(2.0)),
        };
        let rig = Rig::new(flver, None);
        let mut camera = Camera::fit((Vec3::splat(-1.0), Vec3::splat(1.0)));
        camera.look_from(Vec3::new(0.0, 1.0, 9.0), Vec3::Y);
        let mut renderer = Renderer::new(60, 60);
        let mut middle = |ghost: Option<Vec3>| {
            let overlay = Overlay {
                grid: false,
                rings: Vec::new(),
                front_cone: false,
                background: [0; 3],
                model: [200, 0, 0],
                ghost: ghost.map(|place| Ghost {
                    bones: Arc::default(),
                    root: Mat4::from_translation(place),
                    color: [0, 0, 200],
                }),
                ..Overlay::default()
            };
            renderer.draw(&rig, &[], Mat4::IDENTITY, &camera, &overlay);
            let pixel = (30 * 60 + 30) * 4;
            [2, 0].map(|color| renderer.color[pixel + color])
        };
        let alone = middle(None);
        assert_eq!(alone[1], 0);
        // The camera is at 9 m and looks at the model from there, so this is behind it.
        assert_eq!(middle(Some(Vec3::NEG_Z)), alone);
        // It doesn't flicker through the model at the same place.
        assert_eq!(middle(Some(Vec3::ZERO)), alone);
        let [red, blue] = middle(Some(Vec3::Z));
        assert!(blue > 0 && 0 < red && red < alone[0], "{red} {blue}");
    }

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

    /// A line from in front of the camera to behind it goes to the screen's
    /// edge, without gaps.
    #[test]
    fn a_line_past_the_camera_is_drawn_up_to_the_edge() {
        let mut camera = Camera::fit((Vec3::splat(-1.0), Vec3::splat(1.0)));
        camera.look_from(Vec3::new(0.0, 1.5, 4.0), Vec3::ZERO);
        let mut t = Renderer::new(80, 60);
        let mut target = Target {
            w: t.width,
            h: t.height,
            color: &mut t.color,
            depth: &mut t.depth,
        };
        target.color.fill(0);
        target.depth.fill(f32::MAX);
        let vp = camera.view_proj(80.0 / 60.0);
        let (ahead, behind) = (Vec3::ZERO, Vec3::new(0.0, 0.0, 30.0));
        target.line(&vp, ahead, behind, [255, 0, 0], 0.0);
        for y in 32..60 {
            let row = &t.color[y * 80 * 4..(y + 1) * 80 * 4];
            assert!(row.chunks(4).any(|pixel| pixel[2] == 255), "row {y}");
        }
    }
}
