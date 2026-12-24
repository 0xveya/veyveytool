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
use std::cell::Cell;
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

/// Nodes visited, emissions and particles together. Emitters in emitters
/// multiply, even where nothing is drawn. No effect of the game gets this far.
const MAX_WORK: usize = 1_000_000;

/// One playback of an effect.
#[derive(Clone, Copy)]
struct Scene<'a> {
    ctx: &'a Context<'a>,
    arena: &'a Arena,
    /// What is left of [`MAX_WORK`].
    left: &'a Cell<usize>,
}

impl Scene<'_> {
    /// Whether `work` more may be done.
    fn spend(&self, work: usize) -> bool {
        let left = self.left.get().checked_sub(work);
        self.left.set(left.unwrap_or(0));
        left.is_some()
    }
}

/// The sprites of `fxr`, `age` seconds after it started.
pub fn play(fxr: &Fxr, age: f32, ctx: &Context, seed: u32, out: &mut Vec<Sprite>) {
    play_within(fxr, age, ctx, seed, &Cell::new(MAX_WORK), out);
}

fn play_within(
    fxr: &Fxr,
    age: f32,
    ctx: &Context,
    seed: u32,
    left: &Cell<usize>,
    out: &mut Vec<Sprite>,
) {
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
        let scene = Scene { ctx, arena, left };
        walk(&fxr.root, age, ctx.stop, &root, &scene, seed, 0, out);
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
    scene: &Scene,
    seed: u32,
    depth: usize,
    out: &mut Vec<Sprite>,
) {
    if !scene.spend(1) || depth > 12 || out.len() >= scene.ctx.limit || time < 0.0 {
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
                    scene,
                    mix(seed, i as u32, 1),
                    depth + 1,
                    out,
                );
            }
        }
        node::LEVELS_OF_DETAIL => {
            if let Some(c) = n.nodes.first() {
                walk(c, time, stop, parent, scene, seed, depth + 1, out);
            }
        }
        node::PROXY => {
            if let Some(fxr) = n.reference().and_then(|id| (scene.ctx.resolve)(id)) {
                walk(&fxr.root, time, stop, parent, scene, seed, depth + 1, out);
            }
        }
        node::BASIC | node::NODE_EMITTER => basic(n, time, stop, parent, scene, seed, depth, out),
        _ => {
            for (i, c) in n.nodes.iter().enumerate() {
                walk(
                    c,
                    time,
                    stop,
                    parent,
                    scene,
                    mix(seed, i as u32, 2),
                    depth + 1,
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

mod particles;
use particles::basic;

/// A constant property, for tests and simple callers.
pub fn constant(value: f32) -> Property {
    Property::constant([value, 0.0, 0.0, 0.0], 1)
}
