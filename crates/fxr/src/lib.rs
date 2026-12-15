//! FromSoftware FXR effect files (Elden Ring, FXR version 5): the node tree
//! of an effect, each node's configs and actions, and the keyframed
//! properties those actions animate. Layout, action names and field types
//! follow EvenTorset's `@cccode/fxr` (public domain); `src/schema.rs` is
//! generated from its `actions.json` by `tools/schema.py`.
use anyhow::{Context, Result, bail, ensure};
use glam::Vec4;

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
    #[inline(always)]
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

const LUT_LEN: usize = 768;
const LUT_NONE: u8 = u8::MAX;

/// Compile-time O(1) lookup table for all common action kinds (`0..768`).
const SCHEMA_LUT: [u8; LUT_LEN] = {
    let mut table = [LUT_NONE; LUT_LEN];
    let mut i = 0;
    while i < schema::ACTIONS.len() {
        let k = schema::ACTIONS[i].kind;
        if k >= 0 && (k as usize) < LUT_LEN {
            table[k as usize] = i as u8;
        }
        i += 1;
    }
    table
};

/// The layout of action type `kind`, if known.
#[inline]
pub fn schema(kind: i16) -> Option<&'static ActionSchema> {
    if kind >= 0 && (kind as usize) < LUT_LEN {
        let idx = SCHEMA_LUT[kind as usize];
        return if idx != LUT_NONE {
            Some(&schema::ACTIONS[idx as usize])
        } else {
            None
        };
    }
    schema::ACTIONS
        .binary_search_by_key(&kind, |a| a.kind)
        .ok()
        .map(|i| &schema::ACTIONS[i])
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
    #[inline]
    pub fn duration(&self) -> f32 {
        self.keyframes.last().map_or(0.0, |k| k.position)
    }

    /// The value at `at` without modifiers.
    #[inline]
    pub fn value_at(&self, at: f32) -> [f32; 4] {
        let keys = &self.keyframes;
        let Some(first) = keys.first() else {
            return [0.0; 4];
        };
        if keys.len() == 1 || self.function == Function::Constant {
            return first.value;
        }
        let duration = keys[keys.len() - 1].position;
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
        let next = if keys.len() > 8 {
            let idx = keys.partition_point(|k| k.position <= at);
            if idx < keys.len() { Some(idx) } else { None }
        } else {
            keys.iter().position(|k| k.position > at)
        };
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
        let v1 = Vec4::from_array(a.value);
        let v2 = Vec4::from_array(b.value);
        let res = match self.function {
            Function::Bezier => {
                let p1 = v1 + Vec4::from_array(a.t1) / 3.0;
                let p2 = v2 - Vec4::from_array(b.t2) / 3.0;
                cubic_bezier4(v1, p1, p2, v2, x)
            }
            // Hermite properties store tangent angles without magnitudes;
            // a smooth ease is close enough for effects.
            Function::Hermite => {
                let t = x * x * (3.0 - 2.0 * x);
                v1 + (v2 - v1) * t
            }
            _ => v1 + (v2 - v1) * x,
        };
        let mut out = res.to_array();
        if self.components < 4 {
            for slot in &mut out[self.components..] {
                *slot = 0.0;
            }
        }
        out
    }

    /// The value at `at` with its random modifiers rolled for `seed`.
    #[inline]
    pub fn sample(&self, at: f32, seed: u32) -> [f32; 4] {
        let base = self.value_at(at);
        if self.modifiers.is_empty() {
            return base;
        }
        if self.components == 1 {
            let mut v = base;
            for (m, modifier) in self.modifiers.iter().enumerate() {
                match *modifier {
                    Modifier::Delta { seed: s, max } => {
                        let r = unit(seed, m as u32, 0, s[0] as u32);
                        v[0] += (r * 2.0 - 1.0) * max[0];
                    }
                    Modifier::Range { seed: s, min, max } => {
                        let r = unit(seed, m as u32, 0, s[0] as u32);
                        v[0] += min[0] + (max[0] - min[0]) * r;
                    }
                    Modifier::Fraction { seed: s, max } => {
                        let r = unit(seed, m as u32, 0, s[0] as u32);
                        v[0] *= 1.0 + (r * 2.0 - 1.0) * max[0];
                    }
                    Modifier::External => {}
                }
            }
            return v;
        }
        let mut v = Vec4::from_array(base);
        for (m, modifier) in self.modifiers.iter().enumerate() {
            match *modifier {
                Modifier::Delta { seed: s, max } => {
                    let r = unit4(seed, m as u32, s);
                    v += (r * 2.0 - Vec4::ONE) * Vec4::from_array(max);
                }
                Modifier::Range { seed: s, min, max } => {
                    let r = unit4(seed, m as u32, s);
                    let min_v = Vec4::from_array(min);
                    v += min_v + (Vec4::from_array(max) - min_v) * r;
                }
                Modifier::Fraction { seed: s, max } => {
                    let r = unit4(seed, m as u32, s);
                    v *= Vec4::ONE + (r * 2.0 - Vec4::ONE) * Vec4::from_array(max);
                }
                Modifier::External => {}
            }
        }
        let mut out = v.to_array();
        if self.components < 4 {
            out[self.components..].copy_from_slice(&base[self.components..]);
        }
        out
    }

    #[inline]
    pub fn scalar(&self, at: f32, seed: u32) -> f32 {
        self.sample(at, seed)[0]
    }
}

#[inline(always)]
fn cubic_bezier4(p0: Vec4, p1: Vec4, p2: Vec4, p3: Vec4, t: f32) -> Vec4 {
    let k = 1.0 - t;
    k * (k * k * p0 + (3.0 * t) * (k * p1 + t * p2)) + (t * t * t) * p3
}

/// A stable pseudo-random number in 0..1 for the given inputs.
#[inline]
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

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.1")]
#[inline]
unsafe fn unit4_sse41(a: u32, b: u32, salt: [i32; 4]) -> Vec4 {
    use std::arch::x86_64::*;
    let ab = a.wrapping_mul(0x9E37_79B9) ^ b.wrapping_mul(0x85EB_CA6B);
    let base = _mm_set1_epi32(ab as i32);
    let c_mul = _mm_setr_epi32(
        0,
        0xC2B2_AE35u32 as i32,
        (2u32.wrapping_mul(0xC2B2_AE35)) as i32,
        (3u32.wrapping_mul(0xC2B2_AE35)) as i32,
    );
    let d_vec = unsafe { _mm_loadu_si128(salt.as_ptr() as *const __m128i) };
    let d_mul = _mm_mullo_epi32(d_vec, _mm_set1_epi32(0x27D4_EB2Fu32 as i32));
    let mut h = _mm_xor_si128(_mm_xor_si128(base, c_mul), d_mul);
    h = _mm_xor_si128(h, _mm_srli_epi32::<15>(h));
    h = _mm_mullo_epi32(h, _mm_set1_epi32(0x2C1B_3C6Du32 as i32));
    h = _mm_xor_si128(h, _mm_srli_epi32::<12>(h));
    h = _mm_mullo_epi32(h, _mm_set1_epi32(0x297A_2D39u32 as i32));
    h = _mm_xor_si128(h, _mm_srli_epi32::<15>(h));
    // `h >> 8` is in `0..2^24` (non-negative i32), and `1 / 2^24` is an exact power of 2.
    let f = _mm_mul_ps(
        _mm_cvtepi32_ps(_mm_srli_epi32::<8>(h)),
        _mm_set1_ps(1.0 / (1u32 << 24) as f32),
    );
    let mut out = [0.0f32; 4];
    unsafe { _mm_storeu_ps(out.as_mut_ptr(), f) };
    Vec4::from_array(out)
}

/// Computes `[unit(a, b, 0, salt[0]), ..., unit(a, b, 3, salt[3])]` in parallel.
#[inline]
fn unit4(a: u32, b: u32, salt: [i32; 4]) -> Vec4 {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("sse4.1") {
        // SAFETY: SSE4.1 verified at runtime.
        return unsafe { unit4_sse41(a, b, salt) };
    }
    Vec4::new(
        unit(a, b, 0, salt[0] as u32),
        unit(a, b, 1, salt[1] as u32),
        unit(a, b, 2, salt[2] as u32),
        unit(a, b, 3, salt[3] as u32),
    )
}

impl Action {
    #[inline]
    pub fn schema(&self) -> Option<&'static ActionSchema> {
        schema(self.kind)
    }

    #[inline]
    pub fn name(&self) -> &'static str {
        self.schema().map_or("?", |s| s.name)
    }

    /// A property by its `@cccode/fxr` name.
    #[inline]
    pub fn property(&self, name: &str) -> Option<(&Property, Arg)> {
        let s = self.schema()?;
        if let Some(i) = s.properties1.iter().position(|(n, _)| *n == name) {
            return self.properties1.get(i).map(|p| (p, s.properties1[i].1));
        }
        let i = s.properties2.iter().position(|(n, _)| *n == name)?;
        self.properties2.get(i).map(|p| (p, s.properties2[i].1))
    }

    /// The raw slots of a field by name, with its type.
    #[inline]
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

    #[inline]
    pub fn int(&self, name: &str, default: i32) -> i32 {
        self.field(name).map_or(default, |(r, _)| r[0] as i32)
    }

    #[inline]
    pub fn float(&self, name: &str, default: f32) -> f32 {
        self.field(name)
            .map_or(default, |(r, _)| f32::from_bits(r[0]))
    }

    #[inline]
    pub fn bool(&self, name: &str, default: bool) -> bool {
        self.field(name).map_or(default, |(r, _)| r[0] != 0)
    }

    #[inline]
    pub fn vec3(&self, name: &str) -> [f32; 3] {
        self.field(name).map_or([0.0; 3], |(r, _)| {
            [0, 1, 2].map(|i| r.get(i).map_or(0.0, |b| f32::from_bits(*b)))
        })
    }
}

impl Node {
    /// The config used in the default state (`StateConfigMap`'s first entry).
    #[inline]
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
    #[inline]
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

impl<'a> Reader<'a> {
    #[inline(always)]
    fn slice(&self, at: usize, len: usize) -> Result<&'a [u8]> {
        at.checked_add(len)
            .filter(|&end| end <= self.data.len())
            .map(|end| &self.data[at..end])
            .with_context(|| format!("read past the end at {at:#x}"))
    }
    #[inline(always)]
    fn u32_slice(&self, at: usize, count: usize) -> Result<&'a [u8]> {
        if count == 0 {
            return Ok(&[]);
        }
        let bytes = count
            .checked_mul(4)
            .with_context(|| format!("read past the end at {at:#x}"))?;
        self.slice(at, bytes)
    }
    #[inline(always)]
    fn bytes<const N: usize>(&self, at: usize) -> Result<[u8; N]> {
        self.slice(at, N)?
            .try_into()
            .with_context(|| format!("read past the end at {at:#x}"))
    }
    #[inline(always)]
    fn u16(&self, at: usize) -> Result<u16> {
        Ok(u16::from_le_bytes(self.bytes(at)?))
    }
    #[inline(always)]
    fn i16(&self, at: usize) -> Result<i16> {
        Ok(i16::from_le_bytes(self.bytes(at)?))
    }
    #[inline(always)]
    fn u32(&self, at: usize) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(at)?))
    }
    #[inline(always)]
    fn i32(&self, at: usize) -> Result<i32> {
        Ok(i32::from_le_bytes(self.bytes(at)?))
    }
    #[inline(always)]
    fn u64(&self, at: usize) -> Result<u64> {
        Ok(u64::from_le_bytes(self.bytes(at)?))
    }
    #[inline(always)]
    fn offset(&self, at: usize) -> Result<usize> {
        Ok(self.u64(at)?.wrapping_sub(self.base) as usize)
    }
    #[inline(always)]
    fn count(&self, at: usize) -> Result<usize> {
        let n = self.i32(at)?;
        ensure!((0..100_000).contains(&n), "bad count {n} at {at:#x}");
        Ok(n as usize)
    }
}

#[inline(always)]
fn field_u32(bytes: &[u8], count: usize, i: usize) -> u32 {
    if i < count {
        let o = i * 4;
        u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]])
    } else {
        0
    }
}

#[inline(always)]
fn field_f32(bytes: &[u8], count: usize, i: usize) -> f32 {
    f32::from_bits(field_u32(bytes, count, i))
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
    let mut child_nodes = Vec::with_capacity(nodes);
    for i in 0..nodes {
        child_nodes.push(read_node(r, node_at + i * NODE, depth + 1)?);
    }
    let mut child_configs = Vec::with_capacity(configs);
    for i in 0..configs {
        child_configs.push(read_config(r, config_at + i * CONFIG)?);
    }
    let mut child_actions = Vec::with_capacity(actions);
    for i in 0..actions {
        child_actions.push(read_action(r, action_at + i * ACTION)?);
    }
    Ok(Node {
        kind,
        nodes: child_nodes,
        configs: child_configs,
        actions: child_actions,
    })
}

fn read_config(r: &Reader, at: usize) -> Result<Config> {
    let kind = r.i16(at)?;
    let actions = r.count(at + 12)?;
    let action_at = r.offset(at + 24)?;
    let mut list = Vec::with_capacity(actions);
    for i in 0..actions {
        list.push(read_action(r, action_at + i * ACTION)?);
    }
    Ok(Config {
        kind,
        actions: list,
    })
}

const ACTION: usize = 64;

fn read_action(r: &Reader, at: usize) -> Result<Action> {
    let kind = r.i16(at)?;
    let fields1_n = r.count(at + 8)?;
    let properties1_n = r.count(at + 16)?;
    let fields2_n = r.count(at + 20)?;
    let properties2_n = r.count(at + 28)?;
    let field_at = r.offset(at + 32)?;
    let property_at = r.offset(at + 48)?;
    let raw = |from: usize, n: usize| -> Result<Vec<u32>> {
        let slice = r.u32_slice(from, n)?;
        Ok(slice
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&c| u32::from_le_bytes(c))
            .collect())
    };
    // Properties of actions carry a modifier list: 40 bytes each.
    const PROPERTY: usize = 40;
    let fields1 = raw(field_at, fields1_n)?;
    let fields2 = raw(field_at + fields1_n * 4, fields2_n)?;
    let mut properties1 = Vec::with_capacity(properties1_n);
    for i in 0..properties1_n {
        properties1.push(read_property(r, property_at + i * PROPERTY, true)?);
    }
    let mut properties2 = Vec::with_capacity(properties2_n);
    for i in 0..properties2_n {
        properties2.push(read_property(
            r,
            property_at + (properties1_n + i) * PROPERTY,
            true,
        )?);
    }
    Ok(Action {
        kind,
        fields1,
        fields2,
        properties1,
        properties2,
    })
}

fn read_property(r: &Reader, at: usize, modifiable: bool) -> Result<Property> {
    let type_a = r.i16(at)? as u16;
    let components = (type_a & 0b11) as usize + 1;
    let function = (type_a >> 4) & 0b1111;
    let looping = (type_a >> 12) & 1 == 1;
    let modifiers = if modifiable {
        let mod_at = r.offset(at + 24)?;
        let mods = r.count(at + 32)?;
        if mods > 0 {
            r.slice(mod_at, mods * MODIFIER)?;
        }
        let mut out = Vec::with_capacity(mods);
        for i in 0..mods {
            out.push(read_modifier(r, mod_at + i * MODIFIER)?);
        }
        out
    } else {
        Vec::new()
    };
    let (function, keyframes) = match function {
        0 => (Function::Constant, vec![key(0.0, [0.0; 4])]),
        1 => (Function::Constant, vec![key(0.0, [1.0; 4])]),
        2 => {
            let count = r.count(at + 8)?;
            let field_at = r.offset(at + 16)?;
            let field_bytes = r.u32_slice(field_at, count)?;
            let mut v = [0.0; 4];
            for (k, slot) in v.iter_mut().enumerate().take(components) {
                *slot = field_f32(field_bytes, count, k);
            }
            (Function::Constant, vec![key(0.0, v)])
        }
        3..=6 => {
            let count = r.count(at + 8)?;
            let field_at = r.offset(at + 16)?;
            let field_bytes = r.u32_slice(field_at, count)?;
            let n = field_u32(field_bytes, count, 0) as usize;
            ensure!(n < 10_000, "bad keyframe count {n}");
            let c = components;
            let vector = |from: usize| {
                let mut v = [0.0; 4];
                for (k, slot) in v.iter_mut().enumerate().take(c) {
                    *slot = field_f32(field_bytes, count, from + k);
                }
                v
            };
            let value_at = |i: usize, set: usize| vector(1 + (2 + i + set * n) * c + n);
            let mut keys = Vec::with_capacity(n);
            for i in 0..n {
                keys.push(Keyframe {
                    position: field_f32(field_bytes, count, 1 + 2 * c + i),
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
                });
            }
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

#[inline(always)]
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
    let field_bytes = r.u32_slice(field_at, count)?;
    // A scalar modifier on a vector property applies to every component.
    let spread = |from: usize| {
        let mut v = [0.0; 4];
        for (k, slot) in v.iter_mut().enumerate() {
            *slot = field_f32(
                field_bytes,
                count,
                from + if c == 1 { 0 } else { k.min(c - 1) },
            );
        }
        v
    };
    let seeds = || {
        let mut s = [0; 4];
        for (k, slot) in s.iter_mut().enumerate() {
            *slot = field_u32(field_bytes, count, if c == 1 { 0 } else { k.min(c - 1) }) as i32;
        }
        s
    };
    Ok(match kind {
        21 => Modifier::Delta {
            seed: seeds(),
            max: spread(c),
        },
        24 => Modifier::Range {
            seed: seeds(),
            min: spread(c),
            max: spread(2 * c),
        },
        53 => Modifier::Fraction {
            seed: seeds(),
            max: spread(c),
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
        for a in schema::ACTIONS {
            let got = schema(a.kind).expect("schema entry missing");
            assert_eq!(got.kind, a.kind);
            assert_eq!(got.name, a.name);
        }
        assert!(schema(-1).is_none());
        assert!(schema(999).is_none());
        assert!(schema(25000).is_none());
    }

    #[test]
    fn simd_unit4_and_vec4_property_evaluation_are_bit_exact() {
        for seed in [0u32, 1, 42, 0xDEAD_BEEF, u32::MAX] {
            for m in [0u32, 1, 7] {
                let salt = [0, -1, 123456, i32::MIN];
                let v = unit4(seed, m, salt).to_array();
                for i in 0..4 {
                    assert_eq!(
                        v[i].to_bits(),
                        unit(seed, m, i as u32, salt[i] as u32).to_bits()
                    );
                }
            }
        }

        // Long keyframe curve (> 8 entries to exercise partition_point) with Bezier + modifiers
        let keys: Vec<Keyframe> = (0..16)
            .map(|i| Keyframe {
                position: i as f32 * 0.25,
                value: [i as f32, i as f32 * -0.5, 1.0 + i as f32 * 0.1, 0.5],
                t1: [0.3, -0.2, 0.1, 0.4],
                t2: [-0.1, 0.5, -0.3, 0.2],
            })
            .collect();
        let mut prop = Property {
            components: 4,
            function: Function::Bezier,
            looping: false,
            keyframes: keys,
            modifiers: vec![
                Modifier::Delta {
                    seed: [1, 2, 3, 4],
                    max: [0.25, 0.5, 0.75, 0.1],
                },
                Modifier::Fraction {
                    seed: [9, 8, 7, 6],
                    max: [0.1, 0.2, 0.3, 0.4],
                },
            ],
        };
        let t = 2.1;
        let got = prop.sample(t, 99);
        // Scalar reference
        let a = &prop.keyframes[8];
        let b = &prop.keyframes[9];
        let x = (t - a.position) / (b.position - a.position);
        let k = 1.0 - x;
        let mut expected = [0.0f32; 4];
        for i in 0..4 {
            let p0 = a.value[i];
            let p1 = p0 + a.t1[i] / 3.0;
            let p3 = b.value[i];
            let p2 = p3 - b.t2[i] / 3.0;
            let mut v = k * (k * k * p0 + 3.0 * x * (k * p1 + x * p2)) + x * x * x * p3;
            let r0 = unit(99, 0, i as u32, [1, 2, 3, 4][i] as u32);
            v += (r0 * 2.0 - 1.0) * [0.25, 0.5, 0.75, 0.1][i];
            let r1 = unit(99, 1, i as u32, [9, 8, 7, 6][i] as u32);
            v *= 1.0 + (r1 * 2.0 - 1.0) * [0.1, 0.2, 0.3, 0.4][i];
            expected[i] = v;
        }
        for i in 0..4 {
            assert_eq!(got[i].to_bits(), expected[i].to_bits(), "lane {i}");
        }

        // Hermite check
        prop.function = Function::Hermite;
        prop.modifiers.clear();
        let h_got = prop.value_at(t);
        let smooth = x * x * (3.0 - 2.0 * x);
        for i in 0..4 {
            let exp = a.value[i] + (b.value[i] - a.value[i]) * smooth;
            assert_eq!(h_got[i].to_bits(), exp.to_bits(), "hermite lane {i}");
        }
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
