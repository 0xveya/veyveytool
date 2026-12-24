use super::*;
use anyhow::{Context, Result, bail, ensure};
use veyveytool_arena::{ArenaHashMap, ArenaVec};
use veyveytool_formats::budget::Budget;
use veyveytool_formats::reader::{decode_utf16le, find_utf16_nul};

struct R<'a> {
    d: &'a [u8],
    long: bool,
    base: usize,
    budget: Budget,
    /// Entries of condition lists to look at when counting who refers to what.
    lookups: Budget,
}

/// In bytes. The largest scripts of the games take a few MB.
const BUDGET: usize = 256 << 20;
/// The largest scripts of the games have some ten thousand conditions.
const LOOKUPS: usize = 16 << 20;

impl R<'_> {
    #[inline]
    fn i32(&self, p: usize) -> Result<i32> {
        let end = p.checked_add(4).context("truncated")?;
        let b = self.d.get(p..end).context("truncated")?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    #[inline]
    fn i64(&self, p: usize) -> Result<i64> {
        let end = p.checked_add(8).context("truncated")?;
        let b = self.d.get(p..end).context("truncated")?;
        Ok(i64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }
    /// A varint field `k` of a record at `p`.
    #[inline]
    fn var(&self, p: usize, k: usize) -> Result<i64> {
        if self.long {
            self.i64(p + k * 8)
        } else {
            Ok(self.i32(p + k * 4)? as i64)
        }
    }
    #[inline]
    fn at(&self, offset: i64) -> Result<usize> {
        ensure!(offset >= 0, "negative offset");
        Ok(self.base + offset as usize)
    }
    fn commands(&self, offset: i64, count: i64) -> Result<Vec<Command>> {
        if count <= 0 {
            return Ok(Vec::new());
        }
        let size = if self.long { 0x18 } else { 0x10 };
        let step = if self.long { 0x10 } else { 0x8 };
        let start = self.at(offset)?;
        let n_cmds = count.clamp(0, 10_000) as usize;
        self.budget.take(n_cmds * size_of::<Command>())?;
        let mut out = Vec::with_capacity(n_cmds);
        for i in 0..n_cmds {
            let p = start + i * size;
            let bank = self.i32(p)?;
            let id = self.i32(p + 4)?;
            let (args_at, n) = (self.var(p + 8, 0)?, self.var(p + 8, 1)?);
            if n <= 0 {
                out.push(Command {
                    bank,
                    id,
                    args: Vec::new(),
                });
                continue;
            }
            let args_start = self.at(args_at)?;
            let n_args = n.clamp(0, 64) as usize;
            self.budget.take(n_args * size_of::<Vec<u8>>())?;
            let mut args = Vec::with_capacity(n_args);
            for k in 0..n_args {
                let q = args_start + k * step;
                let (off, len) = (self.var(q, 0)?, self.var(q, 1)?);
                let s = self.at(off)?;
                let l = len.max(0) as usize;
                let end = s.checked_add(l).context("argument")?;
                self.budget.take(l)?;
                args.push(self.d.get(s..end).context("argument")?.to_vec());
            }
            out.push(Command { bank, id, args });
        }
        Ok(out)
    }

    fn count_condition_refs(
        &self,
        offset: i64,
        depth: usize,
        refs: &mut ArenaHashMap<'_, i64, u32>,
    ) -> Result<()> {
        if depth >= 16 {
            return Ok(());
        }
        let c = refs.entry(offset).or_insert(0);
        *c = c.saturating_add(1);
        if *c > 1 {
            return Ok(());
        }
        let p = self.at(offset)?;
        let subs_at = self.var(p, 3)?;
        let subs_n = self.var(p, 4)?;
        if subs_n > 0 {
            let stride = if self.long { 8 } else { 4 };
            let sub_base = self.at(subs_at)?;
            let count = subs_n.min(10_000) as usize;
            self.lookups.take(count)?;
            for i in 0..count {
                let off = self.var(sub_base + i * stride, 0)?;
                self.count_condition_refs(off, depth + 1, refs)?;
            }
        }
        Ok(())
    }

    fn condition(
        &self,
        offset: i64,
        depth: usize,
        refs: &ArenaHashMap<'_, i64, u32>,
        cache: &mut ArenaHashMap<'_, i64, usize>,
        pool: &mut ArenaVec<'_, Shared>,
    ) -> Result<(Condition, u8)> {
        ensure!(depth < 16, "conditions nest too deep");
        if let Some(&idx) = cache.get(&offset) {
            let Shared {
                ref cond,
                sub_depth,
                size,
            } = pool[idx];
            self.budget.take(size)?;
            ensure!(
                depth + usize::from(sub_depth) < 16,
                "conditions nest too deep"
            );
            return Ok((cond.clone(), sub_depth));
        }
        let before = self.budget.left();
        let p = self.at(offset)?;
        let state_offset = self.var(p, 0)?;
        let pass = self.commands(self.var(p, 1)?, self.var(p, 2)?)?;
        let subs_at = self.var(p, 3)?;
        let subs_n = self.var(p, 4)?;
        let eval_len = self.var(p, 6)?.max(0) as usize;
        let evaluator = if eval_len == 0 {
            Vec::new()
        } else {
            let eval_at = self.at(self.var(p, 5)?)?;
            let end = eval_at.checked_add(eval_len).context("evaluator")?;
            self.budget.take(eval_len)?;
            self.d.get(eval_at..end).context("evaluator")?.to_vec()
        };
        let mut max_sub_depth = 0u8;
        let subconditions = if subs_n <= 0 {
            Vec::new()
        } else {
            let stride = if self.long { 8 } else { 4 };
            let sub_base = self.at(subs_at)?;
            let count = subs_n.min(10_000) as usize;
            self.budget.take(count * size_of::<Condition>())?;
            let mut subs = Vec::with_capacity(count);
            for i in 0..count {
                let off = self.var(sub_base + i * stride, 0)?;
                let (c, sd) = self.condition(off, depth + 1, refs, cache, pool)?;
                max_sub_depth = max_sub_depth.max(sd.saturating_add(1));
                subs.push(c);
            }
            subs
        };
        // The target is a state's offset: its id is its first field.
        let target = if state_offset < 0 {
            None
        } else {
            Some(self.var(self.at(state_offset)?, 0)?)
        };
        let cond = Condition {
            target,
            pass,
            subconditions,
            evaluator,
        };
        // Only clone into the memoization pool if this condition is actually shared (>1 ref).
        if refs.get(&offset).copied().unwrap_or(0) > 1 {
            let idx = pool.len();
            let size = before - self.budget.left();
            pool.push(Shared {
                cond: cond.clone(),
                sub_depth: max_sub_depth,
                size,
            });
            cache.insert(offset, idx);
        }
        Ok((cond, max_sub_depth))
    }
}

/// A condition that more than one state or condition has.
struct Shared {
    cond: Condition,
    /// How deep the conditions below it go.
    sub_depth: u8,
    /// What a copy takes from the budget.
    size: usize,
}

pub fn parse(data: &[u8]) -> Result<Esd> {
    let magic = data.get(0..4).context("empty file")?;
    let long = match magic {
        b"fsSL" => true,
        b"fSSL" => false,
        _ => bail!("not an ESD file"),
    };
    let base = 0x6C;
    let r = R {
        d: data,
        long,
        base,
        budget: Budget::new(BUDGET),
        lookups: Budget::new(LOOKUPS),
    };
    let group_count = r.i32(0x28)?.max(0) as usize;
    let state_size = if long { 0x48 } else { 0x24 };
    // Data block: 1, four unknowns, (long: a zero), then the group table.
    let mut p = base + 4 + 16 + if long { 4 } else { 0 };
    let groups_at = r.var(p, 0)?;
    let name_at = r.var(p, 2)?;
    let name_len = r.var(p, 3)?;
    p = r.at(groups_at)?;
    let name = if name_len > 0 {
        let slice = data.get(r.at(name_at)?..).unwrap_or_default();
        let end = find_utf16_nul(slice).unwrap_or(slice.len() & !1);
        Some(decode_utf16le(&slice[..end]))
    } else {
        None
    };
    let group_size = if long { 0x20 } else { 0x10 };
    let stride = if long { 8 } else { 4 };
    scratch_small(|arena| {
        let mut cond_refs: ArenaHashMap<i64, u32> = arena.map();
        for g in 0..group_count {
            let at = p + g * group_size;
            let states_at = r.var(at, 1)?;
            let count = r.var(at, 2)?;
            let n_states = count.clamp(0, 10_000) as usize;
            r.lookups.take(n_states)?;
            r.budget.take(n_states * size_of::<State>())?;
            let states_base = if n_states > 0 { r.at(states_at)? } else { 0 };
            for i in 0..n_states {
                let s = states_base + i * state_size;
                let conds_at = r.var(s, 1)?;
                let conds_n = r.var(s, 2)?;
                if conds_n > 0 {
                    let cb = r.at(conds_at)?;
                    let cn = conds_n.min(10_000) as usize;
                    r.lookups.take(cn)?;
                    for k in 0..cn {
                        let off = r.var(cb + k * stride, 0)?;
                        r.count_condition_refs(off, 0, &mut cond_refs)?;
                    }
                }
            }
        }
        let mut cond_cache: ArenaHashMap<i64, usize> = arena.map();
        let mut cond_pool: ArenaVec<Shared> = arena.vec();
        let mut groups = BTreeMap::new();
        for g in 0..group_count {
            let at = p + g * group_size;
            let id = r.var(at, 0)?;
            let states_at = r.var(at, 1)?;
            let count = r.var(at, 2)?;
            let n_states = count.clamp(0, 10_000) as usize;
            let mut states = BTreeMap::new();
            let states_base = if n_states > 0 { r.at(states_at)? } else { 0 };
            for i in 0..n_states {
                let s = states_base + i * state_size;
                let conds_at = r.var(s, 1)?;
                let conds_n = r.var(s, 2)?;
                let conditions = if conds_n <= 0 {
                    Vec::new()
                } else {
                    let cb = r.at(conds_at)?;
                    let cn = conds_n.min(10_000) as usize;
                    r.budget.take(cn * size_of::<Condition>())?;
                    let mut list = Vec::with_capacity(cn);
                    for k in 0..cn {
                        let off = r.var(cb + k * stride, 0)?;
                        let (c, _) =
                            r.condition(off, 0, &cond_refs, &mut cond_cache, &mut cond_pool)?;
                        list.push(c);
                    }
                    list
                };
                let state = State {
                    id: r.var(s, 0)?,
                    conditions,
                    entry: r.commands(r.var(s, 3)?, r.var(s, 4)?)?,
                    exit: r.commands(r.var(s, 5)?, r.var(s, 6)?)?,
                    during: r.commands(r.var(s, 7)?, r.var(s, 8)?)?,
                };
                states.insert(state.id, state);
            }
            groups.insert(id, states);
        }
        Ok(Esd { name, groups })
    })
}
