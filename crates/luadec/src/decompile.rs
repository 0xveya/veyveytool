//! Symbolic decompilation of Lua 5.0 functions into a control-flow graph,
//! plus a goto-tolerant structurer that turns the graph into pseudo-Lua.
use crate::chunk::{Chunk, Constant, Function};
use crate::op::{Decoder, MAXSTACK, Op};
use crate::simd::{self, CompactIns};
use serde::Serialize;
use std::collections::HashMap;
use std::fmt::Write as _;
use veyveytool_arena::{Arena, ArenaHashMap, ArenaVec};

/// An attack the AI can queue: the animation it plays and the goal used.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Attack {
    /// Animation id relative to the character, e.g. 3000 for `a00_3000`.
    pub animation: u32,
    pub goal: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Stmt {
    pub text: String,
    /// Animations this statement plays or queues.
    pub attacks: Vec<Attack>,
}

#[derive(Clone, Debug, Serialize)]
pub enum Exit {
    Return,
    Goto(usize),
    /// `cond` is the source-level condition: true runs `yes`.
    Branch {
        cond: String,
        yes: usize,
        no: usize,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct Block {
    pub id: usize,
    pub start: usize,
    pub end: usize,
    pub stmts: Vec<Stmt>,
    pub exit: Exit,
}

#[derive(Clone, Debug, Serialize)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub label: &'static str,
    /// Jumps backwards (a loop).
    pub back: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Graph {
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FunctionView {
    /// Assigned name (`Foo_Activate`, `Goal.Update`) or `function@<line>`.
    pub name: String,
    pub params: Vec<String>,
    pub line: i32,
    /// Nesting depth (0 = main chunk).
    pub depth: usize,
    pub graph: Graph,
    pub attacks: Vec<Attack>,
}

impl FunctionView {
    /// Append pseudo-Lua for the whole function directly into `out`.
    pub fn write_source_into(&self, out: &mut String) {
        if self.depth == 0 {
            self.graph.write_source_into(out, 0);
            return;
        }
        out.push_str("function ");
        out.push_str(&self.name);
        out.push('(');
        for (i, param) in self.params.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(param);
        }
        out.push_str(")\n");
        self.graph.write_source_into(out, 1);
        out.push_str("end\n");
    }

    /// Pseudo-Lua for the whole function.
    pub fn source(&self) -> String {
        let mut out = String::with_capacity(self.graph.blocks.len() * 64 + 64);
        self.write_source_into(&mut out);
        out
    }
}

const ATOM: u8 = 12;
const POW: u8 = 10;
const UNARY: u8 = 8;
const MUL: u8 = 7;
const ADD: u8 = 6;
const CONCAT: u8 = 5;
const CMP: u8 = 3;

#[derive(Clone, Debug)]
enum Val {
    Expr(String, u8),
    Method(String, String),
    Table(Vec<String>),
    Closure(usize),
}

struct Slot {
    val: Val,
    used: bool,
    call: bool,
}

/// Zero-allocation stack array for 0..=2 CFG successors.
#[derive(Clone, Copy)]
struct SmallSucc<T: Copy> {
    items: [T; 2],
    len: u8,
}

impl<T: Copy + Default> SmallSucc<T> {
    #[inline(always)]
    fn empty() -> Self {
        Self {
            items: [T::default(); 2],
            len: 0,
        }
    }
    #[inline(always)]
    fn one(a: T) -> Self {
        Self {
            items: [a, T::default()],
            len: 1,
        }
    }
    #[inline(always)]
    fn two(a: T, b: T) -> Self {
        Self {
            items: [a, b],
            len: 2,
        }
    }
    #[inline(always)]
    fn as_slice(&self) -> &[T] {
        &self.items[..self.len as usize]
    }
}

/// Decompile every function in `chunk`, depth first, main chunk first.
pub fn all(chunk: &Chunk) -> Vec<FunctionView> {
    let decoder = Decoder::new(&chunk.layout);
    let mut out = Vec::new();
    walk(&chunk.main, decoder, "main chunk".into(), 0, &mut out);
    out
}

fn walk(f: &Function, decoder: Decoder, name: String, depth: usize, out: &mut Vec<FunctionView>) {
    let (graph, names) = veyveytool_arena::scratch_parser(|arena| {
        let ctx = Ctx::new(f, decoder, arena);
        ctx.graph(arena)
    });
    let mut attacks = Vec::new();
    veyveytool_arena::scratch_small(|arena| {
        let mut seen = arena.set::<(&str, u32)>();
        for b in &graph.blocks {
            for s in &b.stmts {
                for a in &s.attacks {
                    if seen.insert((a.goal.as_str(), a.animation)) {
                        attacks.push(a.clone());
                    }
                }
            }
        }
    });
    out.push(FunctionView {
        name,
        params: params(f),
        line: f.line,
        depth,
        graph,
        attacks,
    });
    for (i, child) in f.functions.iter().enumerate() {
        let name = names
            .get(&i)
            .cloned()
            .unwrap_or_else(|| format!("function@{}", child.line));
        walk(child, decoder, name, depth + 1, out);
    }
}

fn params(f: &Function) -> Vec<String> {
    let mut names: Vec<String> = Vec::with_capacity(f.params as usize + usize::from(f.vararg));
    names.extend(
        f.locals
            .iter()
            .filter(|l| l.start == 0)
            .take(f.params as usize)
            .map(|l| l.name.clone()),
    );
    while names.len() < f.params as usize {
        names.push(format!("arg{}", names.len()));
    }
    if f.vararg {
        names.push("...".into());
    }
    names
}

struct Ctx<'a, 'arena> {
    f: &'a Function,
    ins: ArenaVec<'arena, CompactIns>,
    flow_bits: &'arena [u64],
    locals_sorted: bool,
    /// `arg0..` for parameters when debug names were stripped (DS3, ER).
    stripped: Vec<String>,
}

#[inline]
fn is_ident(s: &str) -> bool {
    let bytes = s.as_bytes();
    let Some(&first) = bytes.first() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    if !simd::all_ident_tail(&bytes[1..]) {
        return false;
    }
    !matches!(
        s,
        "and"
            | "break"
            | "do"
            | "else"
            | "elseif"
            | "end"
            | "false"
            | "for"
            | "function"
            | "if"
            | "in"
            | "local"
            | "nil"
            | "not"
            | "or"
            | "repeat"
            | "return"
            | "then"
            | "true"
            | "until"
            | "while"
    )
}

#[inline]
fn looks_numeric(s: &str) -> bool {
    s.as_bytes()
        .first()
        .is_some_and(|&b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.'))
}

#[inline]
fn write_i64_fast(n: i64) -> String {
    match n {
        0 => return "0".into(),
        1 => return "1".into(),
        2 => return "2".into(),
        -1 => return "-1".into(),
        _ => {}
    }
    let mut buf = [0u8; 24];
    let neg = n < 0;
    let mut u = n.unsigned_abs();
    let mut i = buf.len();
    while u > 0 {
        i -= 1;
        buf[i] = b'0' + (u % 10) as u8;
        u /= 10;
    }
    if neg {
        i -= 1;
        buf[i] = b'-';
    }
    // SAFETY: `buf[i..]` contains only ASCII digits and optional '-'.
    let s = unsafe { std::str::from_utf8_unchecked(&buf[i..]) };
    s.to_owned()
}

#[inline]
fn number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        write_i64_fast(n as i64)
    } else {
        format!("{n}")
    }
}

#[inline]
fn constant(c: &Constant) -> String {
    match c {
        Constant::Nil => "nil".into(),
        Constant::Bool(true) => "true".into(),
        Constant::Bool(false) => "false".into(),
        Constant::Number(n) => number(*n),
        Constant::String(s) => format!("{s:?}"),
    }
}

#[inline]
fn paren((text, prec): (String, u8), min: u8) -> String {
    if prec < min {
        let mut s = String::with_capacity(text.len() + 2);
        s.push('(');
        s.push_str(&text);
        s.push(')');
        s
    } else {
        text
    }
}

impl<'a, 'arena> Ctx<'a, 'arena> {
    fn new(f: &'a Function, decoder: Decoder, arena: &'arena Arena) -> Self {
        let stripped = if f.locals.is_empty() {
            (0..f.params as usize).map(|i| format!("arg{i}")).collect()
        } else {
            Vec::new()
        };
        let n = f.code.len();
        let zero = CompactIns {
            op: 0,
            _pad: 0,
            a: 0,
            b: 0,
            c: 0,
            bx: 0,
            sbx: 0,
        };
        let mut ins = veyveytool_arena::filled(arena, zero, n);
        let flow_words = n.div_ceil(64);
        let flow_bits = arena.alloc_slice_zeroed::<u64>(flow_words);
        simd::decode_batch_and_flow_mask(&f.code, &decoder, ins.as_mut_slice(), flow_bits);
        let locals_sorted = f.locals.windows(2).all(|w| w[0].start <= w[1].start);
        Self {
            f,
            ins,
            flow_bits,
            locals_sorted,
            stripped,
        }
    }

    #[inline]
    fn local_at(&self, reg: usize, pc: usize) -> Option<&str> {
        if self.f.locals.is_empty() {
            return self.stripped.get(reg).map(String::as_str);
        }
        let mut index = 0;
        for local in &self.f.locals {
            if local.start > pc {
                if self.locals_sorted {
                    break;
                }
                continue;
            }
            if pc < local.end {
                if index == reg {
                    return Some(&local.name);
                }
                index += 1;
            }
        }
        None
    }

    #[inline]
    fn declared_at(&self, reg: usize, pc: usize) -> bool {
        if self.f.locals.is_empty() {
            return false;
        }
        let mut index = 0;
        for local in &self.f.locals {
            if local.start > pc {
                if self.locals_sorted {
                    break;
                }
                continue;
            }
            if pc < local.end {
                if index == reg {
                    return local.start == pc;
                }
                index += 1;
            }
        }
        false
    }

    #[inline]
    fn string_const(&self, x: usize) -> Option<&'a str> {
        match self.f.constants.get(x.checked_sub(MAXSTACK)?)? {
            Constant::String(s) => Some(s),
            _ => None,
        }
    }

    /// Instructions consumed by a CLOSURE for its upvalues.
    #[inline]
    fn closure_tail(&self, ins: &CompactIns) -> usize {
        self.f
            .functions
            .get(ins.bx as usize)
            .map_or(0, |f| f.upvalue_count as usize)
    }

    /// Successors of the block-ending instruction at `pc`, or `None` if the
    /// instruction does not end a block. Returns (successors, block end).
    #[inline]
    fn flow(&self, pc: usize) -> Option<(SmallSucc<usize>, usize)> {
        let ins = self.ins[pc];
        let jump = |from: usize, sbx: i32| (from as i64 + 1 + i64::from(sbx)).max(0) as usize;
        match Op::from(u32::from(ins.op)) {
            Op::Jmp => Some((SmallSucc::one(jump(pc, ins.sbx)), pc + 1)),
            Op::Eq | Op::Lt | Op::Le | Op::Test => {
                let next = self.ins.get(pc + 1)?;
                if Op::from(u32::from(next.op)) == Op::Jmp {
                    Some((SmallSucc::two(pc + 2, jump(pc + 1, next.sbx)), pc + 2))
                } else {
                    Some((SmallSucc::two(pc + 1, pc + 2), pc + 1))
                }
            }
            Op::LoadBool if ins.c != 0 => Some((SmallSucc::one(pc + 2), pc + 1)),
            Op::ForLoop => Some((SmallSucc::two(jump(pc, ins.sbx), pc + 1), pc + 1)),
            Op::TForLoop => Some((SmallSucc::two(pc + 1, pc + 2), pc + 1)),
            Op::TForPrep => Some((SmallSucc::one(jump(pc, ins.sbx)), pc + 1)),
            Op::Return | Op::TailCall => Some((SmallSucc::empty(), pc + 1)),
            _ => None,
        }
    }

    /// Whether register `reg` is read after `pc` before anything writes it.
    fn read_later(&self, reg: usize, pc: usize) -> bool {
        let rk = |x: usize| x < MAXSTACK && x == reg;
        for ins in self.ins.iter().skip(pc + 1) {
            let (a, b, c) = (usize::from(ins.a), usize::from(ins.b), usize::from(ins.c));
            let (reads, writes) = match Op::from(u32::from(ins.op)) {
                Op::Move | Op::Unm | Op::Not => (b == reg, a == reg),
                Op::LoadK
                | Op::LoadBool
                | Op::GetUpval
                | Op::GetGlobal
                | Op::NewTable
                | Op::Closure => (false, a == reg),
                Op::LoadNil => (false, (a..=b).contains(&reg)),
                Op::GetTable => (b == reg || rk(c), a == reg),
                Op::SetGlobal | Op::SetUpval => (a == reg, false),
                Op::SetTable => (a == reg || rk(b) || rk(c), false),
                Op::SelfOp => (b == reg, a == reg || a + 1 == reg),
                Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow => (rk(b) || rk(c), a == reg),
                Op::Concat => ((b..=c).contains(&reg), a == reg),
                Op::Eq | Op::Lt | Op::Le => (rk(b) || rk(c), false),
                Op::Test => (b == reg, false),
                Op::Call | Op::TailCall => (reg >= a && (b == 0 || reg < a + b), reg >= a),
                Op::Return => (reg >= a && (b == 0 || reg + 1 < a + b), false),
                Op::ForLoop => ((a..=a + 2).contains(&reg), (a..=a + 2).contains(&reg)),
                Op::SetList | Op::SetListO => (reg >= a, false),
                _ => (false, false),
            };
            if reads {
                return true;
            }
            if writes {
                return false;
            }
        }
        false
    }

    fn graph(&self, arena: &'arena Arena) -> (Graph, HashMap<usize, String>) {
        let n = self.ins.len();
        let is_leader = arena.alloc_slice_zeroed::<u8>(n);
        if n > 0 {
            is_leader[0] = 1;
        }
        // Scan only the control-flow / closure instructions marked by the
        // SIMD batch decoder, skipping ~85% of straight-line bytecode words.
        let mut min_pc = 0usize;
        for (word_idx, &word) in self.flow_bits.iter().enumerate() {
            let mut bits = word;
            let base = word_idx * 64;
            while bits != 0 {
                let pc = base + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                if pc >= n {
                    break;
                }
                if pc < min_pc {
                    continue;
                }
                if Op::from(u32::from(self.ins[pc].op)) == Op::Closure {
                    min_pc = pc + 1 + self.closure_tail(&self.ins[pc]);
                    continue;
                }
                if let Some((succ, end)) = self.flow(pc) {
                    for &s in succ.as_slice() {
                        if s < n {
                            is_leader[s] = 1;
                        }
                    }
                    if end < n {
                        is_leader[end] = 1;
                    }
                    min_pc = end;
                }
            }
        }
        let mut starts = arena.vec::<usize>();
        simd::collect_nonzero_indices(is_leader, &mut starts);
        let block_of = |pc: usize| starts.partition_point(|s| *s <= pc).saturating_sub(1);
        let mut names = HashMap::new();
        let mut values: ArenaHashMap<'arena, String, f64> = arena.map();
        let mut blocks = Vec::with_capacity(starts.len().max(1));
        let reg_cap = usize::from(self.f.max_stack).max(32) + 4;
        let mut regs: ArenaVec<'arena, Option<Slot>> = arena.vec_with_capacity(reg_cap);
        regs.resize_with(reg_cap, || None);

        for (id, &start) in starts.iter().enumerate() {
            let end = starts.get(id + 1).copied().unwrap_or(n);
            for slot in regs.iter_mut() {
                *slot = None;
            }
            let mut sim = Sim {
                ctx: self,
                regs: &mut regs,
                stmts: Vec::new(),
                multret: None,
                names: &mut names,
                values: &mut values,
                arena,
            };
            let exit = sim.run(start, end, &block_of, n);
            let mut stmts = sim.stmts;
            if let Exit::Return = exit
                && stmts.last().is_some_and(|s| s.text == "return")
                && end == n
            {
                stmts.pop();
            }
            blocks.push(Block {
                id,
                start,
                end,
                stmts,
                exit,
            });
        }
        if blocks.is_empty() {
            blocks.push(Block {
                id: 0,
                start: 0,
                end: 0,
                stmts: Vec::new(),
                exit: Exit::Return,
            });
        }
        (Graph { blocks }, names)
    }
}

struct Sim<'a, 'b, 'arena> {
    ctx: &'b Ctx<'a, 'arena>,
    regs: &'b mut ArenaVec<'arena, Option<Slot>>,
    stmts: Vec<Stmt>,
    multret: Option<usize>,
    names: &'b mut HashMap<usize, String>,
    /// Locals assigned a number literal, for resolving `AttID`-style args.
    values: &'b mut ArenaHashMap<'arena, String, f64>,
    arena: &'arena Arena,
}

impl<'arena> Sim<'_, '_, 'arena> {
    #[inline]
    fn reg_get(&self, reg: usize) -> Option<&Slot> {
        self.regs.get(reg).and_then(Option::as_ref)
    }

    #[inline]
    fn reg_get_mut(&mut self, reg: usize) -> Option<&mut Slot> {
        self.regs.get_mut(reg).and_then(Option::as_mut)
    }

    #[inline]
    fn reg_set(&mut self, reg: usize, slot: Slot) {
        if reg >= self.regs.len() {
            self.regs.resize_with(reg + 8, || None);
        }
        self.regs[reg] = Some(slot);
    }

    #[inline]
    fn reg_take(&mut self, reg: usize) -> Option<Slot> {
        self.regs.get_mut(reg).and_then(Option::take)
    }

    #[inline]
    fn emit(&mut self, text: String) {
        let attacks = attacks_of_in(&text, self.values, self.arena);
        self.stmts.push(Stmt { text, attacks });
    }

    fn render(&self, val: &Val) -> (String, u8) {
        match val {
            Val::Expr(text, prec) => (text.clone(), *prec),
            Val::Method(obj, name) => (format!("{obj}.{name}"), ATOM),
            Val::Table(fields) => (format!("{{{}}}", fields.join(", ")), ATOM),
            Val::Closure(index) => {
                let name = self.names.get(index);
                let params = self
                    .ctx
                    .f
                    .functions
                    .get(*index)
                    .map(params)
                    .unwrap_or_default();
                match name {
                    Some(name) => (
                        format!("function {name}({}) … end", params.join(", ")),
                        ATOM,
                    ),
                    None => (format!("function({}) … end", params.join(", ")), ATOM),
                }
            }
        }
    }

    fn read(&mut self, reg: usize, pc: usize) -> (String, u8) {
        if let Some(name) = self.ctx.local_at(reg, pc) {
            return (name.to_owned(), ATOM);
        }
        if let Some(slot) = self.reg_get_mut(reg) {
            slot.used = true;
            // Borrow immutably via re-get after setting `used` so we skip cloning `Val`!
            let slot_ref = self.regs[reg].as_ref().expect("just verified");
            return self.render(&slot_ref.val);
        }
        (format!("R{reg}"), ATOM)
    }

    #[inline]
    fn rk(&mut self, x: usize, pc: usize) -> (String, u8) {
        if x >= MAXSTACK {
            self.ctx
                .f
                .constants
                .get(x - MAXSTACK)
                .map_or(("?".into(), ATOM), |c| (constant(c), ATOM))
        } else {
            self.read(x, pc)
        }
    }

    fn index(&mut self, obj: (String, u8), key: usize, pc: usize) -> String {
        let obj = paren(obj, ATOM);
        match self.ctx.string_const(key) {
            Some(name) if is_ident(name) => format!("{obj}.{name}"),
            _ => format!("{obj}[{}]", self.rk(key, pc).0),
        }
    }

    /// Store `val` in `reg`, emitting an assignment when it is a named local.
    fn write(&mut self, reg: usize, pc: usize, val: Val, call: bool) {
        if let Some(name) = self.ctx.local_at(reg, pc + 1) {
            if let Val::Closure(index) = val {
                self.names.entry(index).or_insert_with(|| name.to_owned());
            }
            let text = self.render(&val).0;
            let declared = self.ctx.declared_at(reg, pc + 1);
            if looks_numeric(&text)
                && let Ok(value) = text.parse::<f64>()
            {
                if let Some(existing) = self.values.get_mut(name) {
                    *existing = value;
                } else {
                    self.values.insert(name.to_owned(), value);
                }
            } else {
                self.values.remove(name);
            }
            let _ = self.reg_take(reg);
            self.emit(if declared {
                format!("local {name} = {text}")
            } else {
                format!("{name} = {text}")
            });
            return;
        }
        self.flush(reg);
        self.reg_set(
            reg,
            Slot {
                val,
                used: false,
                call,
            },
        );
    }

    /// A call result a condition reads that later code reads again:
    /// name it first, so both see one value.
    fn bind_live(&mut self, reg: usize, pc: usize) {
        if reg >= MAXSTACK || self.ctx.local_at(reg, pc).is_some() {
            return;
        }
        let Some(slot) = self.reg_get(reg) else {
            return;
        };
        if !slot.call || !self.ctx.read_later(reg, pc) {
            return;
        }
        let text = self.render(&slot.val).0;
        self.emit(format!("R{reg} = {text}"));
        self.reg_set(
            reg,
            Slot {
                val: Val::Expr(format!("R{reg}"), ATOM),
                used: true,
                call: false,
            },
        );
    }

    /// An unread call result that is about to be lost still ran.
    #[inline]
    fn flush(&mut self, reg: usize) {
        if let Some(slot) = self.reg_take(reg)
            && slot.call
            && !slot.used
        {
            let text = self.render(&slot.val).0;
            self.push_call(text);
        }
    }

    #[inline]
    fn push_call(&mut self, text: String) {
        self.emit(text);
    }

    fn call_text(&mut self, ins: &CompactIns, pc: usize) -> String {
        let a = usize::from(ins.a);
        let b = usize::from(ins.b);
        let last = if b == 0 {
            self.multret.unwrap_or(a)
        } else {
            a + b - 1
        };
        let (callee, first) = match self.reg_get(a).map(|s| &s.val) {
            Some(Val::Method(obj, name)) => (format!("{obj}:{name}"), a + 2),
            _ => (paren(self.read(a, pc), ATOM), a + 1),
        };
        let mut out = String::with_capacity(callee.len() + 32);
        out.push_str(&callee);
        out.push('(');
        let mut sep = false;
        for r in first..=last {
            if r > a {
                if sep {
                    out.push_str(", ");
                }
                let arg = self.read(r, pc).0;
                out.push_str(&arg);
                sep = true;
            }
        }
        out.push(')');
        for r in a..=last.max(a + 1) {
            if self.ctx.local_at(r, pc).is_none() {
                let _ = self.reg_take(r);
            }
        }
        self.multret = None;
        out
    }

    fn run(
        &mut self,
        start: usize,
        end: usize,
        block_of: &dyn Fn(usize) -> usize,
        n: usize,
    ) -> Exit {
        let mut pc = start;
        while pc < end {
            let ins = self.ctx.ins[pc];
            let (a, b, c) = (usize::from(ins.a), usize::from(ins.b), usize::from(ins.c));
            let bx = ins.bx as usize;
            let op = Op::from(u32::from(ins.op));
            match op {
                Op::Move => {
                    let v = self.read(b, pc);
                    self.write(a, pc, Val::Expr(v.0, v.1), false);
                }
                Op::LoadK => {
                    let text = self.ctx.f.constants.get(bx).map_or("?".into(), constant);
                    self.write(a, pc, Val::Expr(text, ATOM), false);
                }
                Op::LoadBool => {
                    self.write(
                        a,
                        pc,
                        Val::Expr(if b != 0 { "true" } else { "false" }.into(), ATOM),
                        false,
                    );
                    if c != 0 {
                        return self.finish(Exit::Goto(block_of(pc + 2)));
                    }
                }
                Op::LoadNil => {
                    for r in a..=b {
                        self.write(r, pc, Val::Expr("nil".into(), ATOM), false);
                    }
                }
                Op::GetUpval => {
                    let name = self
                        .ctx
                        .f
                        .upvalues
                        .get(b)
                        .cloned()
                        .unwrap_or_else(|| format!("U{b}"));
                    self.write(a, pc, Val::Expr(name, ATOM), false);
                }
                Op::GetGlobal => {
                    let name = match self.ctx.f.constants.get(bx) {
                        Some(Constant::String(s)) => s.clone(),
                        other => format!("_G[{}]", other.map_or("?".into(), constant)),
                    };
                    self.write(a, pc, Val::Expr(name, ATOM), false);
                }
                Op::GetTable => {
                    let obj = self.read(b, pc);
                    let text = self.index(obj, c, pc);
                    self.write(a, pc, Val::Expr(text, ATOM), false);
                }
                Op::SetGlobal => {
                    let name = match self.ctx.f.constants.get(bx) {
                        Some(Constant::String(s)) => s.clone(),
                        _ => "?".into(),
                    };
                    if let Some(Slot {
                        val: Val::Closure(i),
                        ..
                    }) = self.reg_get(a)
                    {
                        let i = *i;
                        self.names.insert(i, name);
                        let v = self.read(a, pc).0;
                        self.emit(v);
                    } else {
                        let v = self.read(a, pc).0;
                        self.emit(format!("{name} = {v}"));
                    }
                }
                Op::SetUpval => {
                    let name = self
                        .ctx
                        .f
                        .upvalues
                        .get(b)
                        .cloned()
                        .unwrap_or_else(|| format!("U{b}"));
                    let v = self.read(a, pc).0;
                    self.emit(format!("{name} = {v}"));
                }
                Op::SetTable => {
                    let key_text = match self.ctx.string_const(b) {
                        Some(k) if is_ident(k) => k.to_owned(),
                        _ => format!("[{}]", self.rk(b, pc).0),
                    };
                    let closure_idx = if c < MAXSTACK {
                        match self.reg_get(c).map(|s| &s.val) {
                            Some(Val::Closure(i)) => Some(*i),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    let v = self.rk(c, pc).0;
                    let pending = self.ctx.local_at(a, pc).is_none()
                        && matches!(
                            self.reg_get(a),
                            Some(Slot {
                                val: Val::Table(_),
                                ..
                            })
                        );
                    if pending {
                        if let Some(Slot {
                            val: Val::Table(fields),
                            ..
                        }) = self.reg_get_mut(a)
                        {
                            fields.push(format!("{key_text} = {v}"));
                        }
                    } else {
                        let obj = paren(self.read(a, pc), ATOM);
                        let target = if key_text.starts_with('[') {
                            format!("{obj}{key_text}")
                        } else {
                            format!("{obj}.{key_text}")
                        };
                        if let Some(i) = closure_idx {
                            self.names.insert(i, target.clone());
                        }
                        self.emit(format!("{target} = {v}"));
                    }
                }
                Op::NewTable => self.write(a, pc, Val::Table(Vec::new()), false),
                Op::SelfOp => {
                    let obj = paren(self.read(b, pc), ATOM);
                    let name = self
                        .ctx
                        .string_const(c)
                        .map(str::to_owned)
                        .unwrap_or_else(|| "?".into());
                    self.reg_set(
                        a + 1,
                        Slot {
                            val: Val::Expr(obj.clone(), ATOM),
                            used: true,
                            call: false,
                        },
                    );
                    self.reg_set(
                        a,
                        Slot {
                            val: Val::Method(obj, name),
                            used: true,
                            call: false,
                        },
                    );
                }
                Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow => {
                    let (sym, prec) = match op {
                        Op::Add => ("+", ADD),
                        Op::Sub => ("-", ADD),
                        Op::Mul => ("*", MUL),
                        Op::Div => ("/", MUL),
                        _ => ("^", POW),
                    };
                    let l = paren(self.rk(b, pc), prec);
                    let r = paren(self.rk(c, pc), prec + 1);
                    self.write(a, pc, Val::Expr(format!("{l} {sym} {r}"), prec), false);
                }
                Op::Unm | Op::Not => {
                    let v = paren(self.read(b, pc), UNARY);
                    let text = if op == Op::Unm {
                        format!("-{v}")
                    } else {
                        format!("not {v}")
                    };
                    self.write(a, pc, Val::Expr(text, UNARY), false);
                }
                Op::Concat => {
                    let mut out = String::new();
                    for (idx, r) in (b..=c).enumerate() {
                        if idx > 0 {
                            out.push_str(" .. ");
                        }
                        out.push_str(&paren(self.read(r, pc), CONCAT + 1));
                    }
                    self.write(a, pc, Val::Expr(out, CONCAT), false);
                }
                Op::Jmp => {
                    let target = (pc as i64 + 1 + i64::from(ins.sbx)).max(0) as usize;
                    return self.finish(Exit::Goto(block_of(target.min(n.saturating_sub(1)))));
                }
                Op::Eq | Op::Lt | Op::Le => {
                    self.bind_live(b, pc);
                    self.bind_live(c, pc);
                    let l = paren(self.rk(b, pc), CMP + 1);
                    let r = paren(self.rk(c, pc), CMP + 1);
                    let sym = match (op, a != 0) {
                        (Op::Eq, false) => "==",
                        (Op::Eq, true) => "~=",
                        (Op::Lt, false) => "<",
                        (Op::Lt, true) => ">=",
                        (Op::Le, false) => "<=",
                        _ => ">",
                    };
                    return self.branch(format!("{l} {sym} {r}"), pc, block_of, n);
                }
                Op::Test => {
                    self.bind_live(b, pc);
                    let v = self.read(b, pc);
                    let cond = if c == 0 {
                        v.0
                    } else {
                        format!("not {}", paren(v, UNARY))
                    };
                    return self.branch(cond, pc, block_of, n);
                }
                Op::Call => {
                    let text = self.call_text(&ins, pc);
                    match c {
                        1 => self.push_call(text),
                        2 => self.write(a, pc, Val::Expr(text, ATOM), true),
                        0 => {
                            self.write(a, pc, Val::Expr(text, ATOM), true);
                            self.multret = Some(a);
                        }
                        _ => {
                            let local = self.ctx.declared_at(a, pc + 1);
                            let mut line = String::with_capacity(text.len() + 32);
                            if local {
                                line.push_str("local ");
                            }
                            for (idx, r) in (a..a + c - 1).enumerate() {
                                if idx > 0 {
                                    line.push_str(", ");
                                }
                                if let Some(name) = self.ctx.local_at(r, pc + 1) {
                                    line.push_str(name);
                                } else {
                                    let _ = write!(&mut line, "R{r}");
                                }
                            }
                            line.push_str(" = ");
                            line.push_str(&text);
                            self.emit(line);
                        }
                    }
                }
                Op::TailCall => {
                    let text = self.call_text(&ins, pc);
                    self.emit(format!("return {text}"));
                    return self.finish(Exit::Return);
                }
                Op::Return => {
                    if b == 1 {
                        self.emit("return".into());
                    } else {
                        let last = if b == 0 {
                            self.multret.unwrap_or(a)
                        } else {
                            a + b - 1
                        };
                        let mut line = String::new();
                        let mut count = 0usize;
                        for r in (a..last.max(a)).chain(if b == 0 { Some(last) } else { None }) {
                            if r >= a {
                                if count == 0 {
                                    line.push_str("return ");
                                } else {
                                    line.push_str(", ");
                                }
                                line.push_str(&self.read(r, pc).0);
                                count += 1;
                            }
                        }
                        if count == 0 {
                            self.emit("return".into());
                        } else {
                            self.emit(line);
                        }
                    }
                    return self.finish(Exit::Return);
                }
                Op::ForLoop => {
                    let var = self.read(a, pc).0;
                    let limit = self.read(a + 1, pc).0;
                    let step = self.read(a + 2, pc).0;
                    let body = (pc as i64 + 1 + i64::from(ins.sbx)).max(0) as usize;
                    let cond = if step == "1" {
                        format!("for {var} … {limit}")
                    } else {
                        format!("for {var} … {limit}, step {step}")
                    };
                    return self.finish(Exit::Branch {
                        cond,
                        yes: block_of(body),
                        no: block_of((pc + 1).min(n - 1)),
                    });
                }
                Op::TForLoop => {
                    let mut vars = String::new();
                    for (idx, r) in (a + 2..a + 2 + c.max(1)).enumerate() {
                        if idx > 0 {
                            vars.push_str(", ");
                        }
                        vars.push_str(&self.read(r, pc).0);
                    }
                    let iter = self.read(a, pc).0;
                    let cond = format!("for {vars} in {iter}");
                    return self.finish(Exit::Branch {
                        cond,
                        yes: block_of(pc + 1),
                        no: block_of((pc + 2).min(n - 1)),
                    });
                }
                Op::TForPrep => {
                    let target = (pc as i64 + 1 + i64::from(ins.sbx)).max(0) as usize;
                    return self.finish(Exit::Goto(block_of(target.min(n - 1))));
                }
                Op::SetList | Op::SetListO => {
                    let last = if op == Op::SetListO {
                        self.multret.unwrap_or(a)
                    } else {
                        a + (bx % 32) + 1
                    };
                    let mut items = self.arena.vec_with_capacity(last.saturating_sub(a));
                    for r in a + 1..=last {
                        items.push(self.read(r, pc).0);
                    }
                    for r in a + 1..=last {
                        let _ = self.reg_take(r);
                    }
                    if let Some(Slot {
                        val: Val::Table(fields),
                        ..
                    }) = self.reg_get_mut(a)
                    {
                        fields.extend(items);
                    }
                }
                Op::Close => {}
                Op::Closure => {
                    self.write(a, pc, Val::Closure(bx), false);
                    pc += self.ctx.closure_tail(&ins);
                }
                Op::Unknown(code) => self.emit(format!("-- unknown opcode {code}")),
            }
            pc += 1;
        }
        if end >= n {
            self.finish(Exit::Return)
        } else {
            self.finish(Exit::Goto(block_of(end)))
        }
    }

    fn branch(
        &mut self,
        cond: String,
        pc: usize,
        block_of: &dyn Fn(usize) -> usize,
        n: usize,
    ) -> Exit {
        let (succ, _) = self
            .ctx
            .flow(pc)
            .unwrap_or((SmallSucc::two(pc + 1, pc + 2), pc + 1));
        let clamp = |p: usize| block_of(p.min(n.saturating_sub(1)));
        let s = succ.as_slice();
        self.finish(Exit::Branch {
            cond,
            yes: clamp(s[0]),
            no: clamp(s[1]),
        })
    }

    /// End the block. Unread values left in registers are emitted in ascending register order.
    fn finish(&mut self, exit: Exit) -> Exit {
        let mut pending = self.arena.vec::<usize>();
        for (r, slot) in self.regs.iter().enumerate() {
            if let Some(s) = slot
                && !s.used
            {
                pending.push(r);
            }
        }
        for reg in pending {
            if let Some(slot) = self.reg_take(reg) {
                let text = self.render(&slot.val).0;
                if !matches!(slot.val, Val::Closure(_)) {
                    self.emit(format!("R{reg} = {text}"));
                }
            }
        }
        exit
    }
}

/// Animations a statement plays: the animation argument of
/// `goal:AddSubGoal(GOAL_COMMON_Attack, 10, 3000, ...)`, and attack-range ids
/// (3000-9999) passed to helpers such as `Approach_and_Attack_Act` or listed
/// in act tables, with locals like `AttID = 3005` resolved.
fn attacks_of_in(text: &str, values: &ArenaHashMap<'_, String, f64>, arena: &Arena) -> Vec<Attack> {
    if !simd::contains_paren_or_brace(text.as_bytes()) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut args = arena.vec::<&str>();
    let resolve = |arg: &str| -> Option<u32> {
        let arg = arg.trim();
        let value = if looks_numeric(arg) {
            arg.parse::<f64>().ok()
        } else {
            None
        }
        .or_else(|| values.get(arg).copied())?;
        (value.fract() == 0.0 && (0.0..1e9).contains(&value)).then_some(value as u32)
    };
    let mut rest = text;
    while let Some(open) = rest.find(['(', '{']) {
        let is_brace = rest.as_bytes()[open] == b'{';
        let callee = rest[..open]
            .rsplit([' ', '=', '(', ',', '{'])
            .next()
            .unwrap_or("");
        let name = callee.rsplit([':', '.']).next().unwrap_or("");
        let sub_goal = matches!(
            name,
            "AddSubGoal" | "AddSubGoal_Front" | "AddFinallySubGoal" | "AddTopGoal"
        );
        let is_attack_call = is_brace
            || name.contains("Attack")
            || (name.starts_with("Att") && !name.starts_with("Attr"));
        if sub_goal || is_attack_call {
            let close = simd::find_matching_bracket(rest[open..].as_bytes())
                .map_or(rest.len(), |c| open + c);
            let inner = &rest[open + 1..close.min(rest.len())];
            args.clear();
            simd::split_args_into(inner, &mut args);
            if sub_goal {
                if let (Some(&goal), Some(anim)) =
                    (args.first(), args.get(2).and_then(|a| resolve(a)))
                    && anim >= 100
                {
                    out.push(Attack {
                        animation: anim,
                        goal: goal.trim().to_owned(),
                    });
                }
            } else {
                for &arg in &args {
                    if let Some(anim) = resolve(arg).filter(|a| (3000..10_000).contains(a)) {
                        let goal = if name.is_empty() {
                            "act table".to_owned()
                        } else {
                            name.to_owned()
                        };
                        out.push(Attack {
                            animation: anim,
                            goal,
                        });
                    }
                }
            }
        }
        rest = &rest[open + 1..];
    }
    out.dedup();
    out
}

const INDENT: &str = "                                                                ";

enum EmitLine<'a> {
    Ref(&'a str),
    Owned(String),
}

impl EmitLine<'_> {
    #[inline(always)]
    fn as_str(&self) -> &str {
        match self {
            Self::Ref(s) => s,
            Self::Owned(s) => s.as_str(),
        }
    }
}

#[inline]
fn push_indent(out: &mut String, depth: usize) {
    let mut spaces = depth * 4;
    while spaces > INDENT.len() {
        out.push_str(INDENT);
        spaces -= INDENT.len();
    }
    out.push_str(&INDENT[..spaces]);
}

impl Graph {
    #[inline]
    fn successors_inline(&self, id: usize) -> SmallSucc<(usize, &'static str)> {
        match &self.blocks[id].exit {
            Exit::Return => SmallSucc::empty(),
            Exit::Goto(t) => SmallSucc::one((*t, "")),
            Exit::Branch { yes, no, .. } => SmallSucc::two((*yes, "yes"), (*no, "no")),
        }
    }

    pub fn successors(&self, id: usize) -> Vec<(usize, &'static str)> {
        self.successors_inline(id).as_slice().to_vec()
    }

    #[inline]
    pub fn is_back(&self, from: usize, to: usize) -> bool {
        self.blocks[to].start <= self.blocks[from].start
    }

    pub fn edges(&self) -> Vec<Edge> {
        let mut out = Vec::with_capacity(self.blocks.len() * 2);
        for from in 0..self.blocks.len() {
            for &(to, label) in self.successors_inline(from).as_slice() {
                out.push(Edge {
                    from,
                    to,
                    label,
                    back: self.is_back(from, to),
                });
            }
        }
        out
    }

    /// Blocks reachable from the entry (the compiler leaves an implicit
    /// `return` after explicit ones that nothing jumps to).
    pub fn reachable(&self) -> Vec<bool> {
        let n = self.blocks.len();
        let mut seen = vec![false; n];
        veyveytool_arena::scratch_small(|arena| {
            let mut stack = arena.vec_with_capacity(n.min(64));
            stack.push(0usize);
            while let Some(id) = stack.pop() {
                if id >= n || seen[id] {
                    continue;
                }
                seen[id] = true;
                for &(t, _) in self.successors_inline(id).as_slice() {
                    stack.push(t);
                }
            }
        });
        seen
    }

    /// (column, row) for each block: rows are the longest forward path from
    /// the entry, columns order blocks within a row by bytecode position.
    /// Unreachable blocks share row 0 after the reachable ones.
    pub fn layout(&self) -> Vec<(usize, usize)> {
        let n = self.blocks.len();
        let reachable = self.reachable();
        veyveytool_arena::scratch_small(|arena| {
            let row = arena.alloc_slice_zeroed::<usize>(n);
            let mut max_row = 0usize;
            for (id, &is_reach) in reachable.iter().enumerate() {
                if !is_reach {
                    continue;
                }
                let next_r = row[id] + 1;
                for &(to, _) in self.successors_inline(id).as_slice() {
                    if !self.is_back(id, to) && next_r > row[to] {
                        row[to] = next_r;
                        max_row = max_row.max(next_r);
                    }
                }
            }
            let used = arena.alloc_slice_zeroed::<usize>(max_row + 1);
            let mut out = vec![(0usize, 0usize); n];
            for (id, &is_reach) in reachable.iter().enumerate() {
                if is_reach {
                    let r = row[id];
                    out[id] = (used[r], r);
                    used[r] += 1;
                }
            }
            for (id, &is_reach) in reachable.iter().enumerate() {
                if !is_reach {
                    let r = row[id];
                    out[id] = (used[r], r);
                    used[r] += 1;
                }
            }
            out
        })
    }

    /// Immediate post-dominator over forward edges (`None` = function exit).
    /// Because every forward edge satisfies `to > id`, one reverse pass with
    /// Cooper-Harvey-Kennedy pointer intersection computes exact `ipdom` in O(E).
    fn ipdom_in<'a>(&self, arena: &'a Arena) -> ArenaVec<'a, Option<usize>> {
        let n = self.blocks.len();
        let mut ipdom = veyveytool_arena::filled(arena, None::<usize>, n);
        #[inline]
        fn intersect(ipdom: &[Option<usize>], mut a: usize, mut b: usize) -> Option<usize> {
            while a != b {
                while a < b {
                    a = ipdom[a]?;
                }
                while b < a {
                    b = ipdom[b]?;
                }
            }
            Some(a)
        }
        for id in (0..n).rev() {
            let mut dom: Option<usize> = None;
            let mut has_succ = false;
            for &(to, _) in self.successors_inline(id).as_slice() {
                if self.is_back(id, to) {
                    continue;
                }
                if !has_succ {
                    dom = Some(to);
                    has_succ = true;
                } else if let Some(cur) = dom {
                    dom = intersect(&ipdom, cur, to);
                }
            }
            ipdom[id] = dom;
        }
        ipdom
    }

    /// Readable pseudo-Lua. Structured `if`/`else` where the graph allows,
    /// labels and `goto` for loops and anything irreducible.
    pub fn source(&self) -> String {
        let mut text = String::new();
        self.write_source_into(&mut text, 0);
        text
    }

    /// Append readable pseudo-Lua directly into `text` with `base_indent` extra
    /// indentation levels, avoiding per-statement String clones and double copies.
    pub fn write_source_into(&self, text: &mut String, base_indent: usize) {
        let n = self.blocks.len();
        veyveytool_arena::scratch_small(|arena| {
            let ipdom = self.ipdom_in(arena);
            let preds = arena.alloc_slice_zeroed::<usize>(n);
            for from in 0..n {
                for &(to, _) in self.successors_inline(from).as_slice() {
                    preds[to] += 1;
                }
            }
            let mut out: ArenaVec<'_, (usize, EmitLine<'_>)> = arena.vec_with_capacity(n * 3);
            let emitted = arena.alloc_slice_zeroed::<u8>(n);
            let labels = arena.alloc_slice_zeroed::<u8>(n);
            let mut starts = veyveytool_arena::filled(arena, None::<(usize, usize)>, n);
            self.emit(
                0,
                None,
                base_indent,
                &ipdom,
                preds,
                &mut out,
                emitted,
                labels,
                &mut starts,
            );
            // Anything unreachable from the structure walk (rare) goes last.
            for id in 0..n {
                let block = &self.blocks[id];
                if emitted[id] == 0
                    && !(block.stmts.is_empty() && matches!(block.exit, Exit::Return))
                {
                    labels[id] = 1;
                    self.emit(
                        id,
                        None,
                        base_indent,
                        &ipdom,
                        preds,
                        &mut out,
                        emitted,
                        labels,
                        &mut starts,
                    );
                }
            }
            let mut inserts: ArenaVec<'_, (usize, usize, usize)> = arena.vec();
            for (l, &flag) in labels.iter().enumerate() {
                if flag != 0
                    && let Some((at, depth)) = starts[l]
                {
                    inserts.push((at, depth, l));
                }
            }
            // Match exact original label ordering when multiple labels target the same line:
            // original iterated BTreeSet ascending, reverse-sorted by `at` stably, and inserted
            // into `out`, which places lower label IDs first at identical `at`.
            inserts.sort_by_key(|&(at, _, l)| (at, l));

            let est_bytes: usize = out
                .iter()
                .map(|(d, l)| d * 4 + l.as_str().len() + 1)
                .sum::<usize>()
                + inserts.len() * 16;
            text.reserve(est_bytes);
            let mut ins_idx = 0usize;
            for (line_idx, (depth, line)) in out.iter().enumerate() {
                while ins_idx < inserts.len() && inserts[ins_idx].0 == line_idx {
                    let (_, ldepth, label) = inserts[ins_idx];
                    push_indent(text, ldepth);
                    let _ = writeln!(text, "::L{label}::");
                    ins_idx += 1;
                }
                push_indent(text, *depth);
                text.push_str(line.as_str());
                text.push('\n');
            }
            while ins_idx < inserts.len() {
                let (_, ldepth, label) = inserts[ins_idx];
                push_indent(text, ldepth);
                let _ = writeln!(text, "::L{label}::");
                ins_idx += 1;
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn emit<'a>(
        &'a self,
        first: usize,
        stop: Option<usize>,
        depth: usize,
        ipdom: &[Option<usize>],
        preds: &[usize],
        out: &mut ArenaVec<'_, (usize, EmitLine<'a>)>,
        emitted: &mut [u8],
        labels: &mut [u8],
        starts: &mut [Option<(usize, usize)>],
    ) {
        let mut current = Some(first);
        while let Some(id) = current {
            if Some(id) == stop {
                return;
            }
            if emitted[id] != 0 {
                labels[id] = 1;
                out.push((depth, EmitLine::Owned(format!("goto L{id}"))));
                return;
            }
            emitted[id] = 1;
            starts[id] = Some((out.len(), depth));
            let block = &self.blocks[id];
            for stmt in &block.stmts {
                out.push((depth, EmitLine::Ref(stmt.text.as_str())));
            }
            match &block.exit {
                Exit::Return => return,
                Exit::Goto(t) => {
                    if self.is_back(id, *t) {
                        labels[*t] = 1;
                        out.push((depth, EmitLine::Owned(format!("goto L{t}"))));
                        return;
                    }
                    current = Some(*t);
                }
                Exit::Branch { cond, yes, no } => {
                    let (yes, no) = (*yes, *no);
                    if self.is_back(id, yes) || self.is_back(id, no) {
                        // Loop footer (for/repeat): jump back while it holds.
                        let (back, cont, line) = if self.is_back(id, yes) {
                            (yes, no, format!("if {cond} then goto L{yes} end"))
                        } else {
                            (no, yes, format!("if not ({cond}) then goto L{no} end"))
                        };
                        labels[back] = 1;
                        out.push((depth, EmitLine::Owned(line)));
                        current = Some(cont);
                        continue;
                    }
                    let join = ipdom[id];
                    if Some(yes) == join {
                        out.push((depth, EmitLine::Owned(format!("if not ({cond}) then"))));
                        self.emit(
                            no,
                            join,
                            depth + 1,
                            ipdom,
                            preds,
                            out,
                            emitted,
                            labels,
                            starts,
                        );
                    } else {
                        out.push((depth, EmitLine::Owned(format!("if {cond} then"))));
                        self.emit(
                            yes,
                            join,
                            depth + 1,
                            ipdom,
                            preds,
                            out,
                            emitted,
                            labels,
                            starts,
                        );
                        let mut no = no;
                        // `else if` with nothing else in between reads as `elseif`.
                        while Some(no) != join {
                            let next = &self.blocks[no];
                            match &next.exit {
                                Exit::Branch {
                                    cond,
                                    yes,
                                    no: other,
                                } if next.stmts.is_empty()
                                    && preds[no] == 1
                                    && emitted[no] == 0
                                    && ipdom[no] == join
                                    && Some(*yes) != join
                                    && !self.is_back(no, *yes)
                                    && !self.is_back(no, *other) =>
                                {
                                    emitted[no] = 1;
                                    starts[no] = Some((out.len(), depth));
                                    out.push((
                                        depth,
                                        EmitLine::Owned(format!("elseif {cond} then")),
                                    ));
                                    self.emit(
                                        *yes,
                                        join,
                                        depth + 1,
                                        ipdom,
                                        preds,
                                        out,
                                        emitted,
                                        labels,
                                        starts,
                                    );
                                    no = *other;
                                }
                                _ => {
                                    out.push((depth, EmitLine::Ref("else")));
                                    self.emit(
                                        no,
                                        join,
                                        depth + 1,
                                        ipdom,
                                        preds,
                                        out,
                                        emitted,
                                        labels,
                                        starts,
                                    );
                                    break;
                                }
                            }
                        }
                    }
                    out.push((depth, EmitLine::Ref("end")));
                    current = join;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_attacks() {
        veyveytool_arena::scratch_small(|arena| {
            let none = arena.map::<String, f64>();
            let a = attacks_of_in(
                "goal:AddSubGoal(GOAL_COMMON_Attack, 10, 3000, TARGET_ENE_0, DIST_Middle, 0)",
                &none,
                arena,
            );
            assert_eq!(
                a,
                vec![Attack {
                    animation: 3000,
                    goal: "GOAL_COMMON_Attack".into()
                }]
            );
            assert!(
                attacks_of_in(
                    "goal:AddSubGoal(GOAL_COMMON_ApproachTarget, 5, TARGET_ENE_0, 2, TARGET_SELF, false, -1)",
                    &none,
                    arena
                )
                .is_empty()
            );
            let mut values = arena.map::<String, f64>();
            values.insert("AttID".to_owned(), 3005.0);
            let b = attacks_of_in(
                "Approach_and_Attack_Act(ai, goal, AppDist, DashDist, Odds_Guard, AttID, AttDist)",
                &values,
                arena,
            );
            assert_eq!(b[0].animation, 3005);
            let c = attacks_of_in(
                "defFuncParamTbl[3] = {Att3002_Dist_max, 0, 3002, DIST_Middle}",
                &none,
                arena,
            );
            assert_eq!(c[0].animation, 3002);
        });
    }

    #[test]
    fn ipdom_matches_diamond_and_nested_if() {
        let g = Graph {
            blocks: vec![
                Block {
                    id: 0,
                    start: 0,
                    end: 1,
                    stmts: vec![],
                    exit: Exit::Branch {
                        cond: "a".into(),
                        yes: 1,
                        no: 2,
                    },
                },
                Block {
                    id: 1,
                    start: 1,
                    end: 2,
                    stmts: vec![],
                    exit: Exit::Goto(3),
                },
                Block {
                    id: 2,
                    start: 2,
                    end: 3,
                    stmts: vec![],
                    exit: Exit::Goto(3),
                },
                Block {
                    id: 3,
                    start: 3,
                    end: 4,
                    stmts: vec![],
                    exit: Exit::Return,
                },
            ],
        };
        veyveytool_arena::scratch_small(|arena| {
            let ip = g.ipdom_in(arena);
            assert_eq!(ip.as_slice(), &[Some(3), Some(3), Some(3), None]);
        });
    }
}
