//! FromSoftware ezstate (`.esd`) state machines: Dark Souls II keeps its
//! enemy AI in them (`/ezstate/ai333000.esd`) instead of Lua.
//!
//! [`parse`] reads the state groups, states, conditions and commands of the
//! 64-bit (`fsSL`) and 32-bit (`fSSL`) layouts; [`decompile`] turns the
//! condition and argument bytecode into expressions; [`functions`] gives
//! each state group as a flowchart graph the inspector already draws
//! (a state's commands as its lines, its conditions as yes/no branches to
//! the next state).
//!
//! The layout follows SoulsFormats' `ESD` reader (MIT/GPL forks, by
//! TKGP and contributors); the expression opcodes follow ESDLang's
//! descriptions. Function and command ids have no names here: they show as
//! `f1103(…)` and `cmd 1:16(…)`.
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeMap;
use veyveytool_luadec::{Attack, Block, Exit, FunctionView, Graph, Stmt};

#[derive(Clone, Debug)]
pub struct Command {
    pub bank: i32,
    pub id: i32,
    pub args: Vec<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct Condition {
    /// The state it moves to, `None` when only its subconditions decide.
    pub target: Option<i64>,
    pub pass: Vec<Command>,
    pub subconditions: Vec<Condition>,
    pub evaluator: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct State {
    pub id: i64,
    pub conditions: Vec<Condition>,
    pub entry: Vec<Command>,
    pub exit: Vec<Command>,
    pub during: Vec<Command>,
}

#[derive(Clone, Debug)]
pub struct Esd {
    pub name: Option<String>,
    /// State group id -> its states by id.
    pub groups: BTreeMap<i64, BTreeMap<i64, State>>,
}

struct R<'a> {
    d: &'a [u8],
    long: bool,
    base: usize,
}

impl R<'_> {
    fn i32(&self, p: usize) -> Result<i32> {
        Ok(i32::from_le_bytes(
            self.d.get(p..p + 4).context("truncated")?.try_into()?,
        ))
    }
    fn i64(&self, p: usize) -> Result<i64> {
        Ok(i64::from_le_bytes(
            self.d.get(p..p + 8).context("truncated")?.try_into()?,
        ))
    }
    /// A varint field `k` of a record at `p`.
    fn var(&self, p: usize, k: usize) -> Result<i64> {
        if self.long {
            self.i64(p + k * 8)
        } else {
            Ok(self.i32(p + k * 4)? as i64)
        }
    }
    fn at(&self, offset: i64) -> Result<usize> {
        ensure!(offset >= 0, "negative offset");
        Ok(self.base + offset as usize)
    }
    fn commands(&self, offset: i64, count: i64) -> Result<Vec<Command>> {
        if count <= 0 {
            return Ok(Vec::new());
        }
        let size = if self.long { 0x18 } else { 0x10 };
        let start = self.at(offset)?;
        (0..count.clamp(0, 10_000) as usize)
            .map(|i| {
                let p = start + i * size;
                let bank = self.i32(p)?;
                let id = self.i32(p + 4)?;
                let (args_at, n) = (self.var(p + 8, 0)?, self.var(p + 8, 1)?);
                if n <= 0 {
                    return Ok(Command {
                        bank,
                        id,
                        args: Vec::new(),
                    });
                }
                let args_start = self.at(args_at)?;
                let step = if self.long { 0x10 } else { 0x8 };
                let args = (0..n.clamp(0, 64) as usize)
                    .map(|k| {
                        let q = args_start + k * step;
                        let (off, len) = (self.var(q, 0)?, self.var(q, 1)?);
                        let s = self.at(off)?;
                        Ok(self
                            .d
                            .get(s..s + len.max(0) as usize)
                            .context("argument")?
                            .to_vec())
                    })
                    .collect::<Result<_>>()?;
                Ok(Command { bank, id, args })
            })
            .collect()
    }
    fn condition(&self, offset: i64, depth: usize) -> Result<Condition> {
        ensure!(depth < 16, "conditions nest too deep");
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
            self.d
                .get(eval_at..eval_at + eval_len)
                .context("evaluator")?
                .to_vec()
        };
        let subconditions = self
            .offsets(subs_at, subs_n)?
            .into_iter()
            .map(|o| self.condition(o, depth + 1))
            .collect::<Result<_>>()?;
        // The target is a state's offset: its id is its first field.
        let target = if state_offset < 0 {
            None
        } else {
            Some(self.var(self.at(state_offset)?, 0)?)
        };
        Ok(Condition {
            target,
            pass,
            subconditions,
            evaluator,
        })
    }
    fn offsets(&self, offset: i64, count: i64) -> Result<Vec<i64>> {
        if count <= 0 {
            return Ok(Vec::new());
        }
        let p = self.at(offset)?;
        (0..count.min(10_000) as usize)
            .map(|i| self.var(p + i * if self.long { 8 } else { 4 }, 0))
            .collect()
    }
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
    };
    let group_count = r.i32(0x28)?.max(0) as usize;
    let state_size = if long { 0x48 } else { 0x24 };
    // Data block: 1, four unknowns, (long: a zero), then the group table.
    let mut p = base + 4 + 16 + if long { 4 } else { 0 };
    let groups_at = r.var(p, 0)?;
    let name_at = r.var(p, 2)?;
    let name_len = r.var(p, 3)?;
    p = r.at(groups_at)?;
    let name = (name_len > 0).then(|| {
        let s = base + name_at as usize;
        let units: Vec<u16> = data
            .get(s..)
            .unwrap_or_default()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|u| *u != 0)
            .collect();
        String::from_utf16_lossy(&units)
    });
    let group_size = if long { 0x20 } else { 0x10 };
    let mut groups = BTreeMap::new();
    for g in 0..group_count {
        let at = p + g * group_size;
        let id = r.var(at, 0)?;
        let states_at = r.var(at, 1)?;
        let count = r.var(at, 2)?;
        let mut states = BTreeMap::new();
        for i in 0..count.clamp(0, 10_000) as usize {
            let s = r.at(states_at)? + i * state_size;
            let state = State {
                id: r.var(s, 0)?,
                conditions: r
                    .offsets(r.var(s, 1)?, r.var(s, 2)?)?
                    .into_iter()
                    .map(|o| r.condition(o, 0))
                    .collect::<Result<_>>()?,
                entry: r.commands(r.var(s, 3)?, r.var(s, 4)?)?,
                exit: r.commands(r.var(s, 5)?, r.var(s, 6)?)?,
                during: r.commands(r.var(s, 7)?, r.var(s, 8)?)?,
            };
            states.insert(state.id, state);
        }
        groups.insert(id, states);
    }
    Ok(Esd { name, groups })
}

/// ESD expression bytecode as source text (`f1103(1) >= 3 && f20() == 0`).
pub fn decompile(code: &[u8]) -> String {
    let mut stack: Vec<String> = Vec::new();
    let mut i = 0;
    let pop = |s: &mut Vec<String>| s.pop().unwrap_or_else(|| "?".into());
    while i < code.len() {
        let b = code[i];
        i += 1;
        match b {
            0x00..=0x7F => stack.push(((b as i32) - 64).to_string()),
            0x80 => {
                if let Some(v) = code.get(i..i + 4) {
                    let f = f32::from_le_bytes(v.try_into().unwrap());
                    stack.push(trim(f as f64));
                }
                i += 4;
            }
            0x81 => {
                if let Some(v) = code.get(i..i + 8) {
                    stack.push(trim(f64::from_le_bytes(v.try_into().unwrap())));
                }
                i += 8;
            }
            0x82 => {
                if let Some(v) = code.get(i..i + 4) {
                    stack.push(i32::from_le_bytes(v.try_into().unwrap()).to_string());
                }
                i += 4;
            }
            0x84..=0x8A => {
                let n = (b - 0x84) as usize;
                let mut args: Vec<String> = (0..n).map(|_| pop(&mut stack)).collect();
                args.reverse();
                let f = pop(&mut stack);
                stack.push(format!("f{f}({})", args.join(", ")));
            }
            0x8C | 0x8E..=0x96 | 0x98 | 0x99 => {
                let op = match b {
                    0x8C => "+",
                    0x8E => "-",
                    0x8F => "*",
                    0x90 => "/",
                    0x91 => "<=",
                    0x92 => ">=",
                    0x93 => "<",
                    0x94 => ">",
                    0x95 => "==",
                    0x96 => "!=",
                    0x98 => "&&",
                    _ => "||",
                };
                let rhs = pop(&mut stack);
                let lhs = pop(&mut stack);
                let wrap = |s: String| {
                    if s.contains(' ') && !(s.starts_with('(') && s.ends_with(')')) {
                        format!("({s})")
                    } else {
                        s
                    }
                };
                stack.push(format!("{} {op} {}", wrap(lhs), wrap(rhs)));
            }
            0x8D => {
                let v = pop(&mut stack);
                stack.push(format!("-{v}"));
            }
            0x9A => {
                let v = pop(&mut stack);
                stack.push(format!("!({v})"));
            }
            0xA1 => break,
            0xA5 => {
                let mut units = Vec::new();
                while let Some(c) = code.get(i..i + 2) {
                    i += 2;
                    let u = u16::from_le_bytes([c[0], c[1]]);
                    if u == 0 {
                        break;
                    }
                    units.push(u);
                }
                stack.push(format!("\"{}\"", String::from_utf16_lossy(&units)));
            }
            0xA6 => {}
            0xA7..=0xAE => {
                let v = pop(&mut stack);
                stack.push(format!("r{} = {v}", b - 0xA7));
            }
            0xAF..=0xB6 => stack.push(format!("r{}", b - 0xAF)),
            0xB7 => {}
            0xB8 => {
                let v = pop(&mut stack);
                stack.push(format!("id({v})"));
            }
            0xB9 => stack.push("call_result".into()),
            0xBA => stack.push("call_ongoing".into()),
            other => stack.push(format!("?{other:02x}")),
        }
    }
    match stack.len() {
        0 => String::new(),
        1 => stack.pop().unwrap_or_default(),
        _ => stack.join("; "),
    }
}

fn trim(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e9 {
        format!("{}", v as i64)
    } else {
        format!("{v:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

/// A command as text; numeric arguments that are animation ids the model
/// has (`is_animation`) become attacks the inspector can play.
fn command(c: &Command, is_animation: &dyn Fn(u32) -> bool) -> Stmt {
    let args: Vec<String> = c.args.iter().map(|a| decompile(a)).collect();
    let attacks = args
        .iter()
        .filter_map(|a| a.parse::<u32>().ok())
        .filter(|a| is_animation(*a))
        .map(|animation| Attack {
            animation,
            goal: format!("cmd {}:{}", c.bank, c.id),
        })
        .collect();
    // Bank 6 runs another state group like a subroutine.
    let text = if c.bank == 6 {
        format!("StateGroup_{}({})", c.id, args.join(", "))
    } else {
        format!("cmd {}:{}({})", c.bank, c.id, args.join(", "))
    };
    Stmt { text, attacks }
}

/// Every state group as a flowchart: one block per state (its entry, while
/// and exit commands), its conditions as a chain of yes/no checks that lead
/// to the next state, and "stay" when none passes.
pub fn functions(esd: &Esd, is_animation: &dyn Fn(u32) -> bool) -> Vec<FunctionView> {
    let mut out = Vec::new();
    for (group, states) in &esd.groups {
        let mut blocks: Vec<Block> = Vec::new();
        let index: BTreeMap<i64, usize> =
            states.keys().enumerate().map(|(i, id)| (*id, i)).collect();
        // State blocks first so their ids match `index`.
        for (id, state) in states {
            let mut stmts = vec![Stmt {
                text: format!("-- state {id}"),
                attacks: Vec::new(),
            }];
            let section = |label: &str, list: &[Command], stmts: &mut Vec<Stmt>| {
                if !list.is_empty() {
                    stmts.push(Stmt {
                        text: format!("-- {label}"),
                        attacks: Vec::new(),
                    });
                    stmts.extend(list.iter().map(|c| command(c, is_animation)));
                }
            };
            section("on entry", &state.entry, &mut stmts);
            section("while in it", &state.during, &mut stmts);
            section("on exit", &state.exit, &mut stmts);
            blocks.push(Block {
                id: blocks.len(),
                start: 0,
                end: 0,
                stmts,
                exit: Exit::Return,
            });
        }
        // Flatten nested conditions: (all the checks on the way, target, pass commands).
        fn flatten<'a>(
            c: &'a Condition,
            prefix: &[String],
            out: &mut Vec<(Vec<String>, Option<i64>, Vec<&'a Command>)>,
            passes: &[&'a Command],
        ) {
            let mut checks = prefix.to_vec();
            let text = decompile(&c.evaluator);
            if !text.is_empty() && text != "1" {
                checks.push(text);
            }
            let mut pass = passes.to_vec();
            pass.extend(c.pass.iter());
            if c.subconditions.is_empty() || c.target.is_some() {
                out.push((checks.clone(), c.target, pass.clone()));
            }
            for s in &c.subconditions {
                flatten(s, &checks, out, &pass);
            }
        }
        for (id, state) in states {
            let me = index[id];
            let mut chain = Vec::new();
            for c in &state.conditions {
                flatten(c, &[], &mut chain, &[]);
            }
            if chain.is_empty() {
                continue;
            }
            // me -> check 1 -> (yes: target, no: check 2) … -> stay.
            let mut prev: Option<usize> = None;
            for (checks, target, pass) in chain {
                let target_block = match target.and_then(|t| index.get(&t)) {
                    Some(t) if pass.is_empty() => *t,
                    Some(t) => {
                        blocks.push(Block {
                            id: blocks.len(),
                            start: 0,
                            end: 0,
                            stmts: pass.iter().map(|c| command(c, is_animation)).collect(),
                            exit: Exit::Goto(*t),
                        });
                        blocks.len() - 1
                    }
                    None => {
                        blocks.push(Block {
                            id: blocks.len(),
                            start: 0,
                            end: 0,
                            stmts: pass.iter().map(|c| command(c, is_animation)).collect(),
                            exit: Exit::Return,
                        });
                        blocks.len() - 1
                    }
                };
                let cond = if checks.is_empty() {
                    "true".to_owned()
                } else {
                    checks.join(" && ")
                };
                let check = blocks.len();
                blocks.push(Block {
                    id: check,
                    start: 0,
                    end: 0,
                    stmts: Vec::new(),
                    exit: Exit::Branch {
                        cond,
                        yes: target_block,
                        no: me,
                    },
                });
                match prev {
                    None => blocks[me].exit = Exit::Goto(check),
                    Some(p) => {
                        if let Exit::Branch { no, .. } = &mut blocks[p].exit {
                            *no = check;
                        }
                    }
                }
                prev = Some(check);
            }
        }
        // The flowchart orders blocks (and tells loops from forward edges)
        // by `start`: number them in breadth-first order from the entry.
        let mut order = vec![usize::MAX; blocks.len()];
        let mut queue = std::collections::VecDeque::from([0usize]);
        let mut next = 0;
        while let Some(b) = queue.pop_front() {
            if b >= blocks.len() || order[b] != usize::MAX {
                continue;
            }
            order[b] = next;
            next += 1;
            match &blocks[b].exit {
                Exit::Goto(t) => queue.push_back(*t),
                Exit::Branch { yes, no, .. } => {
                    queue.push_back(*yes);
                    queue.push_back(*no);
                }
                Exit::Return => {}
            }
        }
        for (b, block) in blocks.iter_mut().enumerate() {
            let o = if order[b] == usize::MAX {
                next + b
            } else {
                order[b]
            };
            block.start = o;
            block.end = o;
        }
        let attacks = blocks
            .iter()
            .flat_map(|b| b.stmts.iter().flat_map(|s| s.attacks.clone()))
            .collect();
        out.push(FunctionView {
            name: format!("StateGroup_{group}"),
            params: Vec::new(),
            line: 0,
            depth: 1,
            graph: Graph { blocks },
            attacks,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::decompile;

    #[test]
    fn expressions() {
        // f(5)(3) >= 2 : push 5 (0x45), push 3 (0x43), call 1 arg, push 2, >=, end
        assert_eq!(
            decompile(&[0x45, 0x43, 0x85, 0x42, 0x92, 0xA1]),
            "f5(3) >= 2"
        );
        assert_eq!(decompile(&[0x82, 0xB8, 0x0B, 0, 0, 0xA1]), "3000");
    }
}
