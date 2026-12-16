use super::*;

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
pub(super) fn key(position: f32, value: [f32; 4]) -> Keyframe {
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
