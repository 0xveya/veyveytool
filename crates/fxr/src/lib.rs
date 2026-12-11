//! FromSoftware FXR effect files (Elden Ring, FXR version 5): the node tree
//! of an effect, each node's configs and actions, and the keyframed
//! properties those actions animate. Layout, action names and field types
//! follow EvenTorset's `@cccode/fxr` (public domain); `src/schema.rs` is
//! generated from its `actions.json` by `tools/schema.py`.
use anyhow::{Context, Result, bail, ensure};

mod schema;

/// What a property's keyframe position is measured in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arg {
    /// Always 0: the property's first value.
    Constant,
    /// Seconds since the particle was emitted.
    ParticleAge,
    /// Seconds since the node became active.
    ActiveTime,
    /// The node's active time when the particle was emitted.
    EmissionTime,
    /// A game-supplied value (blood visibility, weather…); 0 here.
    External,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldType {
    Bool,
    Int,
    Float,
    Vec2,
    Vec3,
    Vec4,
}

impl FieldType {
    fn slots(self) -> usize {
        match self {
            FieldType::Vec2 => 2,
            FieldType::Vec3 => 3,
            FieldType::Vec4 => 4,
            _ => 1,
        }
    }
}

/// The Elden Ring layout of one action type.
#[derive(Debug)]
pub struct ActionSchema {
    pub kind: i16,
    pub name: &'static str,
    pub properties1: &'static [(&'static str, Arg)],
    pub properties2: &'static [(&'static str, Arg)],
    pub fields1: &'static [(&'static str, FieldType)],
    pub fields2: &'static [(&'static str, FieldType)],
}

/// The layout of action type `kind`, if known.
pub fn schema(kind: i16) -> Option<&'static ActionSchema> {
    schema::ACTIONS.iter().find(|a| a.kind == kind)
}

pub mod node {
    pub const ROOT: i16 = 2000;
    pub const PROXY: i16 = 2001;
    pub const LEVELS_OF_DETAIL: i16 = 2002;
    pub const BASIC: i16 = 2200;
    pub const NODE_EMITTER: i16 = 2202;
}

#[derive(Clone, Debug)]
pub struct Fxr {
    pub id: i32,
    pub root: Node,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: i16,
    pub configs: Vec<Config>,
    pub actions: Vec<Action>,
    pub nodes: Vec<Node>,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub kind: i16,
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug)]
pub struct Action {
    pub kind: i16,
    /// Raw 4-byte fields; their types come from [`schema`].
    pub fields1: Vec<u32>,
    pub fields2: Vec<u32>,
    pub properties1: Vec<Property>,
    pub properties2: Vec<Property>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Function {
    Constant,
    Stepped,
    Linear,
    Bezier,
    Hermite,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keyframe {
    pub position: f32,
    pub value: [f32; 4],
    /// Bezier control tangents or Hermite tangent angles.
    pub t1: [f32; 4],
    pub t2: [f32; 4],
}

/// A random offset applied once per particle (or emission).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Modifier {
    /// `value ± max`.
    Delta { seed: [i32; 4], max: [f32; 4] },
    /// `value + uniform(min, max)`.
    Range {
        seed: [i32; 4],
        min: [f32; 4],
        max: [f32; 4],
    },
    /// `value * (1 ± max)`.
    Fraction { seed: [i32; 4], max: [f32; 4] },
    /// Driven by a game value; ignored.
    External,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    /// 1–4 components.
    pub components: usize,
    pub function: Function,
    pub looping: bool,
    pub keyframes: Vec<Keyframe>,
    pub modifiers: Vec<Modifier>,
}

impl Property {
    pub fn constant(value: [f32; 4], components: usize) -> Self {
        Property {
            components,
            function: Function::Constant,
            looping: false,
            keyframes: vec![Keyframe {
                position: 0.0,
                value,
                t1: [0.0; 4],
                t2: [0.0; 4],
            }],
            modifiers: Vec::new(),
        }
    }

    /// The last keyframe's position.
    pub fn duration(&self) -> f32 {
        self.keyframes.last().map_or(0.0, |k| k.position)
    }

    /// The value at `at` without modifiers.
    pub fn value_at(&self, at: f32) -> [f32; 4] {
        let keys = &self.keyframes;
        let Some(first) = keys.first() else {
            return [0.0; 4];
        };
        if keys.len() == 1 || self.function == Function::Constant {
            return first.value;
        }
        let duration = self.duration();
        let at = if self.looping {
            if duration <= 0.0 {
                return first.value;
            }
            at.rem_euclid(duration)
        } else if at >= duration {
            return keys[keys.len() - 1].value;
        } else {
            at
        };
        let next = keys.iter().position(|k| k.position > at);
        let (a, b) = match next {
            None => return keys[keys.len() - 1].value,
            Some(0) => return first.value,
            Some(i) => (&keys[i - 1], &keys[i]),
        };
        if self.function == Function::Stepped {
            return a.value;
        }
        let span = b.position - a.position;
        let x = if span > 0.0 {
            (at - a.position) / span
        } else {
            1.0
        };
        let mut out = [0.0; 4];
        for i in 0..self.components.min(4) {
            let (v1, v2) = (a.value[i], b.value[i]);
            out[i] = match self.function {
                Function::Bezier => cubic_bezier(v1, v1 + a.t1[i] / 3.0, v2 - b.t2[i] / 3.0, v2, x),
                // Hermite properties store tangent angles without magnitudes;
                // a smooth ease is close enough for effects.
                Function::Hermite => v1 + (v2 - v1) * (x * x * (3.0 - 2.0 * x)),
                _ => v1 + (v2 - v1) * x,
            };
        }
        out
    }

    /// The value at `at` with its random modifiers rolled for `seed`.
    pub fn sample(&self, at: f32, seed: u32) -> [f32; 4] {
        let mut v = self.value_at(at);
        for (m, modifier) in self.modifiers.iter().enumerate() {
            for (i, value) in v.iter_mut().enumerate().take(self.components) {
                let r = |salt: i32| unit(seed, m as u32, i as u32, salt as u32);
                match *modifier {
                    Modifier::Delta { seed: s, max } => {
                        *value += (r(s[i]) * 2.0 - 1.0) * max[i];
                    }
                    Modifier::Range { seed: s, min, max } => {
                        *value += min[i] + (max[i] - min[i]) * r(s[i]);
                    }
                    Modifier::Fraction { seed: s, max } => {
                        *value *= 1.0 + (r(s[i]) * 2.0 - 1.0) * max[i];
                    }
                    Modifier::External => {}
                }
            }
        }
        v
    }

    pub fn scalar(&self, at: f32, seed: u32) -> f32 {
        self.sample(at, seed)[0]
    }
}

fn cubic_bezier(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let k = 1.0 - t;
    k * (k * k * p0 + 3.0 * t * (k * p1 + t * p2)) + t * t * t * p3
}

/// A stable pseudo-random number in 0..1 for the given inputs.
pub fn unit(a: u32, b: u32, c: u32, d: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B9)
        ^ b.wrapping_mul(0x85EB_CA6B)
        ^ c.wrapping_mul(0xC2B2_AE35)
        ^ d.wrapping_mul(0x27D4_EB2F);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

impl Action {
    pub fn schema(&self) -> Option<&'static ActionSchema> {
        schema(self.kind)
    }

    pub fn name(&self) -> &'static str {
        self.schema().map_or("?", |s| s.name)
    }

    /// A property by its `@cccode/fxr` name.
    pub fn property(&self, name: &str) -> Option<(&Property, Arg)> {
        let s = self.schema()?;
        if let Some(i) = s.properties1.iter().position(|(n, _)| *n == name) {
            return self.properties1.get(i).map(|p| (p, s.properties1[i].1));
        }
        let i = s.properties2.iter().position(|(n, _)| *n == name)?;
        self.properties2.get(i).map(|p| (p, s.properties2[i].1))
    }

    /// The raw slots of a field by name, with its type.
    pub fn field(&self, name: &str) -> Option<(&[u32], FieldType)> {
        let s = self.schema()?;
        for (list, raw) in [(s.fields1, &self.fields1), (s.fields2, &self.fields2)] {
            let mut at = 0;
            for (n, ty) in list {
                if *n == name {
                    return raw.get(at..at + ty.slots()).map(|r| (r, *ty));
                }
                at += ty.slots();
            }
        }
        None
    }

    pub fn int(&self, name: &str, default: i32) -> i32 {
        self.field(name).map_or(default, |(r, _)| r[0] as i32)
    }

    pub fn float(&self, name: &str, default: f32) -> f32 {
        self.field(name)
            .map_or(default, |(r, _)| f32::from_bits(r[0]))
    }

    pub fn bool(&self, name: &str, default: bool) -> bool {
        self.field(name).map_or(default, |(r, _)| r[0] != 0)
    }

    pub fn vec3(&self, name: &str) -> [f32; 3] {
        self.field(name).map_or([0.0; 3], |(r, _)| {
            [0, 1, 2].map(|i| r.get(i).map_or(0.0, |b| f32::from_bits(*b)))
        })
    }
}

impl Node {
    /// The config used in the default state (`StateConfigMap`'s first entry).
    pub fn config(&self) -> Option<&Config> {
        let index = self
            .actions
            .iter()
            .find(|a| a.kind == 199)
            .and_then(|a| a.fields1.first())
            .map_or(0, |i| *i as usize);
        self.configs.get(index).or(self.configs.first())
    }

    /// The effect another file supplies (`SFXReference`), for proxy nodes.
    pub fn reference(&self) -> Option<i32> {
        (self.kind == node::PROXY)
            .then(|| self.actions.iter().find(|a| a.kind == 132))
            .flatten()
            .map(|a| a.int("sfx", 0))
    }
}

/// Read an FXR file.
pub fn read(data: &[u8]) -> Result<Fxr> {
    let r = Reader { data, base: 0 };
    ensure!(r.u32(0)? == 0x0052_5846, "not an FXR file");
    let version = r.u16(6)?;
    ensure!(version == 5, "FXR version {version} (only Elden Ring's 5)");
    let id = r.i32(12)?;
    let state_list = r.i32(16)? as usize;
    let states = r.i32(24)? as usize;
    let node_offset = r.i32(40)? as usize;
    // Pointers are stored as memory addresses relative to where the game
    // loaded the file; the state list gives the base.
    let states_ptr = r.u64(state_list + 8)?;
    let r = Reader {
        data,
        base: states_ptr.wrapping_sub(states as u64),
    };
    let root = read_node(&r, node_offset, 0).context("read nodes")?;
    Ok(Fxr { id, root })
}

struct Reader<'a> {
    data: &'a [u8],
    base: u64,
}

impl Reader<'_> {
    fn bytes<const N: usize>(&self, at: usize) -> Result<[u8; N]> {
        self.data
            .get(at..at + N)
            .and_then(|b| b.try_into().ok())
            .with_context(|| format!("read past the end at {at:#x}"))
    }
    fn u16(&self, at: usize) -> Result<u16> {
        Ok(u16::from_le_bytes(self.bytes(at)?))
    }
    fn i16(&self, at: usize) -> Result<i16> {
        Ok(i16::from_le_bytes(self.bytes(at)?))
    }
    fn u32(&self, at: usize) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(at)?))
    }
    fn i32(&self, at: usize) -> Result<i32> {
        Ok(i32::from_le_bytes(self.bytes(at)?))
    }
    fn u64(&self, at: usize) -> Result<u64> {
        Ok(u64::from_le_bytes(self.bytes(at)?))
    }
    fn offset(&self, at: usize) -> Result<usize> {
        Ok(self.u64(at)?.wrapping_sub(self.base) as usize)
    }
    fn count(&self, at: usize) -> Result<usize> {
        let n = self.i32(at)?;
        ensure!((0..100_000).contains(&n), "bad count {n} at {at:#x}");
        Ok(n as usize)
    }
}

fn read_node(r: &Reader, at: usize, depth: usize) -> Result<Node> {
    ensure!(depth < 64, "nodes nested too deep");
    let kind = r.i16(at)?;
    let configs = r.count(at + 8)?;
    let actions = r.count(at + 12)?;
    let nodes = r.count(at + 16)?;
    let (config_at, action_at, node_at) =
        (r.offset(at + 24)?, r.offset(at + 32)?, r.offset(at + 40)?);
    const NODE: usize = 48;
    const CONFIG: usize = 32;
    Ok(Node {
        kind,
        nodes: (0..nodes)
            .map(|i| read_node(r, node_at + i * NODE, depth + 1))
            .collect::<Result<_>>()?,
        configs: (0..configs)
            .map(|i| read_config(r, config_at + i * CONFIG))
            .collect::<Result<_>>()?,
        actions: (0..actions)
            .map(|i| read_action(r, action_at + i * ACTION))
            .collect::<Result<_>>()?,
    })
}

fn read_config(r: &Reader, at: usize) -> Result<Config> {
    let kind = r.i16(at)?;
    let actions = r.count(at + 12)?;
    let action_at = r.offset(at + 24)?;
    Ok(Config {
        kind,
        actions: (0..actions)
            .map(|i| read_action(r, action_at + i * ACTION))
            .collect::<Result<_>>()?,
    })
}

const ACTION: usize = 64;

fn read_action(r: &Reader, at: usize) -> Result<Action> {
    let kind = r.i16(at)?;
    let fields1 = r.count(at + 8)?;
    let properties1 = r.count(at + 16)?;
    let fields2 = r.count(at + 20)?;
    let properties2 = r.count(at + 28)?;
    let field_at = r.offset(at + 32)?;
    let property_at = r.offset(at + 48)?;
    let raw = |from: usize, n: usize| -> Result<Vec<u32>> {
        (0..n).map(|i| r.u32(from + i * 4)).collect()
    };
    // Properties of actions carry a modifier list: 40 bytes each.
    const PROPERTY: usize = 40;
    Ok(Action {
        kind,
        fields1: raw(field_at, fields1)?,
        fields2: raw(field_at + fields1 * 4, fields2)?,
        properties1: (0..properties1)
            .map(|i| read_property(r, property_at + i * PROPERTY, true))
            .collect::<Result<_>>()?,
        properties2: (0..properties2)
            .map(|i| read_property(r, property_at + (properties1 + i) * PROPERTY, true))
            .collect::<Result<_>>()?,
    })
}

fn read_property(r: &Reader, at: usize, modifiable: bool) -> Result<Property> {
    let type_a = r.i16(at)? as u16;
    let components = (type_a & 0b11) as usize + 1;
    let function = (type_a >> 4) & 0b1111;
    let looping = (type_a >> 12) & 1 == 1;
    let count = r.count(at + 8)?;
    let field_at = r.offset(at + 16)?;
    let fields: Vec<u32> = (0..count)
        .map(|i| r.u32(field_at + i * 4))
        .collect::<Result<_>>()?;
    let f = |i: usize| fields.get(i).map_or(0.0, |b| f32::from_bits(*b));
    let vector = |from: usize| {
        let mut v = [0.0; 4];
        for (k, slot) in v.iter_mut().enumerate().take(components) {
            *slot = f(from + k);
        }
        v
    };
    let mut modifiers = Vec::new();
    if modifiable {
        let mod_at = r.offset(at + 24)?;
        let mods = r.count(at + 32)?;
        for i in 0..mods {
            modifiers.push(read_modifier(r, mod_at + i * MODIFIER)?);
        }
    }
    let (function, keyframes) = match function {
        0 => (Function::Constant, vec![key(0.0, [0.0; 4])]),
        1 => (Function::Constant, vec![key(0.0, [1.0; 4])]),
        2 => (Function::Constant, vec![key(0.0, vector(0))]),
        3..=6 => {
            let n = fields.first().copied().unwrap_or(0) as usize;
            ensure!(n < 10_000, "bad keyframe count {n}");
            let c = components;
            let value_at = |i: usize, set: usize| vector(1 + (2 + i + set * n) * c + n);
            let keys = (0..n)
                .map(|i| Keyframe {
                    position: f(1 + 2 * c + i),
                    value: value_at(i, 0),
                    t1: if function >= 5 {
                        value_at(i, 1)
                    } else {
                        [0.0; 4]
                    },
                    t2: if function >= 5 {
                        value_at(i, 2)
                    } else {
                        [0.0; 4]
                    },
                })
                .collect();
            let function = match function {
                3 => Function::Stepped,
                4 => Function::Linear,
                5 => Function::Bezier,
                _ => Function::Hermite,
            };
            (function, keys)
        }
        7 => bail!("component Hermite properties are Armored Core 6 only"),
        other => bail!("unknown property function {other}"),
    };
    Ok(Property {
        components,
        function,
        looping,
        keyframes,
        modifiers,
    })
}

fn key(position: f32, value: [f32; 4]) -> Keyframe {
    Keyframe {
        position,
        value,
        t1: [0.0; 4],
        t2: [0.0; 4],
    }
}

const MODIFIER: usize = 32;

fn read_modifier(r: &Reader, at: usize) -> Result<Modifier> {
    let type_a = r.u16(at)?;
    let kind = ((type_a >> 12) & 0b11) << 4 | ((type_a >> 4) & 0b1111);
    let c = (type_a & 0b11) as usize + 1;
    let count = r.count(at + 8)?;
    let field_at = r.offset(at + 16)?;
    let fields: Vec<u32> = (0..count)
        .map(|i| r.u32(field_at + i * 4))
        .collect::<Result<_>>()?;
    let int = |i: usize| fields.get(i).map_or(0, |b| *b as i32);
    let f = |i: usize| fields.get(i).map_or(0.0, |b| f32::from_bits(*b));
    // A scalar modifier on a vector property applies to every component.
    let spread = |get: &dyn Fn(usize) -> f32, from: usize| {
        let mut v = [0.0; 4];
        for (k, slot) in v.iter_mut().enumerate() {
            *slot = get(from + if c == 1 { 0 } else { k.min(c - 1) });
        }
        v
    };
    let seeds = || {
        let mut s = [0; 4];
        for (k, slot) in s.iter_mut().enumerate() {
            *slot = int(if c == 1 { 0 } else { k.min(c - 1) });
        }
        s
    };
    Ok(match kind {
        21 => Modifier::Delta {
            seed: seeds(),
            max: spread(&f, c),
        },
        24 => Modifier::Range {
            seed: seeds(),
            min: spread(&f, c),
            max: spread(&f, 2 * c),
        },
        53 => Modifier::Fraction {
            seed: seeds(),
            max: spread(&f, c),
        },
        38 | 39 => Modifier::External,
        other => bail!("unknown modifier type {other}"),
    })
}

/// Every action in a node and its active config.
pub fn actions(node: &Node) -> impl Iterator<Item = &Action> {
    node.actions
        .iter()
        .chain(node.config().into_iter().flat_map(|c| c.actions.iter()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linear(keys: &[(f32, f32)], looping: bool) -> Property {
        Property {
            components: 1,
            function: Function::Linear,
            looping,
            keyframes: keys
                .iter()
                .map(|(p, v)| key(*p, [*v, 0.0, 0.0, 0.0]))
                .collect(),
            modifiers: Vec::new(),
        }
    }

    #[test]
    fn properties_interpolate_clamp_and_loop() {
        let p = linear(&[(0.0, 0.0), (1.0, 10.0), (2.0, 0.0)], false);
        assert_eq!(p.value_at(0.5)[0], 5.0);
        assert_eq!(p.value_at(1.5)[0], 5.0);
        assert_eq!(p.value_at(5.0)[0], 0.0);
        assert_eq!(p.value_at(-1.0)[0], 0.0);
        let l = linear(&[(0.0, 0.0), (1.0, 10.0)], true);
        assert!((l.value_at(1.25)[0] - 2.5).abs() < 1e-5);
        let mut s = p.clone();
        s.function = Function::Stepped;
        assert_eq!(s.value_at(1.9)[0], 10.0);
    }

    #[test]
    fn modifiers_are_stable_per_seed_and_stay_in_range() {
        let mut p = Property::constant([2.0, 0.0, 0.0, 0.0], 1);
        p.modifiers.push(Modifier::Range {
            seed: [7; 4],
            min: [-1.0; 4],
            max: [1.0; 4],
        });
        for seed in 0..200 {
            let v = p.scalar(0.0, seed);
            assert!((1.0..=3.0).contains(&v), "{v}");
            assert_eq!(v, p.scalar(0.0, seed));
        }
        assert_ne!(p.scalar(0.0, 1), p.scalar(0.0, 2));
    }

    #[test]
    fn schema_knows_the_sprite_actions() {
        let b = schema(603).unwrap();
        assert_eq!(b.name, "BillboardEx");
        assert_eq!(b.properties1[0].0, "texture");
        assert_eq!(schema(300).unwrap().name, "PeriodicEmitter");
    }

    /// `FXR_FILE=…/f000621960.fxr cargo test -p veyveytool-fxr -- --ignored`
    #[test]
    #[ignore]
    fn reads_a_real_effect() {
        let path = std::env::var("FXR_FILE").expect("FXR_FILE");
        let fxr = read(&std::fs::read(path).unwrap()).unwrap();
        fn walk(n: &Node, depth: usize) {
            let names: Vec<_> = actions(n).map(|a| a.name()).collect();
            println!("{}{} {:?}", "  ".repeat(depth), n.kind, names);
            for c in &n.nodes {
                walk(c, depth + 1);
            }
        }
        walk(&fxr.root, 0);
    }
}
