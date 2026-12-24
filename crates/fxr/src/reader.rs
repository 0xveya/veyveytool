use super::*;
use std::cell::Cell;

/// Read an FXR file.
pub fn read(data: &[u8]) -> Result<Fxr> {
    let r = Reader {
        data,
        base: 0,
        // Records may share others, but not so many that a small file unfolds
        // into gigabytes.
        left: Cell::new(data.len().saturating_mul(UNFOLD)),
    };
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
        ..r
    };
    let root = read_node(&r, node_offset, 0).context("read nodes")?;
    Ok(Fxr { id, root })
}

/// How many times over a file may be read.
const UNFOLD: usize = 8;

struct Reader<'a> {
    data: &'a [u8],
    base: u64,
    /// Bytes that may still be read.
    left: Cell<usize>,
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
        self.spend(bytes)?;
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
    fn spend(&self, bytes: usize) -> Result<()> {
        let left = self.left.get().checked_sub(bytes);
        self.left
            .set(left.context("the file repeats itself too often")?);
        Ok(())
    }
    /// Reads `count` records of `size` bytes from `at` on.
    fn records<T>(
        &self,
        (at, count, size): (usize, usize, usize),
        read: impl Fn(usize) -> Result<T>,
    ) -> Result<Vec<T>> {
        if count == 0 {
            return Ok(Vec::new());
        }
        let bytes = count * size;
        self.slice(at, bytes)?;
        self.spend(bytes)?;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            out.push(read(at + i * size)?);
        }
        Ok(out)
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
    let child_nodes = r.records((node_at, nodes, NODE), |at| read_node(r, at, depth + 1))?;
    let child_configs = r.records((config_at, configs, CONFIG), |at| read_config(r, at))?;
    let child_actions = r.records((action_at, actions, ACTION), |at| read_action(r, at))?;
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
    let actions = r.records((action_at, actions, ACTION), |at| read_action(r, at))?;
    Ok(Config { kind, actions })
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
    let property = |at| read_property(r, at);
    let properties1 = r.records((property_at, properties1_n, PROPERTY), property)?;
    let after = property_at.wrapping_add(properties1_n * PROPERTY);
    let properties2 = r.records((after, properties2_n, PROPERTY), property)?;
    Ok(Action {
        kind,
        fields1,
        fields2,
        properties1,
        properties2,
    })
}

fn read_property(r: &Reader, at: usize) -> Result<Property> {
    let type_a = r.i16(at)? as u16;
    let components = (type_a & 0b11) as usize + 1;
    let function = (type_a >> 4) & 0b1111;
    let looping = (type_a >> 12) & 1 == 1;
    let modifiers = (r.offset(at + 24)?, r.count(at + 32)?, MODIFIER);
    let modifiers = r.records(modifiers, |at| read_modifier(r, at))?;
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
            ensure!(n < 10_000 && n <= count, "bad keyframe count {n}");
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

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: usize = 0x40;
    const NODE: usize = 48;

    fn put(file: &mut [u8], at: usize, bytes: &[u8]) {
        file[at..at + bytes.len()].copy_from_slice(bytes);
    }

    /// A file of `count` nodes in a row, which `set` connects.
    fn nodes(count: usize, set: impl Fn(&mut [u8], usize, usize)) -> Vec<u8> {
        let mut file = vec![0; FIRST + count * NODE];
        put(&mut file, 0, b"FXR\0");
        put(&mut file, 6, &5u16.to_le_bytes());
        // Its state list says that the file was loaded at address 0.
        put(&mut file, 16, &0x30u32.to_le_bytes());
        put(&mut file, 40, &(FIRST as u32).to_le_bytes());
        for i in 0..count {
            let at = FIRST + i * NODE;
            put(&mut file, at, &(i as u16).to_le_bytes());
            set(&mut file, i, at);
        }
        file
    }

    fn children(file: &mut [u8], at: usize, count: u32, first: usize) {
        put(file, at + 16, &count.to_le_bytes());
        put(file, at + 40, &(first as u64).to_le_bytes());
    }

    #[test]
    fn nodes_are_read_in_order() {
        let file = nodes(3, |file, i, at| {
            if i == 0 {
                children(file, at, 2, FIRST + NODE);
            }
        });
        let root = read(&file).unwrap().root;
        let kinds: Vec<_> = root.nodes.iter().map(|node| node.kind).collect();
        assert_eq!(kinds, [1, 2]);
    }

    #[test]
    fn a_small_file_never_unfolds_into_a_huge_one() {
        // Each node has the next one twice, which makes 2^40 of them.
        let twice = nodes(42, |file, i, at| {
            if i < 40 {
                children(file, at, 2, at + NODE);
                put(file, at + NODE, &(i as u16 + 1).to_le_bytes());
            }
        });
        let error = format!("{:#}", read(&twice).unwrap_err());
        assert!(error.contains("too often"), "{error}");
        let itself = nodes(1, |file, _, at| children(file, at, 1, at));
        assert!(read(&itself).is_err());
    }

    #[test]
    fn counts_and_offsets_past_the_end_are_errors() {
        for (count, first) in [
            (99_999, FIRST),
            (u32::MAX, FIRST),
            (1, usize::MAX),
            (2, usize::MAX - NODE),
        ] {
            let file = nodes(1, |file, _, at| children(file, at, count, first));
            assert!(read(&file).is_err());
        }
        let whole = nodes(1, |_, _, _| {});
        for end in 0..whole.len() {
            assert!(read(&whole[..end]).is_err());
        }
    }
}
