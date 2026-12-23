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

mod context;
use context::{constant, is_ident, looks_numeric, paren};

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
            let close = simd::find_matching_bracket(&rest.as_bytes()[open..])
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

mod render;
