//! The CPU frame: ground guides, stand-in player, model, bones, hitboxes,
//! effects and labels, drawn in that order with one depth test.
use super::labels::{Occupied, guide_labels};
use super::{
    Camera, EffectDraws, EffectPass, Overlay, Rig, is_cutout, light_dir, player_polar,
    player_position, shade, skin_into, visible,
};
use glam::{Mat4, Vec3, Vec4Swizzles};
use veyveytool_arena::{Arena, CollectIn as _, scratch_frame};

/// What one frame shows.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub rig: &'a Rig,
    /// The pose, from [`Rig::bones_at`].
    pub bones: &'a [Mat4],
    /// Where the posed model stands.
    pub root: Mat4,
    pub camera: &'a Camera,
    pub overlay: &'a Overlay,
}

/// The model's meshes already rasterized elsewhere (a GPU pass) at the
/// renderer's size, act zone fills included ([`super::GroundZone::fill`]).
#[derive(Clone, Copy)]
pub struct MeshPass<'a> {
    /// BGRA, background included.
    pub color: &'a [u8],
    /// NDC z, `INFINITY` where empty.
    pub depth: &'a [f32],
    /// The color and depth of [`Ghost::scene`](super::Ghost::scene), if there is a ghost.
    pub ghost: Option<(&'a [u8], &'a [f32])>,
}

pub struct Renderer {
    pub width: usize,
    pub height: usize,
    /// BGRA, row-major.
    pub color: Vec<u8>,
    pub(super) depth: Vec<f32>,
    skinned: Vec<Vec3>,
}

pub(super) struct Target<'a> {
    pub w: usize,
    pub h: usize,
    pub color: &'a mut [u8],
    pub depth: &'a mut [f32],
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
        let scene = Scene {
            rig,
            bones,
            root,
            camera,
            overlay,
        };
        self.render(&scene, None, None);
    }

    /// Like [`Renderer::draw`] over a finished mesh pass. The grid, rings,
    /// zone outlines, stand-in player, bones, dummies and hitboxes are drawn
    /// on top with the same depth test, so the result matches the CPU path.
    pub fn draw_over(&mut self, scene: &Scene, meshes: MeshPass) {
        self.render(scene, Some(meshes), None);
    }

    /// Like [`Renderer::draw_over`], with the effects composited by `effects`
    /// (a GPU pass) unless it returns false.
    pub fn draw_over_with(&mut self, scene: &Scene, meshes: MeshPass, effects: EffectPass) {
        self.render(scene, Some(meshes), Some(effects));
    }

    fn render(&mut self, scene: &Scene, meshes: Option<MeshPass>, effects: Option<EffectPass>) {
        self.begin(scene.overlay.background, meshes);
        let light = light_dir(scene.camera);
        let drawn = match (meshes, &scene.overlay.ghost) {
            (None, Some(ghost)) => {
                let mut alone = Self::new(self.width, self.height);
                let bare = scene.overlay.bare();
                let ghost = ghost.scene(scene.rig, scene.camera, &bare);
                alone.render(&ghost, None, None);
                Some(alone)
            }
            _ => None,
        };
        let drawn = drawn
            .as_ref()
            .map(|alone| (&alone.color[..], &alone.depth[..]));
        let ghost = drawn.or(meshes.and_then(|meshes| meshes.ghost));
        let mut painter = Painter {
            scene,
            vp: scene
                .camera
                .view_proj(self.width as f32 / self.height as f32),
            target: Target {
                w: self.width,
                h: self.height,
                color: &mut self.color,
                depth: &mut self.depth,
            },
        };
        if meshes.is_none() {
            painter.zone_fills();
        }
        painter.grid_and_rings();
        painter.angle_spokes();
        painter.zone_outlines();
        painter.front_cone();
        painter.stand_in_player(light);
        painter.figures(light);
        if meshes.is_none() {
            painter.model(light, &mut self.skinned);
        }
        painter.skeleton();
        painter.dummies();
        painter.trail();
        if let (Some(ghost), Some(picture)) = (&scene.overlay.ghost, ghost) {
            painter.target.haunt(ghost.color, picture);
        }
        painter.hitboxes();
        painter.blasts();
        painter.effects(effects);
        painter.labels();
    }

    /// Starts the frame from the mesh pass, or from the bare background.
    fn begin(&mut self, background: [u8; 3], meshes: Option<MeshPass>) {
        match meshes {
            Some(pass)
                if pass.color.len() == self.color.len() && pass.depth.len() == self.depth.len() =>
            {
                self.color.copy_from_slice(pass.color);
                self.depth.copy_from_slice(pass.depth);
            }
            _ => {
                let [r, g, b] = background;
                for px in self.color.chunks_exact_mut(4) {
                    px.copy_from_slice(&[b, g, r, 255]);
                }
                self.depth.fill(f32::INFINITY);
            }
        }
    }
}

/// The corners of the floor in meters: as far around the middle as it has to `reach`, and
/// below the model wherever its attack takes it. In steps, so it doesn't grow line by line.
fn floor(model: Vec3, reach: f32) -> ([i32; 2], [i32; 2]) {
    const STEP: f32 = 5.0;
    const AROUND: f32 = 7.0;
    const FARTHEST: f32 = 60.0;
    let sides = |at: f32| {
        let low = (at - AROUND).min(-reach).max(-FARTHEST);
        let high = (at + AROUND).max(reach).min(FARTHEST);
        let step = |meters: f32| (meters * STEP) as i32;
        (step((low / STEP).floor()), step((high / STEP).ceil()))
    };
    let ((left, right), (back, front)) = (sides(model.x), sides(model.z));
    ([left, back], [right, front])
}

/// Draws the parts of one frame into its target.
struct Painter<'a> {
    scene: &'a Scene<'a>,
    vp: Mat4,
    target: Target<'a>,
}

impl Painter<'_> {
    fn line(&mut self, a: Vec3, b: Vec3, rgb: [u8; 3], bias: f32) {
        self.target.line(&self.vp, a, b, rgb, bias);
    }

    /// Act zones: a tint just below the ground, so grid lines stay on top.
    fn zone_fills(&mut self) {
        let overlay = self.scene.overlay;
        for (layer, zone) in overlay.zones.iter().enumerate() {
            let tint = zone.tint(overlay);
            for triangle in zone.fill(layer) {
                self.target.clipped_triangle(&self.vp, triangle, tint);
            }
        }
    }

    fn grid_and_rings(&mut self) {
        let overlay = self.scene.overlay;
        if overlay.grid {
            let reach = overlay.guide_reach().max(overlay.floor);
            let (low, high) = floor(self.scene.root.w_axis.xyz(), reach);
            let color = |i: i32| match i {
                0 => shade(overlay.line, 1.4),
                _ => overlay.line,
            };
            let at = |x: i32, z: i32| Vec3::new(x as f32, 0.0, z as f32);
            for x in low[0]..=high[0] {
                self.line(at(x, low[1]), at(x, high[1]), color(x), 0.0);
            }
            for z in low[1]..=high[1] {
                self.line(at(low[0], z), at(high[0], z), color(z), 0.0);
            }
        }
        for r in &overlay.rings {
            self.target
                .circle(&self.vp, Vec3::ZERO, *r, shade(overlay.line, 1.8));
        }
    }

    fn angle_spokes(&mut self) {
        let overlay = self.scene.overlay;
        if !overlay.angle_guides {
            return;
        }
        let reach = overlay.guide_reach();
        for i in 0..8 {
            let a = i as f32 * 45.0;
            let rgb = if i == 0 {
                shade(overlay.line, 2.6)
            } else {
                shade(overlay.line, 1.5)
            };
            self.line(
                player_position(0.4, a),
                player_position(reach + 0.3, a),
                rgb,
                0.0005,
            );
        }
    }

    fn zone_outlines(&mut self) {
        let overlay = self.scene.overlay;
        for zone in &overlay.zones {
            let edge = shade(overlay.accent, 0.55 + 0.45 * zone.strength.clamp(0.0, 1.0));
            let inner = zone.arc(zone.from.max(0.0), 0.0);
            let outer = zone.arc(zone.to.max(zone.from + 0.1), 0.0);
            for arc in [&inner, &outer] {
                for pair in arc.windows(2) {
                    self.line(pair[0], pair[1], edge, 0.0006);
                }
            }
            if zone.span() < 360.0 {
                for (a, b) in [
                    (inner[0], outer[0]),
                    (inner[inner.len() - 1], outer[outer.len() - 1]),
                ] {
                    self.line(a, b, edge, 0.0006);
                }
            }
        }
    }

    fn front_cone(&mut self) {
        let overlay = self.scene.overlay;
        if !overlay.front_cone {
            return;
        }
        let reach = overlay.rings.last().copied().unwrap_or(6.0);
        for a in [-45.0f32, 45.0] {
            self.line(
                Vec3::ZERO,
                player_position(reach, a),
                shade(overlay.line, 2.2),
                0.0005,
            );
        }
    }

    fn stand_in_player(&mut self, light: Vec3) {
        let overlay = self.scene.overlay;
        let Some((distance, angle)) = overlay.player else {
            return;
        };
        let feet = player_position(distance, angle);
        self.line(Vec3::ZERO, feet, shade(overlay.accent, 0.6), 0.0005);
        let t = &mut self.target;
        t.circle(&self.vp, feet, 0.45, overlay.accent);
        let facing = (Vec3::ZERO - feet).normalize_or(Vec3::Z);
        for (a, b, c) in mannequin(feet, facing) {
            let (Some(pa), Some(pb), Some(pc)) = (
                t.project(&self.vp, a),
                t.project(&self.vp, b),
                t.project(&self.vp, c),
            ) else {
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

    fn figures(&mut self, light: Vec3) {
        let (t, vp) = (&mut self.target, &self.vp);
        for figure in &self.scene.overlay.figures {
            for (ends @ [from, to], radius) in &figure.parts {
                if !figure.is_solid {
                    t.sphere(vp, *from, *radius, figure.color);
                    if from != to {
                        t.sphere(vp, *to, *radius, figure.color);
                        t.capsule_sides(vp, *from, *to, *radius, figure.color);
                    }
                    continue;
                }
                for (corners, normal) in capsule(*ends, *radius) {
                    let color = shade(figure.color, 0.45 + 0.55 * normal.dot(light).max(0.0));
                    let [Some(a), Some(b), Some(c), Some(d)] =
                        corners.map(|corner| t.project(vp, corner))
                    else {
                        continue;
                    };
                    t.triangle(a, b, c, color);
                    t.triangle(a, c, d, color);
                }
            }
        }
    }

    /// The model's visible meshes; `skinned` is scratch kept between frames.
    fn model(&mut self, light: Vec3, skinned: &mut Vec<Vec3>) {
        scratch_frame(|arena| self.model_in(light, skinned, arena));
    }

    fn model_in(&mut self, light: Vec3, skinned: &mut Vec<Vec3>, arena: &Arena) {
        let Scene {
            rig,
            bones,
            root,
            overlay,
            ..
        } = *self.scene;
        let (t, vp) = (&mut self.target, self.vp);
        let skin = bones
            .iter()
            .zip(&rig.inv_bind)
            .map(|(m, inv)| *m * *inv)
            .collect_in(arena);
        for (mesh_index, mesh) in rig.flver.meshes.iter().enumerate() {
            if !visible(mesh, overlay) {
                continue;
            }
            skinned.clear();
            skin_into(mesh, &skin, root, skinned);
            let projected = skinned
                .iter()
                .map(|p| t.project4(&vp, *p))
                .collect_in(arena);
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
                        shade_k * rig.light,
                        cutout,
                    ),
                    None => t.triangle(a.xyz(), b.xyz(), c.xyz(), shade(overlay.model, shade_k)),
                }
            }
        }
    }

    fn skeleton(&mut self) {
        let Scene {
            rig,
            bones,
            root,
            overlay,
            ..
        } = *self.scene;
        if !overlay.skeleton {
            return;
        }
        for (i, b) in rig.flver.bones.iter().enumerate() {
            if let Some(p) = usize::try_from(b.parent).ok().filter(|p| *p < bones.len()) {
                let a = (root * bones[i].w_axis).xyz();
                let c = (root * bones[p].w_axis).xyz();
                self.line(a, c, overlay.accent, 1.0);
            }
        }
    }

    fn dummies(&mut self) {
        let Scene {
            rig,
            bones,
            root,
            overlay,
            ..
        } = *self.scene;
        if !overlay.dummies {
            return;
        }
        for p in rig.all_dummies(bones) {
            let p = (root * p.extend(1.0)).xyz();
            for half in [Vec3::X * 0.05, Vec3::Y * 0.05] {
                self.line(p - half, p + half, [90, 200, 255], 1.0);
            }
        }
    }

    /// What a weapon went over, without covering what is behind it.
    fn trail(&mut self) {
        let super::Trail { color, parts } = &self.scene.overlay.trail;
        if parts.is_empty() {
            return;
        }
        let mut strengths = vec![0.0; self.target.depth.len()];
        for (corners, strength) in parts {
            let corners = corners.map(|corner| self.target.project(&self.vp, corner));
            let [Some(a), Some(b), Some(c), Some(d)] = corners else {
                continue;
            };
            for triangle in [[a, b, c], [a, c, d]] {
                (self.target).cover(triangle, *strength, &mut strengths);
            }
        }
        self.target.tint(*color, &strengths);
    }

    fn hitboxes(&mut self) {
        let Scene {
            rig,
            bones,
            root,
            overlay,
            ..
        } = *self.scene;
        let place = |id: i16| -> Vec<Vec3> {
            rig.dummies(bones, id % 1000)
                .into_iter()
                .map(|p| (root * p.extend(1.0)).xyz())
                .collect()
        };
        let (t, vp) = (&mut self.target, &self.vp);
        for hit in &overlay.hitboxes {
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
                    t.line(vp, p, p + dir * hit.launch, hit.color, 1.0);
                    t.sphere(vp, p + dir * hit.launch, hit.radius * 0.5, hit.color);
                }
            }
            for (i, p) in a.iter().enumerate() {
                t.sphere(vp, *p, hit.radius, hit.color);
                if let Some(q) = b.get(i).or(b.first()) {
                    t.sphere(vp, *q, hit.radius, hit.color);
                    t.capsule_sides(vp, *p, *q, hit.radius, hit.color);
                }
            }
        }
    }

    /// Projectile trails and where explosions reach the ground.
    fn blasts(&mut self) {
        let Scene { root, overlay, .. } = *self.scene;
        for blast in &overlay.blasts {
            let c = (root * blast.center.extend(1.0)).xyz();
            if let Some(from) = blast.from {
                let a = (root * from.extend(1.0)).xyz();
                self.line(a, c, shade(blast.color, 0.8), 1.0);
            }
            let r = blast.radius.max(0.08);
            if c.y.abs() < r {
                let ground = (r * r - c.y * c.y).sqrt();
                if ground > 0.25 && blast.alpha > 0.3 {
                    let center = Vec3::new(c.x, 0.0, c.z);
                    self.target.circle(&self.vp, center, ground, blast.color);
                }
            }
        }
    }

    /// Glows and particles, by `pass` or, without one or when it fails, here.
    fn effects(&mut self, pass: Option<EffectPass>) {
        let Scene { root, overlay, .. } = *self.scene;
        let (t, vp) = (&mut self.target, &self.vp);
        let draws = EffectDraws::new(overlay, root, *vp);
        if draws.is_empty() || pass.is_some_and(|pass| pass(t.color, &draws)) {
            return;
        }
        for g in &draws.glows {
            t.glow_sphere(vp, g.center, g.radius, g.color, g.alpha);
        }
        for q in &draws.quads {
            t.sprite(vp, q, overlay.sprite_textures.0.get(&q.texture));
        }
    }

    /// Guide labels, over everything. A label that would overlap one already
    /// drawn is left out, so zooming out thins them instead of piling them up.
    fn labels(&mut self) {
        let Scene {
            camera, overlay, ..
        } = *self.scene;
        let t = &mut self.target;
        let scale = ((t.h as f32 / 300.0).round() as usize).max(1);
        let (_, toward) = player_polar(camera.eye());
        let mut occupied = Occupied::default();
        for label in guide_labels(overlay, toward) {
            let Some(at) = t.project(&self.vp, label.at) else {
                continue;
            };
            if occupied.claim(at.x, at.y, &label.text, scale) {
                t.text(
                    at.x,
                    at.y,
                    &label.text,
                    label.rgb,
                    overlay.background,
                    scale,
                );
            }
        }
    }
}

/// The surface of a capsule in four-sided pieces, each with the direction it faces.
fn capsule([from, to]: [Vec3; 2], radius: f32) -> impl Iterator<Item = ([Vec3; 4], Vec3)> {
    use std::f32::consts::{FRAC_PI_2, TAU};
    /// Pieces around it, and from the edge of each round end to its tip.
    const AROUND: usize = 12;
    const UP: usize = 3;
    let axis = (to - from).normalize_or(Vec3::Y);
    let side = axis.any_orthonormal_vector();
    let other = axis.cross(side);
    // Each ring is around one of the ends: how far along the axis, and how wide.
    let rings = (0..=2 * UP + 1).map(move |ring| {
        let (end, step) = match ring <= UP {
            true => (from, ring as f32 - UP as f32),
            false => (to, (ring - UP - 1) as f32),
        };
        let (along, wide) = (step / UP as f32 * FRAC_PI_2).sin_cos();
        (end + axis * along * radius, along, wide)
    });
    let rings: Vec<(Vec3, f32, f32)> = rings.collect();
    (0..2 * UP + 1).flat_map(move |ring| {
        let (low, high) = (rings[ring], rings[ring + 1]);
        (0..AROUND).map(move |nth| {
            let out = |nth: f32| {
                let (sin, cos) = (nth / AROUND as f32 * TAU).sin_cos();
                side * cos + other * sin
            };
            let [here, next] = [nth, nth + 1].map(|nth| out(nth as f32));
            let at = |(middle, _, wide): (Vec3, f32, f32), out: Vec3| middle + out * wide * radius;
            let corners = [at(low, here), at(low, next), at(high, next), at(high, here)];
            let normal = out(nth as f32 + 0.5) * (low.2 + high.2) + axis * (low.1 + high.1);
            (corners, normal.normalize_or(axis))
        })
    })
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

/// The picture with each square of `samples` by `samples` pixels as one, and its size.
pub fn shrink(pixels: &[u8], [width, height]: [usize; 2], samples: usize) -> ([usize; 2], Vec<u8>) {
    if samples < 2 {
        return ([width, height], pixels.to_vec());
    }
    let size = [width / samples, height / samples];
    let mut out = Vec::with_capacity(size[0] * size[1] * 4);
    let mut sums = vec![0_u16; width * 4];
    let all = (samples * samples) as u16;
    for rows in pixels.chunks_exact(width * 4 * samples) {
        // Down first and then across, which is much faster than square by square.
        sums.fill(0);
        for row in rows.chunks_exact(width * 4) {
            for (sum, value) in sums.iter_mut().zip(row) {
                *sum += u16::from(*value);
            }
        }
        for square in sums.as_chunks::<4>().0.chunks_exact(samples) {
            let mut one = [0; 4];
            for pixel in square {
                for (sum, value) in one.iter_mut().zip(pixel) {
                    *sum += value;
                }
            }
            out.extend_from_slice(&one.map(|sum| (sum / all) as u8));
        }
    }
    (size, out)
}

#[cfg(test)]
mod tests {
    use super::{capsule, shrink};
    use glam::Vec3;

    #[test]
    fn a_capsule_is_round_and_closed() {
        let ends = [Vec3::new(1., 2., 3.), Vec3::new(1., 6., 0.)];
        let radius = 0.5;
        // Where the line between its ends is closest.
        let middle = |at: Vec3| {
            let along = ends[1] - ends[0];
            let part = (at - ends[0]).dot(along) / along.length_squared();
            ends[0] + along * part.clamp(0., 1.)
        };
        let axis = (ends[1] - ends[0]).normalize();
        let mut reach = (f32::MAX, f32::MIN);
        for (corners, faces) in capsule(ends, radius) {
            for corner in corners {
                assert!((corner.distance(middle(corner)) - radius).abs() < 1e-4);
                let along = (corner - ends[0]).dot(axis);
                reach = (reach.0.min(along), reach.1.max(along));
            }
            let center = corners.iter().sum::<Vec3>() / 4.;
            assert!(faces.dot((center - middle(center)).normalize()) > 0.95);
        }
        // The ends are 5 apart, and each tip is further out by the radius.
        assert!((reach.0 + 0.5).abs() < 1e-4 && (reach.1 - 5.5).abs() < 1e-4);
        // Something round has no axis.
        for (corners, _) in capsule([Vec3::ONE; 2], radius) {
            assert!((corners[0].distance(Vec3::ONE) - radius).abs() < 1e-4);
        }
    }

    #[test]
    fn each_square_becomes_its_average() {
        // Five wide, so the last column is no whole square.
        let row = |reds: [u8; 5]| reds.map(|red| [red, 0, 0, 255]).concat();
        let pixels = [
            row([0, 100, 10, 10, 99]),
            row([100, 200, 10, 30, 99]),
            row([255, 255, 0, 0, 99]),
            row([255, 255, 0, 0, 99]),
        ];
        let (size, small) = shrink(&pixels.concat(), [5, 4], 2);
        assert_eq!(size, [2, 2]);
        let small = small.as_chunks::<4>().0;
        assert_eq!(small, [100, 15, 255, 0].map(|red| [red, 0, 0, 255]));
    }
}
