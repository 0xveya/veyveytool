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
use std::fmt::Write as _;
use veyveytool_arena::{Arena, ArenaHashMap, ArenaVec, scratch_parser, scratch_small};
use veyveytool_formats::reader::{decode_utf16le, find_utf16_nul};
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
            let mut args = Vec::with_capacity(n_args);
            for k in 0..n_args {
                let q = args_start + k * step;
                let (off, len) = (self.var(q, 0)?, self.var(q, 1)?);
                let s = self.at(off)?;
                let l = len.max(0) as usize;
                let end = s.checked_add(l).context("argument")?;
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
        pool: &mut ArenaVec<'_, (Condition, u8)>,
    ) -> Result<(Condition, u8)> {
        ensure!(depth < 16, "conditions nest too deep");
        if let Some(&idx) = cache.get(&offset) {
            let (ref cond, sub_depth) = pool[idx];
            ensure!(
                depth + usize::from(sub_depth) < 16,
                "conditions nest too deep"
            );
            return Ok((cond.clone(), sub_depth));
        }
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
            self.d.get(eval_at..end).context("evaluator")?.to_vec()
        };
        let mut max_sub_depth = 0u8;
        let subconditions = if subs_n <= 0 {
            Vec::new()
        } else {
            let stride = if self.long { 8 } else { 4 };
            let sub_base = self.at(subs_at)?;
            let count = subs_n.min(10_000) as usize;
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
            pool.push((cond.clone(), max_sub_depth));
            cache.insert(offset, idx);
        }
        Ok((cond, max_sub_depth))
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
        let slice = data.get(s..).unwrap_or_default();
        let end = find_utf16_nul(slice).unwrap_or(slice.len() & !1);
        decode_utf16le(&slice[..end])
    });
    let group_size = if long { 0x20 } else { 0x10 };
    let stride = if long { 8 } else { 4 };
    scratch_small(|arena| {
        let mut cond_refs: ArenaHashMap<i64, u32> = arena.map();
        for g in 0..group_count {
            let at = p + g * group_size;
            let states_at = r.var(at, 1)?;
            let count = r.var(at, 2)?;
            let n_states = count.clamp(0, 10_000) as usize;
            let states_base = if n_states > 0 { r.at(states_at)? } else { 0 };
            for i in 0..n_states {
                let s = states_base + i * state_size;
                let conds_at = r.var(s, 1)?;
                let conds_n = r.var(s, 2)?;
                if conds_n > 0 {
                    let cb = r.at(conds_at)?;
                    let cn = conds_n.min(10_000) as usize;
                    for k in 0..cn {
                        let off = r.var(cb + k * stride, 0)?;
                        r.count_condition_refs(off, 0, &mut cond_refs)?;
                    }
                }
            }
        }
        let mut cond_cache: ArenaHashMap<i64, usize> = arena.map();
        let mut cond_pool: ArenaVec<(Condition, u8)> = arena.vec();
        let mut groups = BTreeMap::new();
        for g in 0..group_count {
            let at = p + g * group_size;
            let id = r.var(at, 0)?;
            let states_at = r.var(at, 1)?;
            let count = r.var(at, 2)?;
            let n_states = count.clamp(0, 10_000) as usize;
            let mut states = BTreeMap::new();
            let states_base = if n_states > 0 {
                r.at(states_at)?
            } else {
                0
            };
            for i in 0..n_states {
                let s = states_base + i * state_size;
                let conds_at = r.var(s, 1)?;
                let conds_n = r.var(s, 2)?;
                let conditions = if conds_n <= 0 {
                    Vec::new()
                } else {
                    let cb = r.at(conds_at)?;
                    let cn = conds_n.min(10_000) as usize;
                    let mut list = Vec::with_capacity(cn);
                    for k in 0..cn {
                        let off = r.var(cb + k * stride, 0)?;
                        let (c, _) = r.condition(off, 0, &cond_refs, &mut cond_cache, &mut cond_pool)?;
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

const SMALL_INTS: [&str; 128] = [
    "-64", "-63", "-62", "-61", "-60", "-59", "-58", "-57", "-56", "-55", "-54", "-53", "-52",
    "-51", "-50", "-49", "-48", "-47", "-46", "-45", "-44", "-43", "-42", "-41", "-40", "-39",
    "-38", "-37", "-36", "-35", "-34", "-33", "-32", "-31", "-30", "-29", "-28", "-27", "-26",
    "-25", "-24", "-23", "-22", "-21", "-20", "-19", "-18", "-17", "-16", "-15", "-14", "-13",
    "-12", "-11", "-10", "-9", "-8", "-7", "-6", "-5", "-4", "-3", "-2", "-1", "0", "1", "2", "3",
    "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20",
    "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32", "33", "34", "35", "36",
    "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47", "48", "49", "50", "51", "52",
    "53", "54", "55", "56", "57", "58", "59", "60", "61", "62", "63",
];

const REGS: [&str; 8] = ["r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7"];

const FLAG_HAS_SPACE: u8 = 1;
const FLAG_STARTS_LPAREN: u8 = 2;
const FLAG_ENDS_RPAREN: u8 = 4;

#[derive(Clone, Copy)]
enum ExprKind<'a> {
    Static(&'static str),
    Int(i32),
    Float(f64),
    Str(&'a [u8]),
    Call {
        callee: u32,
        args_start: u32,
        args_len: u8,
    },
    Binary {
        op: &'static str,
        lhs: u32,
        rhs: u32,
    },
    Neg(u32),
    Not(u32),
    Id(u32),
    Store {
        reg: u8,
        val: u32,
    },
    Unknown(u8),
}

#[derive(Clone, Copy)]
struct ExprNode<'a> {
    kind: ExprKind<'a>,
    flags: u8,
}

#[inline]
fn needs_wrap(flags: u8) -> bool {
    (flags & FLAG_HAS_SPACE != 0)
        && !((flags & FLAG_STARTS_LPAREN != 0) && (flags & FLAG_ENDS_RPAREN != 0))
}

#[inline]
fn write_trim_string(out: &mut String, v: f64) {
    if v.fract() == 0.0 && v.abs() < 1e9 {
        let _ = write!(out, "{}", v as i64);
    } else {
        let start = out.len();
        let _ = write!(out, "{v:.3}");
        while out.len() > start && out.as_bytes()[out.len() - 1] == b'0' {
            out.pop();
        }
        while out.len() > start && out.as_bytes()[out.len() - 1] == b'.' {
            out.pop();
        }
    }
}

#[inline]
fn write_trim_vec(out: &mut ArenaVec<'_, u8>, v: f64) {
    if v.fract() == 0.0 && v.abs() < 1e9 {
        let mut tmp = [0u8; 32];
        let mut cursor = StackFmt {
            buf: &mut tmp,
            len: 0,
        };
        let _ = write!(cursor, "{}", v as i64);
        out.extend_from_slice(&cursor.buf[..cursor.len]);
    } else {
        let mut tmp = [0u8; 64];
        let mut cursor = StackFmt {
            buf: &mut tmp,
            len: 0,
        };
        let _ = write!(cursor, "{v:.3}");
        let mut end = cursor.len;
        while end > 0 && cursor.buf[end - 1] == b'0' {
            end -= 1;
        }
        while end > 0 && cursor.buf[end - 1] == b'.' {
            end -= 1;
        }
        out.extend_from_slice(&cursor.buf[..end]);
    }
}

struct StackFmt<'a> {
    buf: &'a mut [u8],
    len: usize,
}

impl std::fmt::Write for StackFmt<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let bytes = s.as_bytes();
        let take = bytes.len().min(self.buf.len() - self.len);
        self.buf[self.len..self.len + take].copy_from_slice(&bytes[..take]);
        self.len += take;
        Ok(())
    }
}

struct ArenaUtf8<'a>(ArenaVec<'a, u8>);

impl<'a> ArenaUtf8<'a> {
    #[inline]
    fn with_capacity(cap: usize, arena: &'a Arena) -> Self {
        Self(arena.vec_with_capacity(cap))
    }
    #[inline]
    fn clear(&mut self) {
        self.0.clear();
    }
    #[inline]
    fn len(&self) -> usize {
        self.0.len()
    }
    #[inline]
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    #[inline]
    fn truncate(&mut self, len: usize) {
        self.0.truncate(len);
    }
    #[inline]
    fn push_str(&mut self, s: &str) {
        self.0.extend_from_slice(s.as_bytes());
    }
    #[inline]
    fn as_str(&self) -> &str {
        // SAFETY: only valid UTF-8 strings and chars are appended and truncation happens on UTF-8 boundaries.
        unsafe { std::str::from_utf8_unchecked(&self.0) }
    }
}

impl std::fmt::Write for ArenaUtf8<'_> {
    #[inline]
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.push_str(s);
        Ok(())
    }
}

trait StrSink: std::fmt::Write {
    fn push_str_sink(&mut self, s: &str);
    fn push_char_sink(&mut self, c: char);
    fn write_trimmed_f64(&mut self, v: f64);
}

impl StrSink for String {
    #[inline]
    fn push_str_sink(&mut self, s: &str) {
        self.push_str(s);
    }
    #[inline]
    fn push_char_sink(&mut self, c: char) {
        self.push(c);
    }
    #[inline]
    fn write_trimmed_f64(&mut self, v: f64) {
        write_trim_string(self, v);
    }
}

impl StrSink for ArenaUtf8<'_> {
    #[inline]
    fn push_str_sink(&mut self, s: &str) {
        self.push_str(s);
    }
    #[inline]
    fn push_char_sink(&mut self, c: char) {
        let mut buf = [0u8; 4];
        self.push_str(c.encode_utf8(&mut buf));
    }
    #[inline]
    fn write_trimmed_f64(&mut self, v: f64) {
        write_trim_vec(&mut self.0, v);
    }
}

fn emit_node<S: StrSink>(idx: u32, nodes: &[ExprNode<'_>], call_args: &[u32], out: &mut S) {
    match nodes[idx as usize].kind {
        ExprKind::Static(s) => out.push_str_sink(s),
        ExprKind::Int(v) => {
            let _ = write!(out, "{v}");
        }
        ExprKind::Float(v) => out.write_trimmed_f64(v),
        ExprKind::Str(raw) => {
            out.push_char_sink('"');
            out.push_str_sink(&decode_utf16le(raw));
            out.push_char_sink('"');
        }
        ExprKind::Call {
            callee,
            args_start,
            args_len,
        } => {
            out.push_char_sink('f');
            emit_node(callee, nodes, call_args, out);
            out.push_char_sink('(');
            let start = args_start as usize;
            let len = args_len as usize;
            for k in 0..len {
                if k > 0 {
                    out.push_str_sink(", ");
                }
                emit_node(call_args[start + k], nodes, call_args, out);
            }
            out.push_char_sink(')');
        }
        ExprKind::Binary { op, lhs, rhs } => {
            let lw = needs_wrap(nodes[lhs as usize].flags);
            if lw {
                out.push_char_sink('(');
            }
            emit_node(lhs, nodes, call_args, out);
            if lw {
                out.push_char_sink(')');
            }
            out.push_char_sink(' ');
            out.push_str_sink(op);
            out.push_char_sink(' ');
            let rw = needs_wrap(nodes[rhs as usize].flags);
            if rw {
                out.push_char_sink('(');
            }
            emit_node(rhs, nodes, call_args, out);
            if rw {
                out.push_char_sink(')');
            }
        }
        ExprKind::Neg(v) => {
            out.push_char_sink('-');
            emit_node(v, nodes, call_args, out);
        }
        ExprKind::Not(v) => {
            out.push_str_sink("!(");
            emit_node(v, nodes, call_args, out);
            out.push_char_sink(')');
        }
        ExprKind::Id(v) => {
            out.push_str_sink("id(");
            emit_node(v, nodes, call_args, out);
            out.push_char_sink(')');
        }
        ExprKind::Store { reg, val } => {
            out.push_str_sink(REGS[reg as usize]);
            out.push_str_sink(" = ");
            emit_node(val, nodes, call_args, out);
        }
        ExprKind::Unknown(b) => {
            let _ = write!(out, "?{b:02x}");
        }
    }
}

fn decompile_into<'a, S: StrSink>(arena: &Arena, code: &'a [u8], out: &mut S) {
    if code.is_empty() {
        return;
    }
    let mut nodes: ArenaVec<ExprNode<'a>> = arena.vec_with_capacity(code.len().min(64));
    let mut stack: ArenaVec<u32> = arena.vec_with_capacity(16);
    let mut call_args: ArenaVec<u32> = arena.vec_with_capacity(16);
    let mut i = 0usize;

    let push_node = |nodes: &mut ArenaVec<ExprNode<'a>>, kind: ExprKind<'a>, flags: u8| -> u32 {
        let id = nodes.len() as u32;
        nodes.push(ExprNode { kind, flags });
        id
    };

    while i < code.len() {
        let b = code[i];
        i += 1;
        match b {
            0x00..=0x7F => {
                let id = push_node(&mut nodes, ExprKind::Static(SMALL_INTS[b as usize]), 0);
                stack.push(id);
            }
            0x80 => {
                if let Some(v) = code.get(i..i + 4) {
                    let f = f32::from_le_bytes([v[0], v[1], v[2], v[3]]);
                    let id = push_node(&mut nodes, ExprKind::Float(f as f64), 0);
                    stack.push(id);
                }
                i += 4;
            }
            0x81 => {
                if let Some(v) = code.get(i..i + 8) {
                    let f = f64::from_le_bytes([v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]]);
                    let id = push_node(&mut nodes, ExprKind::Float(f), 0);
                    stack.push(id);
                }
                i += 8;
            }
            0x82 => {
                if let Some(v) = code.get(i..i + 4) {
                    let n = i32::from_le_bytes([v[0], v[1], v[2], v[3]]);
                    let id = push_node(&mut nodes, ExprKind::Int(n), 0);
                    stack.push(id);
                }
                i += 4;
            }
            0x84..=0x8A => {
                let n = (b - 0x84) as usize;
                let mut tmp = [0u32; 6];
                for k in (0..n).rev() {
                    tmp[k] = stack
                        .pop()
                        .unwrap_or_else(|| push_node(&mut nodes, ExprKind::Static("?"), 0));
                }
                let callee = stack
                    .pop()
                    .unwrap_or_else(|| push_node(&mut nodes, ExprKind::Static("?"), 0));
                let args_start = call_args.len() as u32;
                let mut has_space = n >= 2 || (nodes[callee as usize].flags & FLAG_HAS_SPACE != 0);
                for &arg in &tmp[..n] {
                    if nodes[arg as usize].flags & FLAG_HAS_SPACE != 0 {
                        has_space = true;
                    }
                    call_args.push(arg);
                }
                let flags = FLAG_ENDS_RPAREN | if has_space { FLAG_HAS_SPACE } else { 0 };
                let id = push_node(
                    &mut nodes,
                    ExprKind::Call {
                        callee,
                        args_start,
                        args_len: n as u8,
                    },
                    flags,
                );
                stack.push(id);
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
                let rhs = stack
                    .pop()
                    .unwrap_or_else(|| push_node(&mut nodes, ExprKind::Static("?"), 0));
                let lhs = stack
                    .pop()
                    .unwrap_or_else(|| push_node(&mut nodes, ExprKind::Static("?"), 0));
                let lf = nodes[lhs as usize].flags;
                let rf = nodes[rhs as usize].flags;
                let lw = needs_wrap(lf);
                let rw = needs_wrap(rf);
                let mut flags = FLAG_HAS_SPACE;
                if lw || (lf & FLAG_STARTS_LPAREN != 0) {
                    flags |= FLAG_STARTS_LPAREN;
                }
                if rw || (rf & FLAG_ENDS_RPAREN != 0) {
                    flags |= FLAG_ENDS_RPAREN;
                }
                let id = push_node(&mut nodes, ExprKind::Binary { op, lhs, rhs }, flags);
                stack.push(id);
            }
            0x8D => {
                let v = stack
                    .pop()
                    .unwrap_or_else(|| push_node(&mut nodes, ExprKind::Static("?"), 0));
                let vf = nodes[v as usize].flags;
                let flags = vf & (FLAG_HAS_SPACE | FLAG_ENDS_RPAREN);
                let id = push_node(&mut nodes, ExprKind::Neg(v), flags);
                stack.push(id);
            }
            0x9A => {
                let v = stack
                    .pop()
                    .unwrap_or_else(|| push_node(&mut nodes, ExprKind::Static("?"), 0));
                let vf = nodes[v as usize].flags;
                let flags = (vf & FLAG_HAS_SPACE) | FLAG_ENDS_RPAREN;
                let id = push_node(&mut nodes, ExprKind::Not(v), flags);
                stack.push(id);
            }
            0xA1 => break,
            0xA5 => {
                let slice = code.get(i..).unwrap_or_default();
                let (raw, advance) = match find_utf16_nul(slice) {
                    Some(end) => (&slice[..end], end + 2),
                    None => {
                        let even = slice.len() & !1;
                        (&slice[..even], even)
                    }
                };
                i += advance;
                let has_space = raw
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .any(|c| c[0] == b' ' && c[1] == 0);
                let flags = if has_space { FLAG_HAS_SPACE } else { 0 };
                let id = push_node(&mut nodes, ExprKind::Str(raw), flags);
                stack.push(id);
            }
            0xA6 | 0xB7 => {}
            0xA7..=0xAE => {
                let v = stack
                    .pop()
                    .unwrap_or_else(|| push_node(&mut nodes, ExprKind::Static("?"), 0));
                let vf = nodes[v as usize].flags;
                let flags = FLAG_HAS_SPACE | (vf & FLAG_ENDS_RPAREN);
                let id = push_node(
                    &mut nodes,
                    ExprKind::Store {
                        reg: b - 0xA7,
                        val: v,
                    },
                    flags,
                );
                stack.push(id);
            }
            0xAF..=0xB6 => {
                let id = push_node(&mut nodes, ExprKind::Static(REGS[(b - 0xAF) as usize]), 0);
                stack.push(id);
            }
            0xB8 => {
                let v = stack
                    .pop()
                    .unwrap_or_else(|| push_node(&mut nodes, ExprKind::Static("?"), 0));
                let vf = nodes[v as usize].flags;
                let flags = (vf & FLAG_HAS_SPACE) | FLAG_ENDS_RPAREN;
                let id = push_node(&mut nodes, ExprKind::Id(v), flags);
                stack.push(id);
            }
            0xB9 => {
                let id = push_node(&mut nodes, ExprKind::Static("call_result"), 0);
                stack.push(id);
            }
            0xBA => {
                let id = push_node(&mut nodes, ExprKind::Static("call_ongoing"), 0);
                stack.push(id);
            }
            other => {
                let id = push_node(&mut nodes, ExprKind::Unknown(other), 0);
                stack.push(id);
            }
        }
    }

    for (idx, &root) in stack.iter().enumerate() {
        if idx > 0 {
            out.push_str_sink("; ");
        }
        emit_node(root, &nodes, &call_args, out);
    }
}

/// ESD expression bytecode as source text (`f1103(1) >= 3 && f20() == 0`).
pub fn decompile(code: &[u8]) -> String {
    if code.is_empty() {
        return String::new();
    }
    scratch_small(|arena| {
        let mut out = String::with_capacity(code.len().saturating_mul(2).max(16));
        decompile_into(arena, code, &mut out);
        out
    })
}

/// Fast-path integer immediate extraction directly from raw ESD bytecode without
/// parsing the decompiled string back. Returns `Some(val)` when resolved directly,
/// or `None` when a compound expression needs the string fallback.
#[inline]
fn eval_const_u32(code: &[u8]) -> Option<Option<u32>> {
    let &first = code.first()?;
    match first {
        0x00..=0x7F if code.len() == 1 || code.get(1) == Some(&0xA1) => {
            Some((first >= 64).then_some((first - 64) as u32))
        }
        0x82 if code.len() >= 5 && (code.len() == 5 || code.get(5) == Some(&0xA1)) => {
            let v = i32::from_le_bytes([code[1], code[2], code[3], code[4]]);
            Some(u32::try_from(v).ok())
        }
        0x80 if code.len() >= 5 && (code.len() == 5 || code.get(5) == Some(&0xA1)) => {
            let f = f32::from_le_bytes([code[1], code[2], code[3], code[4]]) as f64;
            if f.fract() == 0.0 && f.abs() < 1e9 {
                Some(u32::try_from(f as i64).ok())
            } else {
                None
            }
        }
        0x81 if code.len() >= 9 && (code.len() == 9 || code.get(9) == Some(&0xA1)) => {
            let f = f64::from_le_bytes([
                code[1], code[2], code[3], code[4], code[5], code[6], code[7], code[8],
            ]);
            if f.fract() == 0.0 && f.abs() < 1e9 {
                Some(u32::try_from(f as i64).ok())
            } else {
                None
            }
        }
        0xA5 | 0xA1 => Some(None),
        _ => None,
    }
}

/// A command as text; numeric arguments that are animation ids the model
/// has (`is_animation`) become attacks the inspector can play.
fn command(arena: &Arena, c: &Command, is_animation: &dyn Fn(u32) -> bool) -> Stmt {
    let mut text = String::with_capacity(24 + c.args.len() * 8);
    // Bank 6 runs another state group like a subroutine.
    if c.bank == 6 {
        let _ = write!(text, "StateGroup_{}(", c.id);
    } else {
        let _ = write!(text, "cmd {}:{}(", c.bank, c.id);
    }
    let mut attacks = Vec::new();
    for (idx, arg) in c.args.iter().enumerate() {
        if idx > 0 {
            text.push_str(", ");
        }
        let arg_start = text.len();
        decompile_into(arena, arg, &mut text);
        let anim_id = match eval_const_u32(arg) {
            Some(v) => v,
            None => {
                let slice = &text[arg_start..];
                if slice.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                    slice.parse::<u32>().ok()
                } else {
                    None
                }
            }
        };
        if let Some(animation) = anim_id
            && is_animation(animation)
        {
            attacks.push(Attack {
                animation,
                goal: format!("cmd {}:{}", c.bank, c.id),
            });
        }
    }
    text.push(')');
    Stmt { text, attacks }
}

/// Every state group as a flowchart: one block per state (its entry, while
/// and exit commands), its conditions as a chain of yes/no checks that lead
/// to the next state, and "stay" when none passes.
pub fn functions(esd: &Esd, is_animation: &dyn Fn(u32) -> bool) -> Vec<FunctionView> {
    scratch_parser(|arena| {
        let mut out = Vec::with_capacity(esd.groups.len());
        let mut state_ids: ArenaVec<i64> = arena.vec();
        let mut check_buf = ArenaUtf8::with_capacity(256, arena);
        let mut eval_tmp = ArenaUtf8::with_capacity(128, arena);
        let mut passes: ArenaVec<&Command> = arena.vec();
        let mut queue: ArenaVec<usize> = arena.vec();

        for (group, states) in &esd.groups {
            state_ids.clear();
            state_ids.extend(states.keys().copied());
            let mut blocks: Vec<Block> = Vec::with_capacity(states.len() * 3);

            // State blocks first so their ids match binary-search indices in `state_ids`.
            for (id, state) in states {
                let cap = 1
                    + usize::from(!state.entry.is_empty()) * (1 + state.entry.len())
                    + usize::from(!state.during.is_empty()) * (1 + state.during.len())
                    + usize::from(!state.exit.is_empty()) * (1 + state.exit.len());
                let mut stmts = Vec::with_capacity(cap);
                stmts.push(Stmt {
                    text: format!("-- state {id}"),
                    attacks: Vec::new(),
                });
                let mut push_section = |label: &str, list: &[Command]| {
                    if !list.is_empty() {
                        stmts.push(Stmt {
                            text: format!("-- {label}"),
                            attacks: Vec::new(),
                        });
                        for c in list {
                            stmts.push(command(arena, c, is_animation));
                        }
                    }
                };
                push_section("on entry", &state.entry);
                push_section("while in it", &state.during);
                push_section("on exit", &state.exit);
                blocks.push(Block {
                    id: blocks.len(),
                    start: 0,
                    end: 0,
                    stmts,
                    exit: Exit::Return,
                });
            }

            #[allow(clippy::too_many_arguments)]
            fn flatten_emit<'a, 'ar>(
                arena: &'ar Arena,
                c: &'a Condition,
                me: usize,
                state_ids: &[i64],
                is_animation: &dyn Fn(u32) -> bool,
                check_buf: &mut ArenaUtf8<'ar>,
                eval_tmp: &mut ArenaUtf8<'ar>,
                passes: &mut ArenaVec<'ar, &'a Command>,
                blocks: &mut Vec<Block>,
                prev: &mut Option<usize>,
            ) {
                let saved_check_len = check_buf.len();
                let saved_pass_len = passes.len();

                eval_tmp.clear();
                decompile_into(arena, &c.evaluator, eval_tmp);
                let text = eval_tmp.as_str();
                if !text.is_empty() && text != "1" {
                    if !check_buf.is_empty() {
                        check_buf.push_str(" && ");
                    }
                    check_buf.push_str(text);
                }
                passes.extend(c.pass.iter());

                if c.subconditions.is_empty() || c.target.is_some() {
                    let target_block =
                        match c.target.and_then(|t| state_ids.binary_search(&t).ok()) {
                            Some(t) if passes.is_empty() => t,
                            Some(t) => {
                                let id = blocks.len();
                                blocks.push(Block {
                                    id,
                                    start: 0,
                                    end: 0,
                                    stmts: passes
                                        .iter()
                                        .map(|cmd| command(arena, cmd, is_animation))
                                        .collect(),
                                    exit: Exit::Goto(t),
                                });
                                id
                            }
                            None => {
                                let id = blocks.len();
                                blocks.push(Block {
                                    id,
                                    start: 0,
                                    end: 0,
                                    stmts: passes
                                        .iter()
                                        .map(|cmd| command(arena, cmd, is_animation))
                                        .collect(),
                                    exit: Exit::Return,
                                });
                                id
                            }
                        };
                    let cond = if check_buf.is_empty() {
                        "true".to_owned()
                    } else {
                        check_buf.as_str().to_owned()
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
                    match *prev {
                        None => blocks[me].exit = Exit::Goto(check),
                        Some(p) => {
                            if let Exit::Branch { no, .. } = &mut blocks[p].exit {
                                *no = check;
                            }
                        }
                    }
                    *prev = Some(check);
                }

                for s in &c.subconditions {
                    flatten_emit(
                        arena,
                        s,
                        me,
                        state_ids,
                        is_animation,
                        check_buf,
                        eval_tmp,
                        passes,
                        blocks,
                        prev,
                    );
                }

                // Backtrack scratch stacks in O(1) without cloning or reallocating.
                passes.truncate(saved_pass_len);
                check_buf.truncate(saved_check_len);
            }

            for (me, (_id, state)) in states.iter().enumerate() {
                if state.conditions.is_empty() {
                    continue;
                }
                let mut prev: Option<usize> = None;
                check_buf.clear();
                passes.clear();
                for c in &state.conditions {
                    flatten_emit(
                        arena,
                        c,
                        me,
                        &state_ids,
                        is_animation,
                        &mut check_buf,
                        &mut eval_tmp,
                        &mut passes,
                        &mut blocks,
                        &mut prev,
                    );
                }
            }

            // The flowchart orders blocks (and tells loops from forward edges)
            // by `start`: number them in breadth-first order from the entry.
            let order = arena.alloc_slice_fill(usize::MAX, blocks.len());
            queue.clear();
            queue.push(0);
            let mut head = 0usize;
            let mut next = 0usize;
            while head < queue.len() {
                let b = queue[head];
                head += 1;
                if b >= blocks.len() || order[b] != usize::MAX {
                    continue;
                }
                order[b] = next;
                next += 1;
                match &blocks[b].exit {
                    Exit::Goto(t) => queue.push(*t),
                    Exit::Branch { yes, no, .. } => {
                        queue.push(*yes);
                        queue.push(*no);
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
                .flat_map(|b| b.stmts.iter().flat_map(|s| s.attacks.iter().cloned()))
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Original stack-of-Strings decompiler kept in tests to verify exact output equivalence.
    fn decompile_reference(code: &[u8]) -> String {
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
                        stack.push(trim(f32::from_le_bytes(v.try_into().unwrap()) as f64));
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
                0xA6 | 0xB7 => {}
                0xA7..=0xAE => {
                    let v = pop(&mut stack);
                    stack.push(format!("r{} = {v}", b - 0xA7));
                }
                0xAF..=0xB6 => stack.push(format!("r{}", b - 0xAF)),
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

    #[test]
    fn expressions() {
        // f(5)(3) >= 2 : push 5 (0x45), push 3 (0x43), call 1 arg, push 2, >=, end
        assert_eq!(
            decompile(&[0x45, 0x43, 0x85, 0x42, 0x92, 0xA1]),
            "f5(3) >= 2"
        );
        assert_eq!(decompile(&[0x82, 0xB8, 0x0B, 0, 0, 0xA1]), "3000");
    }

    #[test]
    fn decompile_ast_matches_reference_on_complex_cases() {
        let mut str_code = vec![0xA5];
        for u in "hello world".encode_utf16() {
            str_code.extend_from_slice(&u.to_le_bytes());
        }
        str_code.extend_from_slice(&[0, 0, 0x41, 0x95, 0xA1]);

        let mut float_code = vec![0x80];
        float_code.extend_from_slice(&1.25f32.to_le_bytes());
        float_code.push(0x81);
        float_code.extend_from_slice(&42.0f64.to_le_bytes());
        float_code.extend_from_slice(&[0x8C, 0xA7, 0xAF, 0x98, 0xA1]);

        let cases: &[&[u8]] = &[
            &[],
            // (1 + 2) && (3 + 4) || 5 — tests already-parenthesized binary expression behavior
            &[0x41, 0x42, 0x8C, 0x43, 0x44, 0x8C, 0x98, 0x45, 0x99, 0xA1],
            // Multi-arg call wrapped in binary op
            &[0x45, 0x41, 0x42, 0x86, 0x43, 0x95, 0xA1],
            // Negation, Not, Id, call_result, call_ongoing, unknown, multi-item stack
            &[0x41, 0x42, 0x8C, 0x8D, 0x9A, 0xB8, 0xB9, 0xBA, 0xFF, 0xA1],
            // Underflow `?`
            &[0x8C, 0x85, 0xA1],
            &str_code,
            &float_code,
        ];
        for case in cases {
            assert_eq!(
                decompile(case),
                decompile_reference(case),
                "mismatch for {case:02x?}"
            );
        }
    }

    #[test]
    fn functions_flattens_conditions_and_extracts_attacks() {
        let mut states = BTreeMap::new();
        states.insert(
            0,
            State {
                id: 0,
                entry: vec![Command {
                    bank: 1,
                    id: 16,
                    args: vec![vec![0x82, 0xB8, 0x0B, 0, 0, 0xA1]], // 3000
                }],
                during: vec![],
                exit: vec![],
                conditions: vec![Condition {
                    target: None,
                    pass: vec![],
                    evaluator: vec![0x45, 0x84, 0x41, 0x95, 0xA1], // f5() == 1
                    subconditions: vec![
                        Condition {
                            target: Some(1),
                            pass: vec![Command {
                                bank: 6,
                                id: 99,
                                args: vec![vec![0x42, 0xA1]], // 2
                            }],
                            evaluator: vec![0x43, 0x44, 0x93, 0xA1], // 3 < 4
                            subconditions: vec![],
                        },
                        Condition {
                            target: Some(0),
                            pass: vec![],
                            evaluator: vec![0x41, 0xA1], // 1 (omitted)
                            subconditions: vec![],
                        },
                    ],
                }],
            },
        );
        states.insert(
            1,
            State {
                id: 1,
                entry: vec![],
                during: vec![],
                exit: vec![],
                conditions: vec![],
            },
        );
        let mut groups = BTreeMap::new();
        groups.insert(10, states);
        let esd = Esd {
            name: Some("test".into()),
            groups,
        };
        let fns = functions(&esd, &|id| id == 3000);
        assert_eq!(fns.len(), 1);
        assert_eq!(fns[0].name, "StateGroup_10");
        assert_eq!(fns[0].attacks.len(), 1);
        assert_eq!(fns[0].attacks[0].animation, 3000);
        assert_eq!(fns[0].attacks[0].goal, "cmd 1:16");
        assert_eq!(fns[0].graph.blocks[0].stmts[2].text, "cmd 1:16(3000)");
        // First branch checks `f5() == 1 && 3 < 4`
        assert!(matches!(
            &fns[0].graph.blocks[3].exit,
            Exit::Branch { cond, .. } if cond == "f5() == 1 && 3 < 4"
        ));
        // Second branch checks `f5() == 1` (backtracked cleanly!)
        assert!(matches!(
            &fns[0].graph.blocks[4].exit,
            Exit::Branch { cond, .. } if cond == "f5() == 1"
        ));
    }
}
