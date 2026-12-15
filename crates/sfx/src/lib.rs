//! Elden Ring effects (FXR) played back at a moment: nodes become active
//! after their delay, emitters emit particles over time, particles move
//! (speed, acceleration, gravity) and are drawn as textured sprites with the
//! sizes, colors and blend modes their appearance gives them. Playback is
//! stateless and seeded, so any moment can be shown directly (scrubbing,
//! GIF frames) and always looks the same.
//!
//! Covered: Basic, NodeEmitter, level-of-detail and proxy nodes; static,
//! random, translating and spinning node transforms; one-time, periodic and
//! equal-distance emitters; point, disk, rectangle, sphere, box and cylinder
//! shapes; circular, elliptical and rectangular spread; particle speed and
//! acceleration with gravity; PointSprite, BillboardEx,
//! MultiTextureBillboardEx, QuadLine/Line and Tracer (as stretched sprites)
//! and point lights (as a soft glow). Models, distortion and GPU particle
//! systems are left out.
use glam::{EulerRot, Mat3, Mat4, Quat, Vec3, Vec4};
use std::sync::Arc;
use veyveytool_arena::{Arena, ArenaVec, scratch_frame};
use veyveytool_fxr::{Action, Arg, Function, Fxr, Node, Property, node, unit};

/// How a sprite mixes with what is behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Alpha,
    Add,
    Subtract,
    Multiply,
}

/// One particle to draw: a textured quad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    /// In the space of the transform the effect was played with.
    pub center: Vec3,
    /// Width and height in meters.
    pub size: [f32; 2],
    /// Radians around the facing axis.
    pub rotation: f32,
    /// Linear RGBA; RGB may go above 1 (bright effects).
    pub color: [f32; 4],
    /// Texture id (`s{id:05}_a`), 0 for a plain soft dot.
    pub texture: i32,
    pub blend: Blend,
    /// Texture rectangle: u0, v0, u1, v1 (sprite sheets).
    pub uv: [f32; 4],
    /// `None` faces the camera; otherwise the quad's right and up axes.
    pub plane: Option<[Vec3; 2]>,
}

/// What playback needs from outside.
pub struct Context<'a> {
    /// Effects other effects reference (proxy nodes).
    pub resolve: &'a dyn Fn(i32) -> Option<Arc<Fxr>>,
    /// Where the effect is (its dummy poly), `t` seconds after it started.
    pub transform: &'a dyn Fn(f32) -> Mat4,
    /// Seconds after which emitters stop (the effect is being ended);
    /// particles already out play out. `f32::INFINITY` for never.
    pub stop: f32,
    /// Stop after this many sprites.
    pub limit: usize,
}

/// The sprites of `fxr`, `age` seconds after it started.
pub fn play(fxr: &Fxr, age: f32, ctx: &Context, seed: u32, out: &mut Vec<Sprite>) {
    if age < 0.0 {
        return;
    }
    let root = Space {
        parent: None,
        offset: 0.0,
        local: Mat4::IDENTITY,
        anim: None,
    };
    scratch_frame(|arena| {
        walk(&fxr.root, age, ctx.stop, &root, ctx, seed, 0, arena, out);
    });
}

/// Every texture id `fxr` draws with, and every effect it references.
pub fn resources(fxr: &Fxr) -> (Vec<i32>, Vec<i32>) {
    fn visit(n: &Node, textures: &mut Vec<i32>, refs: &mut Vec<i32>) {
        if let Some(id) = n.reference() {
            refs.push(id);
        }
        for a in veyveytool_fxr::actions(n) {
            for name in ["texture", "layer1", "layer2", "layer3"] {
                let id = a
                    .property(name)
                    .map(|(p, _)| p.value_at(0.0)[0] as i32)
                    .unwrap_or_else(|| a.int(name, 0));
                if id > 0 && !textures.contains(&id) {
                    textures.push(id);
                }
            }
        }
        for c in &n.nodes {
            visit(c, textures, refs);
        }
    }
    let (mut t, mut r) = (Vec::new(), Vec::new());
    visit(&fxr.root, &mut t, &mut r);
    (t, r)
}

/// A node's coordinate frame as a function of its own active time: the
/// parent's frame (at the matching parent time) times the node's own
/// transform.
struct Space<'a> {
    parent: Option<&'a Space<'a>>,
    /// The parent's time when this node's time is 0.
    offset: f32,
    local: Mat4,
    /// Translation, spin and speed animated over the node's time.
    anim: Option<&'a [&'a Action]>,
}

impl Space<'_> {
    fn at(&self, ctx: &Context, t: f32) -> Mat4 {
        let parent = match self.parent {
            Some(p) => p.at(ctx, t + self.offset),
            None => (ctx.transform)(t + self.offset),
        };
        parent * self.local * self.motion(t)
    }

    fn motion(&self, t: f32) -> Mat4 {
        let Some(actions) = self.anim else {
            return Mat4::IDENTITY;
        };
        let mut m = Mat4::IDENTITY;
        for &a in actions {
            match a.name() {
                "NodeTranslation" => {
                    if let Some((p, _)) = a.property("translation") {
                        let v = p.value_at(t);
                        m *= Mat4::from_translation(Vec3::new(v[0], v[1], v[2]));
                    }
                }
                "NodeSpin" => {
                    let spin = |speed_name: &str, mult_name: &str| {
                        let s = prop(a, speed_name, t, 0, 0.0);
                        let k = prop(a, mult_name, t, 0, 1.0);
                        (s * k * t).to_radians()
                    };
                    m *= Mat4::from_euler(
                        EulerRot::YXZ,
                        spin("angularSpeedY", "angularSpeedMultiplierY"),
                        spin("angularSpeedX", "angularSpeedMultiplierX"),
                        spin("angularSpeedZ", "angularSpeedMultiplierZ"),
                    );
                }
                "NodeSpeed" | "NodeAcceleration" => {
                    let speed = prop(a, "speedZ", 0.0, 0, 0.0);
                    let acc = prop(a, "accelerationZ", t, 0, 0.0);
                    let up = prop(a, "accelerationY", t, 0, 0.0);
                    let z = speed * t + 0.5 * acc * t * t;
                    m *= Mat4::from_translation(Vec3::new(0.0, 0.5 * up * t * t, z));
                }
                _ => {}
            }
        }
        m
    }
}

#[inline]
fn prop(a: &Action, name: &str, at: f32, seed: u32, default: f32) -> f32 {
    a.property(name)
        .map_or(default, |(p, _)| p.scalar(at, seed))
}

#[inline(always)]
fn eval_prop(p: Option<&Property>, at: f32, seed: u32, default: f32) -> f32 {
    p.map_or(default, |p| p.scalar(at, seed))
}

/// The time a property's keyframes are positioned in.
struct Times {
    particle: f32,
    active: f32,
    emission: f32,
}

impl Times {
    #[inline(always)]
    fn of(&self, arg: Arg) -> f32 {
        match arg {
            Arg::ParticleAge => self.particle,
            Arg::ActiveTime => self.active,
            Arg::EmissionTime => self.emission,
            Arg::Constant | Arg::External => 0.0,
        }
    }
}

type PropRef<'a> = Option<(&'a Property, Arg)>;

#[inline(always)]
fn eval(p: PropRef<'_>, times: &Times, seed: u32, default: f32) -> f32 {
    p.map_or(default, |(p, arg)| p.scalar(times.of(arg), seed))
}

#[inline(always)]
fn eval4(p: PropRef<'_>, times: &Times, seed: u32) -> Vec4 {
    p.map_or(Vec4::ONE, |(p, arg)| {
        Vec4::from_array(p.sample(times.of(arg), seed))
    })
}

#[inline]
fn find<'a>(actions: &[&'a Action], names: &[&str]) -> Option<&'a Action> {
    actions.iter().copied().find(|a| names.contains(&a.name()))
}

#[inline(always)]
fn mix(seed: u32, a: u32, b: u32) -> u32 {
    (unit(seed, a, b, 0x5F3759DF) * u32::MAX as f32) as u32 ^ seed.rotate_left(7)
}

#[inline(always)]
fn is_time_constant(p: Option<&Property>) -> bool {
    p.is_none_or(|p| p.function == Function::Constant || p.keyframes.len() <= 1)
}

#[allow(clippy::too_many_arguments)]
fn walk(
    n: &Node,
    time: f32,
    stop: f32,
    parent: &Space,
    ctx: &Context,
    seed: u32,
    depth: usize,
    arena: &Arena,
    out: &mut Vec<Sprite>,
) {
    if depth > 12 || out.len() >= ctx.limit || time < 0.0 {
        return;
    }
    match n.kind {
        node::ROOT => {
            for (i, c) in n.nodes.iter().enumerate() {
                walk(
                    c,
                    time,
                    stop,
                    parent,
                    ctx,
                    mix(seed, i as u32, 1),
                    depth + 1,
                    arena,
                    out,
                );
            }
        }
        node::LEVELS_OF_DETAIL => {
            if let Some(c) = n.nodes.first() {
                walk(c, time, stop, parent, ctx, seed, depth + 1, arena, out);
            }
        }
        node::PROXY => {
            if let Some(fxr) = n.reference().and_then(|id| (ctx.resolve)(id)) {
                walk(
                    &fxr.root,
                    time,
                    stop,
                    parent,
                    ctx,
                    seed,
                    depth + 1,
                    arena,
                    out,
                );
            }
        }
        node::BASIC | node::NODE_EMITTER => {
            basic(n, time, stop, parent, ctx, seed, depth, arena, out)
        }
        _ => {
            for (i, c) in n.nodes.iter().enumerate() {
                walk(
                    c,
                    time,
                    stop,
                    parent,
                    ctx,
                    mix(seed, i as u32, 2),
                    depth + 1,
                    arena,
                    out,
                );
            }
        }
    }
}

/// A node's own transform (offset and rotation in degrees, maybe random).
fn local_transform(actions: &[&Action], seed: u32) -> Mat4 {
    let Some(t) = find(actions, &["StaticNodeTransform", "RandomNodeTransform"]) else {
        return Mat4::IDENTITY;
    };
    let mut offset = Vec3::from(t.vec3("offset"));
    let mut rotation = Vec3::from(t.vec3("rotation"));
    if t.name() == "RandomNodeTransform" {
        let r = |i: u32| unit(seed, 77, i, 0) * 2.0 - 1.0;
        offset += Vec3::from(t.vec3("offsetVariance")) * Vec3::new(r(0), r(1), r(2));
        rotation += Vec3::from(t.vec3("rotationVariance")) * Vec3::new(r(3), r(4), r(5));
    }
    let r = rotation * (std::f32::consts::PI / 180.0);
    Mat4::from_translation(offset) * Mat4::from_euler(EulerRot::YXZ, r.y, r.x, r.z)
}

// ---- Pre-resolved per-node caches ----

#[derive(Clone, Copy)]
enum ShapeKind<'a> {
    None,
    Point {
        direction: i32,
    },
    Disk {
        radius: Option<&'a Property>,
        direction: i32,
    },
    Rectangle {
        size_x: Option<&'a Property>,
        size_y: Option<&'a Property>,
        direction: i32,
    },
    Sphere {
        radius: Option<&'a Property>,
        emit_inside: bool,
    },
    Box {
        size_x: Option<&'a Property>,
        size_y: Option<&'a Property>,
        size_z: Option<&'a Property>,
        direction: i32,
    },
    Cylinder {
        radius: Option<&'a Property>,
        height: Option<&'a Property>,
        emit_inside: bool,
        y_axis: bool,
        direction: i32,
    },
}

#[derive(Clone, Copy)]
enum SpreadKind<'a> {
    None,
    Circular {
        angle: Option<&'a Property>,
    },
    Elliptical {
        angle_x: Option<&'a Property>,
        angle_y: Option<&'a Property>,
    },
    Rectangular {
        angle_x: Option<&'a Property>,
        angle_y: Option<&'a Property>,
    },
}

struct EmitCache<'a> {
    shape: ShapeKind<'a>,
    spread: SpreadKind<'a>,
}

impl<'a> EmitCache<'a> {
    fn new(shape: Option<&'a Action>, spread: Option<&'a Action>) -> Self {
        let shape = match shape {
            None => ShapeKind::None,
            Some(s) => {
                let direction = s.int("direction", 0);
                match s.name() {
                    "DiskEmitterShape" => ShapeKind::Disk {
                        radius: s.property("radius").map(|(p, _)| p),
                        direction,
                    },
                    "RectangleEmitterShape" => ShapeKind::Rectangle {
                        size_x: s.property("sizeX").map(|(p, _)| p),
                        size_y: s.property("sizeY").map(|(p, _)| p),
                        direction,
                    },
                    "SphereEmitterShape" => ShapeKind::Sphere {
                        radius: s.property("radius").map(|(p, _)| p),
                        emit_inside: s.bool("emitInside", true),
                    },
                    "BoxEmitterShape" => ShapeKind::Box {
                        size_x: s.property("sizeX").map(|(p, _)| p),
                        size_y: s.property("sizeY").map(|(p, _)| p),
                        size_z: s.property("sizeZ").map(|(p, _)| p),
                        direction,
                    },
                    "CylinderEmitterShape" => ShapeKind::Cylinder {
                        radius: s.property("radius").map(|(p, _)| p),
                        height: s.property("height").map(|(p, _)| p),
                        emit_inside: s.bool("emitInside", true),
                        y_axis: s.bool("yAxis", true),
                        direction,
                    },
                    _ => ShapeKind::Point { direction },
                }
            }
        };
        let spread = match spread {
            None => SpreadKind::None,
            Some(sp) => match sp.name() {
                "CircularSpread" => SpreadKind::Circular {
                    angle: sp.property("angle").map(|(p, _)| p),
                },
                "RectangularSpread" => SpreadKind::Rectangular {
                    angle_x: sp.property("angleX").map(|(p, _)| p),
                    angle_y: sp.property("angleY").map(|(p, _)| p),
                },
                _ => SpreadKind::Elliptical {
                    angle_x: sp.property("angleX").map(|(p, _)| p),
                    angle_y: sp.property("angleY").map(|(p, _)| p),
                },
            },
        };
        Self { shape, spread }
    }

    #[inline]
    fn sample(&self, active: f32, s: u32) -> (Vec3, Vec3) {
        let r = |i: u32| unit(s, 101, i, 0);
        let signed = |i: u32| r(i) * 2.0 - 1.0;
        let mut start = Vec3::ZERO;
        let mut dir = Vec3::Z;
        let mut override_dir = None;

        match self.shape {
            ShapeKind::None => {}
            ShapeKind::Point { direction } => {
                override_dir = Some(direction);
            }
            ShapeKind::Disk { radius, direction } => {
                let rad = eval_prop(radius, active, s, 1.0);
                let a = r(0) * std::f32::consts::TAU;
                let d = r(1).sqrt() * rad;
                start = Vec3::new(a.cos() * d, a.sin() * d, 0.0);
                override_dir = Some(direction);
            }
            ShapeKind::Rectangle {
                size_x,
                size_y,
                direction,
            } => {
                start = Vec3::new(
                    signed(0) * eval_prop(size_x, active, s, 1.0) * 0.5,
                    signed(1) * eval_prop(size_y, active, s, 1.0) * 0.5,
                    0.0,
                );
                override_dir = Some(direction);
            }
            ShapeKind::Sphere {
                radius,
                emit_inside,
            } => {
                let rad = eval_prop(radius, active, s, 1.0);
                let v = Vec3::new(signed(0), signed(1), signed(2)).normalize_or(Vec3::Y);
                let d = if emit_inside { r(3).cbrt() } else { 1.0 };
                start = v * rad * d;
                dir = v;
            }
            ShapeKind::Box {
                size_x,
                size_y,
                size_z,
                direction,
            } => {
                let size = Vec3::new(
                    eval_prop(size_x, active, s, 1.0),
                    eval_prop(size_y, active, s, 1.0),
                    eval_prop(size_z, active, s, 1.0),
                );
                start = Vec3::new(signed(0), signed(1), signed(2)) * size * 0.5;
                if direction == 0 {
                    dir = [Vec3::X, Vec3::Y, Vec3::Z][(r(4) * 3.0) as usize % 3];
                }
                override_dir = Some(direction);
            }
            ShapeKind::Cylinder {
                radius,
                height,
                emit_inside,
                y_axis,
                direction,
            } => {
                let rad = eval_prop(radius, active, s, 1.0);
                let a = r(0) * std::f32::consts::TAU;
                let d = if emit_inside { r(1).sqrt() } else { 1.0 };
                let h = signed(2) * eval_prop(height, active, s, 1.0) * 0.5;
                let ring = Vec3::new(a.cos(), 0.0, a.sin());
                start = ring * rad * d + Vec3::Y * h;
                dir = ring;
                if !y_axis {
                    start = Vec3::new(start.x, start.z, start.y);
                    dir = Vec3::new(dir.x, dir.z, dir.y);
                }
                override_dir = Some(direction);
            }
        }

        if let Some(direction) = override_dir {
            match direction {
                1 | 4 => dir = Vec3::Y,
                2 | 5 => dir = Vec3::NEG_Y,
                3 | 6 => dir = Vec3::Z,
                _ => {}
            }
        }

        match self.spread {
            SpreadKind::None => {}
            SpreadKind::Circular { angle } => {
                let a = eval_prop(angle, active, s, 30.0);
                let around = r(10) * std::f32::consts::TAU;
                let tilt = r(11).sqrt();
                let (yaw, pitch) = (around.cos() * a * tilt, around.sin() * a * tilt);
                let q = Quat::from_rotation_arc(Vec3::Z, dir);
                let tq = Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0);
                dir = q * tq * Vec3::Z;
            }
            SpreadKind::Elliptical { angle_x, angle_y } => {
                let ax = eval_prop(angle_x, active, s, 30.0);
                let ay = eval_prop(angle_y, active, s, 30.0);
                let around = r(10) * std::f32::consts::TAU;
                let tilt = r(11).sqrt();
                let (yaw, pitch) = (around.cos() * ax * tilt, around.sin() * ay * tilt);
                let q = Quat::from_rotation_arc(Vec3::Z, dir);
                let tq = Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0);
                dir = q * tq * Vec3::Z;
            }
            SpreadKind::Rectangular { angle_x, angle_y } => {
                let ax = eval_prop(angle_x, active, s, 30.0);
                let ay = eval_prop(angle_y, active, s, 30.0);
                let (yaw, pitch) = (signed(10) * ax, signed(11) * ay);
                let q = Quat::from_rotation_arc(Vec3::Z, dir);
                let tq = Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0);
                dir = q * tq * Vec3::Z;
            }
        }
        (start, dir.normalize_or(Vec3::Z))
    }
}

struct TravelCache<'a> {
    active: bool,
    accelerating: bool,
    all_constant: bool,
    gravity: Option<&'a Property>,
    rate: Option<&'a Property>,
    rate_mult: Option<&'a Property>,
    extra_speed: Option<&'a Property>,
}

impl<'a> TravelCache<'a> {
    fn new(movement: Option<&'a Action>, modifier: Option<&'a Action>) -> Self {
        let Some(m) = movement else {
            return Self {
                active: false,
                accelerating: false,
                all_constant: true,
                gravity: None,
                rate: None,
                rate_mult: None,
                extra_speed: None,
            };
        };
        let accelerating = m.name().starts_with("ParticleAcceleration");
        let gravity = m.property("gravity").map(|(p, _)| p);
        let (rate, rate_mult) = if accelerating {
            (
                m.property("acceleration").map(|(p, _)| p),
                m.property("accelerationMultiplier").map(|(p, _)| p),
            )
        } else {
            (
                m.property("speed").map(|(p, _)| p),
                m.property("speedMultiplier").map(|(p, _)| p),
            )
        };
        let extra_speed = modifier.and_then(|md| md.property("speed").map(|(p, _)| p));
        let all_constant =
            is_time_constant(gravity) && is_time_constant(rate) && is_time_constant(rate_mult);
        Self {
            active: true,
            accelerating,
            all_constant,
            gravity,
            rate,
            rate_mult,
            extra_speed,
        }
    }

    /// How far a particle moved along `dir` (and fell) by `age`.
    #[inline]
    fn eval(&self, times: &Times, dir: Vec3, age: f32, s: u32) -> Vec3 {
        if !self.active {
            return Vec3::ZERO;
        }
        let steps = ((age * 60.0).ceil() as usize).clamp(1, 240);
        let dt = age / steps as f32;
        let extra = eval_prop(self.extra_speed, times.active, s, 0.0);

        if self.all_constant {
            // Exact O(1) closed-form of the semi-implicit Euler integration loop.
            let gravity = eval_prop(self.gravity, 0.0, s, 0.0);
            let rate = eval_prop(self.rate, 0.0, s, 0.0) * eval_prop(self.rate_mult, 0.0, s, 1.0);
            let dt2_sum = (dt * dt) * ((steps * (steps + 1)) / 2) as f32;
            let fall = gravity * dt2_sum;
            let along = if self.accelerating {
                rate * dt2_sum + extra * age
            } else {
                (rate + extra) * age
            };
            return dir * along - Vec3::Y * fall;
        }

        let (mut along, mut speed, mut fall, mut fall_speed) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        if self.accelerating {
            for i in 0..steps {
                let t = (i as f32 + 0.5) * dt;
                let gravity = eval_prop(self.gravity, t, s, 0.0);
                let a = eval_prop(self.rate, t, s, 0.0) * eval_prop(self.rate_mult, t, s, 1.0);
                speed += a * dt;
                along += (speed + extra) * dt;
                fall_speed += gravity * dt;
                fall += fall_speed * dt;
            }
        } else {
            for i in 0..steps {
                let t = (i as f32 + 0.5) * dt;
                let gravity = eval_prop(self.gravity, t, s, 0.0);
                speed = eval_prop(self.rate, t, s, 0.0) * eval_prop(self.rate_mult, t, s, 1.0);
                along += (speed + extra) * dt;
                fall_speed += gravity * dt;
                fall += fall_speed * dt;
            }
        }
        dir * along - Vec3::Y * fall
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LookKind {
    PointLight,
    PointSprite,
    QuadLine,
    Tracer,
    MultiTextureBillboard,
    Billboard,
}

struct DrawCache<'a> {
    kind: LookKind,
    blend_mode: PropRef<'a>,
    colors: [PropRef<'a>; 5],
    color_count: usize,
    rgb_mult: PropRef<'a>,
    alpha_mult: PropRef<'a>,
    // PointLight
    diffuse_color: PropRef<'a>,
    diffuse_mult: PropRef<'a>,
    light_radius: PropRef<'a>,
    // Modifier scale
    has_modifier: bool,
    mod_scale_x: PropRef<'a>,
    mod_scale_y: PropRef<'a>,
    mod_uniform_scale: bool,
    // Look size
    size: PropRef<'a>,
    width: PropRef<'a>,
    width_mult: PropRef<'a>,
    length: PropRef<'a>,
    length_mult: PropRef<'a>,
    height: PropRef<'a>,
    scale_var_x: f32,
    scale_var_y: f32,
    uniform_scale: bool,
    // Texture
    layer1_tex: i32,
    texture: PropRef<'a>,
    // Spin Z (no format!)
    rot_z: PropRef<'a>,
    ang_speed_z: PropRef<'a>,
    ang_speed_mult_z: PropRef<'a>,
    // Sprite sheet
    columns: i32,
    total_frames: i32,
    cw: f32,
    rh: f32,
    frame_index: PropRef<'a>,
    frame_index_offset: PropRef<'a>,
    // Offset & orientation
    offset_x: PropRef<'a>,
    offset_y: PropRef<'a>,
    offset_z: PropRef<'a>,
    orientation: i32,
}

impl<'a> DrawCache<'a> {
    fn new(look: &'a Action, modifier: Option<&'a Action>) -> Self {
        let name = look.name();
        let kind = match name {
            "PointLight" => LookKind::PointLight,
            "PointSprite" => LookKind::PointSprite,
            "QuadLine" | "Line" => LookKind::QuadLine,
            "Tracer" => LookKind::Tracer,
            "MultiTextureBillboardEx" => LookKind::MultiTextureBillboard,
            _ => LookKind::Billboard,
        };
        let mut colors = [None; 5];
        let mut color_count = 0;
        for c in ["color1", "color2", "color3"] {
            if let Some(p) = look.property(c) {
                colors[color_count] = Some(p);
                color_count += 1;
            }
        }
        if kind == LookKind::MultiTextureBillboard
            && let Some(p) = look.property("layer1Color")
        {
            colors[color_count] = Some(p);
            color_count += 1;
        }
        if let Some(m) = modifier
            && let Some(p) = m.property("color")
        {
            colors[color_count] = Some(p);
            color_count += 1;
        }

        let columns = look.int("columns", 1).max(1);
        let total_frames = look.int("totalFrames", 1).max(1);
        let rows = (total_frames + columns - 1) / columns;

        Self {
            kind,
            blend_mode: look.property("blendMode"),
            colors,
            color_count,
            rgb_mult: look.property("rgbMultiplier"),
            alpha_mult: look.property("alphaMultiplier"),
            diffuse_color: if kind == LookKind::PointLight {
                look.property("diffuseColor")
            } else {
                None
            },
            diffuse_mult: if kind == LookKind::PointLight {
                look.property("diffuseMultiplier")
            } else {
                None
            },
            light_radius: if kind == LookKind::PointLight {
                look.property("radius")
            } else {
                None
            },
            has_modifier: modifier.is_some(),
            mod_scale_x: modifier.and_then(|m| m.property("scaleX")),
            mod_scale_y: modifier.and_then(|m| m.property("scaleY")),
            mod_uniform_scale: modifier.is_some_and(|m| m.bool("uniformScale", false)),
            size: if kind == LookKind::PointSprite {
                look.property("size")
            } else {
                None
            },
            width: look.property("width"),
            width_mult: look.property("widthMultiplier"),
            length: if kind == LookKind::QuadLine {
                look.property("length")
            } else {
                None
            },
            length_mult: if kind == LookKind::QuadLine {
                look.property("lengthMultiplier")
            } else {
                None
            },
            height: if kind == LookKind::Billboard || kind == LookKind::MultiTextureBillboard {
                look.property("height")
            } else {
                None
            },
            scale_var_x: look.float("scaleVariationX", 1.0),
            scale_var_y: look.float("scaleVariationY", 1.0),
            uniform_scale: look.bool("uniformScale", false),
            layer1_tex: if kind == LookKind::MultiTextureBillboard {
                look.int("layer1", 0)
            } else {
                0
            },
            texture: if matches!(
                kind,
                LookKind::PointSprite | LookKind::Tracer | LookKind::Billboard
            ) {
                look.property("texture")
            } else {
                None
            },
            rot_z: look.property("rotationZ"),
            ang_speed_z: look.property("angularSpeedZ"),
            ang_speed_mult_z: look.property("angularSpeedMultiplierZ"),
            columns,
            total_frames,
            cw: 1.0 / columns as f32,
            rh: 1.0 / rows as f32,
            frame_index: look.property("frameIndex"),
            frame_index_offset: look.property("frameIndexOffset"),
            offset_x: look.property("offsetX"),
            offset_y: look.property("offsetY"),
            offset_z: look.property("offsetZ"),
            orientation: look.int("orientation", 1),
        }
    }

    #[inline]
    fn draw(
        &self,
        times: &Times,
        center: Vec3,
        velocity: Vec3,
        frame: &Mat4,
        s: u32,
    ) -> Option<Sprite> {
        if self.kind == LookKind::PointLight {
            let c = eval4(self.diffuse_color, times, s);
            let k = eval(self.diffuse_mult, times, s, 1.0);
            let r = eval(self.light_radius, times, s, 10.0);
            // A light only hints at the glow it casts on its surroundings.
            let glow = k * 0.06;
            let color = (c * Vec4::new(glow, glow, glow, 1.0)).to_array();
            return Some(Sprite {
                center,
                size: [(r * 0.3).min(4.0); 2],
                rotation: 0.0,
                color,
                texture: 0,
                blend: Blend::Add,
                uv: [0.0, 0.0, 1.0, 1.0],
                plane: None,
            });
        }

        let blend = match eval(self.blend_mode, times, s, 2.0) as i32 {
            4 => Blend::Add,
            5 => Blend::Subtract,
            3 => Blend::Multiply,
            _ => Blend::Alpha,
        };
        let mut color = Vec4::ONE;
        for &cprop in &self.colors[..self.color_count] {
            color *= eval4(cprop, times, s);
        }
        let rgb = eval(self.rgb_mult, times, s, 1.0);
        let alpha = eval(self.alpha_mult, times, s, 1.0);
        color *= Vec4::new(rgb, rgb, rgb, alpha);
        let color = color.to_array();
        if color[3] <= 0.003 && blend == Blend::Alpha {
            return None;
        }

        let (sx, sy) = if self.has_modifier {
            let x = eval(self.mod_scale_x, times, s, 1.0);
            let y = if self.mod_uniform_scale {
                x
            } else {
                eval(self.mod_scale_y, times, s, 1.0)
            };
            (x, y)
        } else {
            (1.0, 1.0)
        };
        let (mut w, mut h) = match self.kind {
            LookKind::PointSprite => {
                let size = eval(self.size, times, s, 1.0);
                (size, size)
            }
            LookKind::QuadLine => {
                let width = eval(self.width, times, s, 0.05) * eval(self.width_mult, times, s, 1.0);
                let length =
                    eval(self.length, times, s, 1.0) * eval(self.length_mult, times, s, 1.0);
                (width.max(0.02), length)
            }
            LookKind::Tracer => {
                let width = eval(self.width, times, s, 1.0) * eval(self.width_mult, times, s, 1.0);
                (width, width * 3.0)
            }
            _ => {
                let w = eval(self.width, times, s, 1.0) * self.scale_var_x;
                let h = if self.uniform_scale {
                    w
                } else {
                    eval(self.height, times, s, 1.0) * self.scale_var_y
                };
                (w, h)
            }
        };
        w *= sx;
        h *= sy;
        if w.abs() < 1e-4 || h.abs() < 1e-4 {
            return None;
        }
        let texture = match self.kind {
            LookKind::MultiTextureBillboard => self.layer1_tex,
            LookKind::QuadLine => 0,
            _ => eval(self.texture, times, s, 0.0) as i32,
        };
        let rot = eval(self.rot_z, times, s, 0.0);
        let speed =
            eval(self.ang_speed_z, times, s, 0.0) * eval(self.ang_speed_mult_z, times, s, 1.0);
        let rotation = (rot + speed * times.particle).to_radians();

        let index = (eval(self.frame_index, times, s, 0.0)
            + eval(self.frame_index_offset, times, s, 0.0))
        .max(0.0) as i32
            % self.total_frames;
        let (cx, cy) = (
            (index % self.columns) as f32 * self.cw,
            (index / self.columns) as f32 * self.rh,
        );
        let offset = Vec3::new(
            eval(self.offset_x, times, s, 0.0),
            eval(self.offset_y, times, s, 0.0),
            eval(self.offset_z, times, s, 0.0),
        );
        let center = center + frame.transform_vector3(offset);
        // Lines and tracers stretch along the way the particle moves; fixed
        // orientations lie in the node's plane.
        let axes = Mat3::from_mat4(*frame);
        let plane = match (self.kind, self.orientation) {
            (LookKind::QuadLine | LookKind::Tracer, _) => {
                let along = velocity.normalize_or(axes.y_axis.normalize_or(Vec3::Y));
                Some([along.any_orthonormal_vector(), along])
            }
            (_, 0 | 2 | 3) => Some([
                axes.x_axis.normalize_or(Vec3::X),
                axes.y_axis.normalize_or(Vec3::Y),
            ]),
            (_, 4 | 7) => Some([axes.x_axis.normalize_or(Vec3::X), Vec3::Y]),
            (_, 5) => Some([
                axes.z_axis.normalize_or(Vec3::Z),
                axes.y_axis.normalize_or(Vec3::Y),
            ]),
            _ => None,
        };
        Some(Sprite {
            center,
            size: [w.abs(), h.abs()],
            rotation,
            color,
            texture,
            blend,
            uv: [cx, cy, cx + self.cw, cy + self.rh],
            plane,
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn basic(
    n: &Node,
    time: f32,
    stop: f32,
    parent: &Space,
    ctx: &Context,
    seed: u32,
    depth: usize,
    arena: &Arena,
    out: &mut Vec<Sprite>,
) {
    let mut actions: ArenaVec<&Action> = arena.vec();
    actions.extend(veyveytool_fxr::actions(n));
    let attrs = find(&actions, &["NodeAttributes"]);
    let delay = attrs.map_or(0.0, |a| a.float("delay", 0.0)).max(0.0);
    let duration = attrs.map_or(-1.0, |a| prop(a, "duration", 0.0, seed, -1.0));
    let active = time - delay;
    let stop = stop - delay;
    if active < 0.0 || stop < 0.0 {
        return;
    }
    // A node ends at its duration, or soon after the effect is stopped.
    let alive = |t: f32| (duration <= 0.0 || t <= duration) && t <= stop + 0.3;
    let mut anim: ArenaVec<&Action> = arena.vec();
    for &a in &actions {
        if matches!(
            a.name(),
            "NodeTranslation" | "NodeSpin" | "NodeSpeed" | "NodeAcceleration"
        ) {
            anim.push(a);
        }
    }
    let space = Space {
        parent: Some(parent),
        offset: delay,
        local: local_transform(&actions, seed),
        anim: (!anim.is_empty()).then_some(anim.as_slice()),
    };
    let emissions = emissions(&actions, active.min(stop), duration, seed, arena);
    let emitter_node = n.kind == node::NODE_EMITTER;
    // Children of a plain node live in its space while it is active; a node
    // emitter places a copy of its children at every emission.
    if !emitter_node && alive(active) {
        for (i, c) in n.nodes.iter().enumerate() {
            walk(
                c,
                active,
                stop,
                &space,
                ctx,
                mix(seed, i as u32, 3),
                depth + 1,
                arena,
                out,
            );
        }
    }
    let appearance = find(
        &actions,
        &[
            "BillboardEx",
            "MultiTextureBillboardEx",
            "PointSprite",
            "QuadLine",
            "Line",
            "Tracer",
            "PointLight",
        ],
    );
    if !emitter_node && appearance.is_none() {
        return;
    }
    let shape = find(
        &actions,
        &[
            "PointEmitterShape",
            "DiskEmitterShape",
            "RectangleEmitterShape",
            "SphereEmitterShape",
            "BoxEmitterShape",
            "CylinderEmitterShape",
        ],
    );
    let spread = find(
        &actions,
        &["CircularSpread", "EllipticalSpread", "RectangularSpread"],
    );
    let movement = find(
        &actions,
        &[
            "ParticleSpeed",
            "ParticleSpeedRandomTurns",
            "ParticleSpeedPartialFollow",
            "ParticleAcceleration",
            "ParticleAccelerationRandomTurns",
            "ParticleAccelerationPartialFollow",
        ],
    );
    let modifier = find(&actions, &["ParticleModifier"]);
    let particle = find(&actions, &["ParticleAttributes"]);
    let attach = particle.map_or(1, |a| a.int("attachment", 1));
    let particle_duration = particle.and_then(|a| a.property("duration").map(|(p, _)| p));
    let emitted_attach = attach == 0 || attach == 3 || attach == 4;

    let emit_cache = EmitCache::new(shape, spread);
    let travel_cache = TravelCache::new(movement, modifier);
    let draw_cache = appearance.map(|look| DrawCache::new(look, modifier));

    let mut cached_active_frame: Option<Mat4> = None;
    let mut spawned = 0;

    for (k, &(emitted, count)) in emissions.iter().enumerate() {
        let mut cached_emission_frame: Option<Mat4> = None;
        for p in 0..count {
            if out.len() >= ctx.limit {
                return;
            }
            let s = mix(seed, k as u32, p);
            let age = active - emitted;
            // Particles without a life of their own last as long as their
            // node (or two seconds for endless nodes).
            let life = eval_prop(particle_duration, 0.0, s, -1.0).max(-1.0);
            let life = if life > 0.0 {
                life
            } else if duration > 0.0 {
                (duration - emitted).max(0.05)
            } else {
                2.0
            };
            if age > life {
                continue;
            }
            let times = Times {
                particle: age,
                active,
                emission: emitted,
            };
            let (start, dir) = emit_cache.sample(active, s);
            let frame = if emitted_attach {
                *cached_emission_frame.get_or_insert_with(|| space.at(ctx, emitted))
            } else {
                *cached_active_frame.get_or_insert_with(|| space.at(ctx, active))
            };
            if emitter_node {
                spawned += 1;
                if spawned > 48 {
                    return;
                }
                let place = Mat4::from_translation(start)
                    * Mat4::from_quat(Quat::from_rotation_arc(Vec3::Z, dir));
                let child_space = Space {
                    parent: None,
                    offset: 0.0,
                    local: frame * place,
                    anim: None,
                };
                // The copy is frozen where it was emitted.
                let fixed = Context {
                    resolve: ctx.resolve,
                    transform: &|_| Mat4::IDENTITY,
                    stop: ctx.stop,
                    limit: ctx.limit,
                };
                for (i, c) in n.nodes.iter().enumerate() {
                    walk(
                        c,
                        age,
                        stop - emitted,
                        &child_space,
                        &fixed,
                        mix(s, i as u32, 4),
                        depth + 1,
                        arena,
                        out,
                    );
                }
                continue;
            }
            let Some(ref look_cache) = draw_cache else {
                continue;
            };
            let offset = travel_cache.eval(&times, dir, age, s);
            let center = frame.transform_point3(start + offset);
            let velocity = frame.transform_vector3(dir);
            if let Some(sprite) = look_cache.draw(&times, center, velocity, &frame, s) {
                out.push(sprite);
            }
        }
    }
}

/// When the node emits, and how many particles each time.
fn emissions<'a>(
    actions: &[&Action],
    active: f32,
    duration: f32,
    seed: u32,
    arena: &'a Arena,
) -> ArenaVec<'a, (f32, u32)> {
    let end = if duration > 0.0 {
        active.min(duration)
    } else {
        active
    };
    let Some(e) = find(
        actions,
        &["PeriodicEmitter", "EqualDistanceEmitter", "OneTimeEmitter"],
    ) else {
        let mut out = arena.vec_with_capacity(1);
        out.push((0.0, 1));
        return out;
    };
    match e.name() {
        "OneTimeEmitter" => {
            let mut out = arena.vec_with_capacity(1);
            out.push((0.0, 1));
            out
        }
        name => {
            let periodic = name == "PeriodicEmitter";
            let total = prop(e, "totalEmissions", 0.0, seed, -1.0);
            let total = if total < 0.0 { 400.0 } else { total.min(400.0) };
            let per_prop = if periodic {
                e.property("perEmission").map(|(p, _)| p)
            } else {
                None
            };
            let interval_prop = if periodic {
                e.property("interval").map(|(p, _)| p)
            } else {
                None
            };
            let mut out = arena.vec();
            let mut t = 0.0;
            while t <= end && (out.len() as f32) < total {
                let per = if periodic {
                    eval_prop(per_prop, t, seed, 1.0).round().max(0.0) as u32
                } else {
                    1
                };
                out.push((t, per.min(64)));
                let interval = if periodic {
                    eval_prop(interval_prop, t, seed, 1.0)
                } else {
                    1.0 / 30.0
                };
                // Intervals are in seconds; 0 emits every frame.
                t += interval.max(1.0 / 60.0);
            }
            out
        }
    }
}

/// A constant property, for tests and simple callers.
pub fn constant(value: f32) -> Property {
    Property::constant([value, 0.0, 0.0, 0.0], 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_fxr::{Config, Function, Keyframe};

    fn action(kind: i16, properties1: Vec<Property>, fields1: Vec<u32>) -> Action {
        Action {
            kind,
            fields1,
            fields2: Vec::new(),
            properties1,
            properties2: Vec::new(),
        }
    }

    fn props(kind: i16, set: &[(&str, Property)]) -> Vec<Property> {
        let schema = veyveytool_fxr::schema(kind).unwrap();
        schema
            .properties1
            .iter()
            .map(|(name, _)| {
                set.iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, p)| p.clone())
                    .unwrap_or_else(|| {
                        constant(if name.contains("Multiplier") {
                            1.0
                        } else {
                            0.0
                        })
                    })
            })
            .collect()
    }

    fn fields(kind: i16) -> Vec<u32> {
        let schema = veyveytool_fxr::schema(kind).unwrap();
        let slots: usize = schema
            .fields1
            .iter()
            .map(|(_, t)| match t {
                veyveytool_fxr::FieldType::Vec3 => 3,
                veyveytool_fxr::FieldType::Vec4 => 4,
                veyveytool_fxr::FieldType::Vec2 => 2,
                _ => 1,
            })
            .sum();
        vec![0; slots]
    }

    /// A node emitting `per` sprites every 0.1 s for 1 s, each living 0.5 s
    /// and flying up at 2 m/s.
    fn fountain(per: f32) -> Fxr {
        let emitter = action(
            300,
            props(
                300,
                &[
                    ("interval", constant(0.1)),
                    ("perEmission", constant(per)),
                    ("totalEmissions", constant(-1.0)),
                ],
            ),
            fields(300),
        );
        let mut shape_fields = fields(400);
        shape_fields[0] = 1; // up
        let shape = action(400, Vec::new(), shape_fields);
        let attrs = action(128, props(128, &[("duration", constant(1.0))]), fields(128));
        let life = action(129, props(129, &[("duration", constant(0.5))]), fields(129));
        let speed = action(60, props(60, &[("speed", constant(2.0))]), fields(60));
        let mut look_fields = fields(603);
        look_fields[0] = 1; // camera plane
        look_fields[2] = 1f32.to_bits(); // scaleVariationX
        look_fields[3] = 1f32.to_bits(); // scaleVariationY
        let mut size = Property::constant([0.0; 4], 1);
        size.function = Function::Linear;
        size.keyframes = vec![
            Keyframe {
                position: 0.0,
                value: [0.2, 0.0, 0.0, 0.0],
                t1: [0.0; 4],
                t2: [0.0; 4],
            },
            Keyframe {
                position: 0.5,
                value: [0.4, 0.0, 0.0, 0.0],
                t1: [0.0; 4],
                t2: [0.0; 4],
            },
        ];
        let look = action(
            603,
            props(
                603,
                &[
                    ("texture", constant(10020.0)),
                    ("blendMode", constant(4.0)),
                    ("width", size.clone()),
                    ("height", size),
                    ("color1", Property::constant([1.0; 4], 4)),
                    ("color2", Property::constant([1.0; 4], 4)),
                    ("color3", Property::constant([1.0; 4], 4)),
                ],
            ),
            look_fields,
        );
        let mut look = look;
        look.properties2 = vec![constant(1.0); 7];
        let basic = Node {
            kind: node::BASIC,
            configs: vec![Config {
                kind: 1004,
                actions: vec![attrs, emitter, shape, life, speed, look],
            }],
            actions: Vec::new(),
            nodes: Vec::new(),
        };
        Fxr {
            id: 1,
            root: Node {
                kind: node::ROOT,
                configs: Vec::new(),
                actions: Vec::new(),
                nodes: vec![basic],
            },
        }
    }

    fn sprites(fxr: &Fxr, age: f32, at: Vec3) -> Vec<Sprite> {
        let resolve = |_| None;
        let transform = move |_| Mat4::from_translation(at);
        let ctx = Context {
            resolve: &resolve,
            transform: &transform,
            stop: f32::INFINITY,
            limit: 10_000,
        };
        let mut out = Vec::new();
        play(fxr, age, &ctx, 42, &mut out);
        out
    }

    #[test]
    fn emitters_emit_over_time_and_particles_age_out() {
        let fx = fountain(2.0);
        // At 0.45 s: emissions at 0, 0.1, …, 0.4 → 5 × 2 particles.
        let at = sprites(&fx, 0.45, Vec3::ZERO);
        assert_eq!(at.len(), 10);
        // At 1.3 s emission has stopped (node duration 1 s) and only the
        // ones emitted after 0.8 s are still alive.
        let late = sprites(&fx, 1.3, Vec3::ZERO);
        assert!(!late.is_empty() && late.len() <= 6, "{}", late.len());
        assert!(sprites(&fx, 2.0, Vec3::ZERO).is_empty());
    }

    #[test]
    fn particles_fly_grow_and_follow_the_effect() {
        let fx = fountain(1.0);
        let at = sprites(&fx, 0.25, Vec3::new(5.0, 0.0, 0.0));
        let first = at[0];
        assert!((first.center.y - 0.5).abs() < 0.02, "{:?}", first.center);
        assert!((first.center.x - 5.0).abs() < 1e-4);
        assert!((first.size[0] - 0.3).abs() < 1e-3, "{:?}", first.size);
        assert_eq!(first.texture, 10020);
        assert_eq!(first.blend, Blend::Add);
        assert_eq!(
            sprites(&fx, 0.25, Vec3::ZERO),
            sprites(&fx, 0.25, Vec3::ZERO)
        );
    }

    #[test]
    fn travel_analytical_fast_path_matches_stepped_integration() {
        let acc = action(
            55,
            props(
                55,
                &[
                    ("gravity", constant(9.8)),
                    ("acceleration", constant(3.5)),
                    ("accelerationMultiplier", constant(1.2)),
                ],
            ),
            fields(55),
        );
        let cache = TravelCache::new(Some(&acc), None);
        assert!(cache.all_constant);
        let times = Times {
            particle: 0.75,
            active: 0.75,
            emission: 0.0,
        };
        let dir = Vec3::new(0.6, 0.8, 0.0);
        let fast = cache.eval(&times, dir, 0.75, 42);

        // Stepped reference
        let steps = ((0.75f32 * 60.0).ceil() as usize).clamp(1, 240);
        let dt = 0.75 / steps as f32;
        let (mut along, mut speed, mut fall, mut fall_speed) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for _ in 0..steps {
            speed += (3.5 * 1.2) * dt;
            along += speed * dt;
            fall_speed += 9.8 * dt;
            fall += fall_speed * dt;
        }
        let expected = dir * along - Vec3::Y * fall;
        assert!(
            (fast - expected).length() < 1e-4,
            "{fast:?} vs {expected:?}"
        );

        // Animated (non-constant) travel path
        let mut anim_speed = Property::constant([0.0; 4], 1);
        anim_speed.function = Function::Linear;
        anim_speed.keyframes = vec![
            Keyframe {
                position: 0.0,
                value: [1.0, 0.0, 0.0, 0.0],
                t1: [0.0; 4],
                t2: [0.0; 4],
            },
            Keyframe {
                position: 1.0,
                value: [3.0, 0.0, 0.0, 0.0],
                t1: [0.0; 4],
                t2: [0.0; 4],
            },
        ];
        let sp = action(60, props(60, &[("speed", anim_speed)]), fields(60));
        let anim_cache = TravelCache::new(Some(&sp), None);
        assert!(!anim_cache.all_constant);
        let moved = anim_cache.eval(&times, Vec3::Y, 1.0, 42);
        assert!((moved.y - 2.0).abs() < 0.02, "{moved:?}");
    }

    #[test]
    fn node_spin_and_point_light_work_without_alloc_format() {
        let spin = action(
            34,
            props(
                34,
                &[
                    ("angularSpeedY", constant(90.0)),
                    ("angularSpeedMultiplierY", constant(1.0)),
                ],
            ),
            fields(34),
        );
        let mut light = action(
            609,
            props(
                609,
                &[
                    ("diffuseColor", Property::constant([1.0, 0.5, 0.25, 1.0], 4)),
                    ("radius", constant(5.0)),
                ],
            ),
            fields(609),
        );
        light.properties2 = vec![
            constant(0.0),
            constant(0.0),
            constant(0.0),
            constant(2.0), // diffuseMultiplier
            constant(1.0),
        ];
        let basic = Node {
            kind: node::BASIC,
            configs: vec![Config {
                kind: 1004,
                actions: vec![spin, light],
            }],
            actions: Vec::new(),
            nodes: Vec::new(),
        };
        let fx = Fxr {
            id: 2,
            root: Node {
                kind: node::ROOT,
                configs: Vec::new(),
                actions: Vec::new(),
                nodes: vec![basic],
            },
        };
        let out = sprites(&fx, 0.5, Vec3::ZERO);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].blend, Blend::Add);
        assert!((out[0].size[0] - 1.5).abs() < 1e-5);
        assert!((out[0].color[0] - 0.12).abs() < 1e-5);
    }
}
