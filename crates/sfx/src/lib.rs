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
use glam::{EulerRot, Mat3, Mat4, Quat, Vec3};
use std::sync::Arc;
use veyveytool_fxr::{Action, Arg, Fxr, Node, Property, node, unit};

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
    walk(&fxr.root, age, ctx.stop, &root, ctx, seed, 0, out);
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
    anim: Option<&'a [Action]>,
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
        for a in actions {
            match a.name() {
                "NodeTranslation" => {
                    if let Some((p, _)) = a.property("translation") {
                        let v = p.value_at(t);
                        m *= Mat4::from_translation(Vec3::new(v[0], v[1], v[2]));
                    }
                }
                "NodeSpin" => {
                    let spin = |axis: &str| {
                        let s = prop(a, &format!("angularSpeed{axis}"), t, 0, 0.0);
                        let k = prop(a, &format!("angularSpeedMultiplier{axis}"), t, 0, 1.0);
                        (s * k * t).to_radians()
                    };
                    m *= Mat4::from_euler(EulerRot::YXZ, spin("Y"), spin("X"), spin("Z"));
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

fn prop(a: &Action, name: &str, at: f32, seed: u32, default: f32) -> f32 {
    a.property(name)
        .map_or(default, |(p, _)| p.scalar(at, seed))
}

/// The time a property's keyframes are positioned in.
struct Times {
    particle: f32,
    active: f32,
    emission: f32,
}

impl Times {
    fn of(&self, arg: Arg) -> f32 {
        match arg {
            Arg::ParticleAge => self.particle,
            Arg::ActiveTime => self.active,
            Arg::EmissionTime => self.emission,
            Arg::Constant | Arg::External => 0.0,
        }
    }
}

fn get(a: &Action, name: &str, times: &Times, seed: u32, default: f32) -> f32 {
    a.property(name)
        .map_or(default, |(p, arg)| p.scalar(times.of(arg), seed))
}

fn get4(a: &Action, name: &str, times: &Times, seed: u32) -> [f32; 4] {
    a.property(name)
        .map_or([1.0; 4], |(p, arg)| p.sample(times.of(arg), seed))
}

fn find<'a>(actions: &[&'a Action], names: &[&str]) -> Option<&'a Action> {
    actions.iter().copied().find(|a| names.contains(&a.name()))
}

fn mix(seed: u32, a: u32, b: u32) -> u32 {
    (unit(seed, a, b, 0x5F3759DF) * u32::MAX as f32) as u32 ^ seed.rotate_left(7)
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
                    out,
                );
            }
        }
        node::LEVELS_OF_DETAIL => {
            if let Some(c) = n.nodes.first() {
                walk(c, time, stop, parent, ctx, seed, depth + 1, out);
            }
        }
        node::PROXY => {
            if let Some(fxr) = n.reference().and_then(|id| (ctx.resolve)(id)) {
                walk(&fxr.root, time, stop, parent, ctx, seed, depth + 1, out);
            }
        }
        node::BASIC | node::NODE_EMITTER => basic(n, time, stop, parent, ctx, seed, depth, out),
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

#[allow(clippy::too_many_arguments)]
fn basic(
    n: &Node,
    time: f32,
    stop: f32,
    parent: &Space,
    ctx: &Context,
    seed: u32,
    depth: usize,
    out: &mut Vec<Sprite>,
) {
    let actions: Vec<&Action> = veyveytool_fxr::actions(n).collect();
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
    let anim: Vec<Action> = actions
        .iter()
        .filter(|a| {
            matches!(
                a.name(),
                "NodeTranslation" | "NodeSpin" | "NodeSpeed" | "NodeAcceleration"
            )
        })
        .map(|a| (*a).clone())
        .collect();
    let space = Space {
        parent: Some(parent),
        offset: delay,
        local: local_transform(&actions, seed),
        anim: (!anim.is_empty()).then_some(anim.as_slice()),
    };
    let emissions = emissions(&actions, active.min(stop), duration, seed);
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
    let mut spawned = 0;
    for (k, (emitted, count)) in emissions.iter().enumerate() {
        for p in 0..*count {
            if out.len() >= ctx.limit {
                return;
            }
            let s = mix(seed, k as u32, p);
            let age = active - emitted;
            // Particles without a life of their own last as long as their
            // node (or two seconds for endless nodes).
            let life = particle
                .map_or(-1.0, |a| prop(a, "duration", 0.0, s, -1.0))
                .max(-1.0);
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
                emission: *emitted,
            };
            let (start, dir) = emit(shape, spread, active, s);
            let frame = if attach == 0 || attach == 3 || attach == 4 {
                space.at(ctx, *emitted)
            } else {
                space.at(ctx, active)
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
                        out,
                    );
                }
                continue;
            }
            let Some(look) = appearance else { continue };
            let offset = travel(movement, modifier, &times, dir, age, s);
            let center = frame.transform_point3(start + offset);
            let velocity = frame.transform_vector3(dir);
            if let Some(sprite) = draw(look, modifier, &times, center, velocity, &frame, s) {
                out.push(sprite);
            }
        }
    }
}

/// When the node emits, and how many particles each time.
fn emissions(actions: &[&Action], active: f32, duration: f32, seed: u32) -> Vec<(f32, u32)> {
    let end = if duration > 0.0 {
        active.min(duration)
    } else {
        active
    };
    let Some(e) = find(
        actions,
        &["PeriodicEmitter", "EqualDistanceEmitter", "OneTimeEmitter"],
    ) else {
        return vec![(0.0, 1)];
    };
    match e.name() {
        "OneTimeEmitter" => vec![(0.0, 1)],
        name => {
            let total = prop(e, "totalEmissions", 0.0, seed, -1.0);
            let total = if total < 0.0 { 400.0 } else { total.min(400.0) };
            let mut out = Vec::new();
            let mut t = 0.0;
            while t <= end && (out.len() as f32) < total {
                let per = if name == "PeriodicEmitter" {
                    prop(e, "perEmission", t, seed, 1.0).round().max(0.0) as u32
                } else {
                    1
                };
                out.push((t, per.min(64)));
                let interval = if name == "PeriodicEmitter" {
                    prop(e, "interval", t, seed, 1.0)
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

/// Where a particle starts in its node's space, and its direction.
fn emit(shape: Option<&Action>, spread: Option<&Action>, active: f32, s: u32) -> (Vec3, Vec3) {
    let r = |i: u32| unit(s, 101, i, 0);
    let signed = |i: u32| r(i) * 2.0 - 1.0;
    let mut start = Vec3::ZERO;
    let mut dir = Vec3::Z;
    if let Some(shape) = shape {
        let radius = prop(shape, "radius", active, s, 1.0);
        let direction = shape.int("direction", 0);
        match shape.name() {
            "DiskEmitterShape" => {
                let a = r(0) * std::f32::consts::TAU;
                let d = r(1).sqrt() * radius;
                start = Vec3::new(a.cos() * d, a.sin() * d, 0.0);
            }
            "RectangleEmitterShape" => {
                start = Vec3::new(
                    signed(0) * prop(shape, "sizeX", active, s, 1.0) / 2.0,
                    signed(1) * prop(shape, "sizeY", active, s, 1.0) / 2.0,
                    0.0,
                );
            }
            "SphereEmitterShape" => {
                let v = Vec3::new(signed(0), signed(1), signed(2)).normalize_or(Vec3::Y);
                let d = if shape.bool("emitInside", true) {
                    r(3).cbrt()
                } else {
                    1.0
                };
                start = v * radius * d;
                dir = v;
            }
            "BoxEmitterShape" => {
                let size = Vec3::new(
                    prop(shape, "sizeX", active, s, 1.0),
                    prop(shape, "sizeY", active, s, 1.0),
                    prop(shape, "sizeZ", active, s, 1.0),
                );
                start = Vec3::new(signed(0), signed(1), signed(2)) * size / 2.0;
                if direction == 0 {
                    dir = [Vec3::X, Vec3::Y, Vec3::Z][(r(4) * 3.0) as usize % 3];
                }
            }
            "CylinderEmitterShape" => {
                let a = r(0) * std::f32::consts::TAU;
                let d = if shape.bool("emitInside", true) {
                    r(1).sqrt()
                } else {
                    1.0
                };
                let h = signed(2) * prop(shape, "height", active, s, 1.0) / 2.0;
                let ring = Vec3::new(a.cos(), 0.0, a.sin());
                start = ring * radius * d + Vec3::Y * h;
                dir = ring;
                if !shape.bool("yAxis", true) {
                    start = Vec3::new(start.x, start.z, start.y);
                    dir = Vec3::new(dir.x, dir.z, dir.y);
                }
            }
            _ => {}
        }
        if shape.name() != "SphereEmitterShape" {
            match direction {
                1 | 4 => dir = Vec3::Y,
                2 | 5 => dir = Vec3::NEG_Y,
                3 | 6 => dir = Vec3::Z,
                _ => {}
            }
        }
    }
    if let Some(spread) = spread {
        let (ax, ay) = match spread.name() {
            "CircularSpread" => {
                let a = prop(spread, "angle", active, s, 30.0);
                (a, a)
            }
            _ => (
                prop(spread, "angleX", active, s, 30.0),
                prop(spread, "angleY", active, s, 30.0),
            ),
        };
        let (yaw, pitch) = if spread.name() == "RectangularSpread" {
            (signed(10) * ax, signed(11) * ay)
        } else {
            // A cone: a random angle around the axis, a random tilt.
            let around = r(10) * std::f32::consts::TAU;
            let tilt = r(11).sqrt();
            (around.cos() * ax * tilt, around.sin() * ay * tilt)
        };
        let q = Quat::from_rotation_arc(Vec3::Z, dir);
        let tilt = Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0);
        dir = q * tilt * Vec3::Z;
    }
    (start, dir.normalize_or(Vec3::Z))
}

/// How far a particle moved along `dir` (and fell) by `age`.
fn travel(
    movement: Option<&Action>,
    modifier: Option<&Action>,
    times: &Times,
    dir: Vec3,
    age: f32,
    s: u32,
) -> Vec3 {
    let Some(m) = movement else {
        return Vec3::ZERO;
    };
    let accelerating = m.name().starts_with("ParticleAcceleration");
    let steps = ((age * 60.0).ceil() as usize).clamp(1, 240);
    let dt = age / steps as f32;
    let (mut along, mut speed, mut fall, mut fall_speed) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let extra = modifier.map_or(0.0, |md| prop(md, "speed", times.active, s, 0.0));
    for i in 0..steps {
        let t = (i as f32 + 0.5) * dt;
        let gravity = prop(m, "gravity", t, s, 0.0);
        if accelerating {
            let a =
                prop(m, "acceleration", t, s, 0.0) * prop(m, "accelerationMultiplier", t, s, 1.0);
            speed += a * dt;
        } else {
            speed = prop(m, "speed", t, s, 0.0) * prop(m, "speedMultiplier", t, s, 1.0);
        }
        along += (speed + extra) * dt;
        fall_speed += gravity * dt;
        fall += fall_speed * dt;
    }
    dir * along - Vec3::Y * fall
}

#[allow(clippy::too_many_arguments)]
fn draw(
    look: &Action,
    modifier: Option<&Action>,
    times: &Times,
    center: Vec3,
    velocity: Vec3,
    frame: &Mat4,
    s: u32,
) -> Option<Sprite> {
    let name = look.name();
    let blend = match get(look, "blendMode", times, s, 2.0) as i32 {
        4 => Blend::Add,
        5 => Blend::Subtract,
        3 => Blend::Multiply,
        _ => Blend::Alpha,
    };
    let mul = |a: [f32; 4], b: [f32; 4]| [a[0] * b[0], a[1] * b[1], a[2] * b[2], a[3] * b[3]];
    let mut color = [1.0; 4];
    for c in ["color1", "color2", "color3"] {
        if look.property(c).is_some() {
            color = mul(color, get4(look, c, times, s));
        }
    }
    if name == "MultiTextureBillboardEx" {
        color = mul(color, get4(look, "layer1Color", times, s));
    }
    if let Some(m) = modifier {
        color = mul(color, get4(m, "color", times, s));
    }
    let rgb = get(look, "rgbMultiplier", times, s, 1.0);
    let alpha = get(look, "alphaMultiplier", times, s, 1.0);
    color = [
        color[0] * rgb,
        color[1] * rgb,
        color[2] * rgb,
        color[3] * alpha,
    ];
    if name == "PointLight" {
        let c = get4(look, "diffuseColor", times, s);
        let k = get(look, "diffuseMultiplier", times, s, 1.0);
        let r = get(look, "radius", times, s, 10.0);
        // A light only hints at the glow it casts on its surroundings.
        let glow = 0.06;
        return Some(Sprite {
            center,
            size: [(r * 0.3).min(4.0); 2],
            rotation: 0.0,
            color: [c[0] * k * glow, c[1] * k * glow, c[2] * k * glow, c[3]],
            texture: 0,
            blend: Blend::Add,
            uv: [0.0, 0.0, 1.0, 1.0],
            plane: None,
        });
    }
    if color[3] <= 0.003 && blend == Blend::Alpha {
        return None;
    }
    let (sx, sy) = modifier.map_or((1.0, 1.0), |m| {
        let x = get(m, "scaleX", times, s, 1.0);
        let y = if m.bool("uniformScale", false) {
            x
        } else {
            get(m, "scaleY", times, s, 1.0)
        };
        (x, y)
    });
    let (mut w, mut h) = match name {
        "PointSprite" => {
            let size = get(look, "size", times, s, 1.0);
            (size, size)
        }
        "QuadLine" | "Line" => {
            let width =
                get(look, "width", times, s, 0.05) * get(look, "widthMultiplier", times, s, 1.0);
            let length =
                get(look, "length", times, s, 1.0) * get(look, "lengthMultiplier", times, s, 1.0);
            (width.max(0.02), length)
        }
        "Tracer" => {
            let width =
                get(look, "width", times, s, 1.0) * get(look, "widthMultiplier", times, s, 1.0);
            (width, width * 3.0)
        }
        _ => {
            let w = get(look, "width", times, s, 1.0) * look.float("scaleVariationX", 1.0);
            let h = if look.bool("uniformScale", false) {
                w
            } else {
                get(look, "height", times, s, 1.0) * look.float("scaleVariationY", 1.0)
            };
            (w, h)
        }
    };
    w *= sx;
    h *= sy;
    if w.abs() < 1e-4 || h.abs() < 1e-4 {
        return None;
    }
    let texture = match name {
        "MultiTextureBillboardEx" => look.int("layer1", 0),
        "QuadLine" | "Line" => 0,
        _ => get(look, "texture", times, s, 0.0) as i32,
    };
    let spin = |axis: &str| {
        let rot = get(look, &format!("rotation{axis}"), times, s, 0.0);
        let speed = get(look, &format!("angularSpeed{axis}"), times, s, 0.0)
            * get(
                look,
                &format!("angularSpeedMultiplier{axis}"),
                times,
                s,
                1.0,
            );
        (rot + speed * times.particle).to_radians()
    };
    let rotation = spin("Z");
    // Sprite sheets: `columns` wide, `totalFrames` frames.
    let columns = look.int("columns", 1).max(1);
    let total = look.int("totalFrames", 1).max(1);
    let index = (get(look, "frameIndex", times, s, 0.0)
        + get(look, "frameIndexOffset", times, s, 0.0))
    .max(0.0) as i32
        % total;
    let rows = (total + columns - 1) / columns;
    let (cw, rh) = (1.0 / columns as f32, 1.0 / rows as f32);
    let (cx, cy) = ((index % columns) as f32 * cw, (index / columns) as f32 * rh);
    let offset = Vec3::new(
        get(look, "offsetX", times, s, 0.0),
        get(look, "offsetY", times, s, 0.0),
        get(look, "offsetZ", times, s, 0.0),
    );
    let center = center + frame.transform_vector3(offset);
    // Lines and tracers stretch along the way the particle moves; fixed
    // orientations lie in the node's plane.
    let axes = Mat3::from_mat4(*frame);
    let plane = match (name, look.int("orientation", 1)) {
        ("QuadLine" | "Line" | "Tracer", _) => {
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
        uv: [cx, cy, cx + cw, cy + rh],
        plane,
    })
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
}
