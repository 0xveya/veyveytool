use super::*;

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
        let rows = (total_frames - 1) / columns + 1;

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
pub(super) fn basic(
    n: &Node,
    time: f32,
    stop: f32,
    parent: &Space,
    scene: &Scene,
    seed: u32,
    depth: usize,
    out: &mut Vec<Sprite>,
) {
    let Scene { ctx, arena, .. } = *scene;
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
    if !scene.spend(emissions.len()) {
        return;
    }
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
                scene,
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
            if out.len() >= ctx.limit || !scene.spend(1) {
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
                let fixed = Scene {
                    ctx: &fixed,
                    ..*scene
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

#[cfg(test)]
mod tests;
