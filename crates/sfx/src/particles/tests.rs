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

/// What is left of [`MAX_WORK`] after playing `effect`.
fn work_left(effect: &Fxr, age: f32) -> usize {
    let ctx = Context {
        resolve: &|_| None,
        transform: &|_| Mat4::IDENTITY,
        stop: f32::INFINITY,
        limit: 10_000,
    };
    let left = Cell::new(MAX_WORK);
    let mut out = Vec::new();
    play_within(effect, age, &ctx, 42, &left, &mut out);
    assert!(out.is_empty());
    left.get()
}

#[test]
fn emitters_in_emitters_do_not_multiply_forever() {
    let mut node = fountain(64.0).root.nodes.remove(0);
    node.kind = node::NODE_EMITTER;
    node.nodes = Vec::new();
    let mut effect = fountain(1.0);
    effect.root.nodes = vec![node.clone()];
    let alone = MAX_WORK - work_left(&effect, 0.9);
    assert!((49..1000).contains(&alone), "{alone}");
    for _ in 0..8 {
        let mut around = node.clone();
        around.nodes = vec![node];
        node = around;
    }
    effect.root.nodes = vec![node];
    assert_eq!(work_left(&effect, 0.9), 0);
}

#[test]
fn particles_that_draw_nothing_cost_too() {
    let mut effect = fountain(64.0);
    let node = &mut effect.root.nodes[0];
    let look = node.configs[0].actions.last_mut().unwrap();
    let transparent = Property::constant([1.0, 1.0, 1.0, 0.0], 4);
    let schema = veyveytool_fxr::schema(look.kind).unwrap();
    for (i, (name, _)) in schema.properties1.iter().enumerate() {
        match *name {
            "color1" => look.properties1[i] = transparent.clone(),
            "blendMode" => look.properties1[i] = constant(2.0),
            _ => {}
        }
    }
    let once = MAX_WORK - work_left(&effect, 0.9);
    assert!(once > 9 * 64, "{once}");
    effect.root.nodes = vec![effect.root.nodes.remove(0); 2000];
    assert_eq!(work_left(&effect, 0.9), 0);
}

#[test]
fn a_sheet_of_as_many_frames_as_fit_has_rows() {
    let mut effect = fountain(1.0);
    let look = effect.root.nodes[0].configs[0].actions.last_mut().unwrap();
    let schema = veyveytool_fxr::schema(look.kind).unwrap();
    let mut at = 0;
    for (name, kind) in schema.fields1 {
        if ["columns", "totalFrames"].contains(name) {
            look.fields1[at] = i32::MAX as u32;
        }
        at += match kind {
            veyveytool_fxr::FieldType::Vec2 => 2,
            veyveytool_fxr::FieldType::Vec3 => 3,
            veyveytool_fxr::FieldType::Vec4 => 4,
            _ => 1,
        };
    }
    assert!(!sprites(&effect, 0.5, Vec3::ZERO).is_empty());
}
