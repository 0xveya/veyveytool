//! Symbolic decompilation of Lua 5.0 functions into a control-flow graph,
//! plus a goto-tolerant structurer that turns the graph into pseudo-Lua.
use crate::chunk::{Chunk, Constant, Function, Layout};
use crate::op::{Ins, MAXSTACK, Op, decode};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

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
    /// Pseudo-Lua for the whole function.
    pub fn source(&self) -> String {
        let body = self.graph.source();
        if self.depth == 0 {
            return body;
        }
        let mut out = format!("function {}({})\n", self.name, self.params.join(", "));
        for line in body.lines() {
            out.push_str("    ");
            out.push_str(line);
            out.push('\n');
        }
        out.push_str("end\n");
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

/// Decompile every function in `chunk`, depth first, main chunk first.
pub fn all(chunk: &Chunk) -> Vec<FunctionView> {
    let mut out = Vec::new();
    walk(&chunk.main, chunk.layout, "main chunk".into(), 0, &mut out);
    out
}

fn walk(f: &Function, layout: Layout, name: String, depth: usize, out: &mut Vec<FunctionView>) {
    let ctx = Ctx::new(f, layout);
    let (graph, names) = ctx.graph();
    let attacks = graph
        .blocks
        .iter()
        .flat_map(|b| b.stmts.iter().flat_map(|s| s.attacks.iter().cloned()))
        .fold(Vec::new(), |mut acc, a| {
            if !acc.contains(&a) {
                acc.push(a);
            }
            acc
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
        walk(child, layout, name, depth + 1, out);
    }
}

fn params(f: &Function) -> Vec<String> {
    let mut names: Vec<String> = f
        .locals
        .iter()
        .filter(|l| l.start == 0)
        .take(f.params as usize)
        .map(|l| l.name.clone())
        .collect();
    while names.len() < f.params as usize {
        names.push(format!("arg{}", names.len()));
    }
    if f.vararg {
        names.push("...".into());
    }
    names
}

struct Ctx<'a> {
    f: &'a Function,
    ins: Vec<Ins>,
    /// `arg0..` for parameters when debug names were stripped (DS3, ER).
    stripped: Vec<String>,
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !matches!(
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

fn number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn constant(c: &Constant) -> String {
    match c {
        Constant::Nil => "nil".into(),
        Constant::Bool(b) => b.to_string(),
        Constant::Number(n) => number(*n),
        Constant::String(s) => format!("{s:?}"),
    }
}

fn paren((text, prec): (String, u8), min: u8) -> String {
    if prec < min {
        format!("({text})")
    } else {
        text
    }
}

impl<'a> Ctx<'a> {
    fn new(f: &'a Function, layout: Layout) -> Self {
        let stripped = if f.locals.is_empty() {
            (0..f.params as usize).map(|i| format!("arg{i}")).collect()
        } else {
            Vec::new()
        };
        Self {
            f,
            ins: f.code.iter().map(|w| decode(*w, &layout)).collect(),
            stripped,
        }
    }

    fn local_at(&self, reg: usize, pc: usize) -> Option<&str> {
        if self.f.locals.is_empty() {
            return self.stripped.get(reg).map(String::as_str);
        }
        let mut index = 0;
        for local in &self.f.locals {
            if local.start <= pc && pc < local.end {
                if index == reg {
                    return Some(&local.name);
                }
                index += 1;
            }
        }
        None
    }

    fn declared_at(&self, reg: usize, pc: usize) -> bool {
        if self.f.locals.is_empty() {
            return false;
        }
        let mut index = 0;
        for local in &self.f.locals {
            if local.start <= pc && pc < local.end {
                if index == reg {
                    return local.start == pc;
                }
                index += 1;
            }
        }
        false
    }

    fn string_const(&self, x: usize) -> Option<&'a str> {
        match self.f.constants.get(x.checked_sub(MAXSTACK)?)? {
            Constant::String(s) => Some(s),
            _ => None,
        }
    }

    /// Instructions consumed by a CLOSURE for its upvalues.
    fn closure_tail(&self, ins: &Ins) -> usize {
        self.f
            .functions
            .get(ins.bx)
            .map_or(0, |f| f.upvalue_count as usize)
    }

    /// Successors of the block-ending instruction at `pc`, or `None` if the
    /// instruction does not end a block. Returns (successors, block end).
    fn flow(&self, pc: usize) -> Option<(Vec<usize>, usize)> {
        let ins = self.ins[pc];
        let jump = |from: usize, sbx: i64| (from as i64 + 1 + sbx).max(0) as usize;
        match ins.op {
            Op::Jmp => Some((vec![jump(pc, ins.sbx)], pc + 1)),
            Op::Eq | Op::Lt | Op::Le | Op::Test => {
                let next = self.ins.get(pc + 1)?;
                if next.op == Op::Jmp {
                    Some((vec![pc + 2, jump(pc + 1, next.sbx)], pc + 2))
                } else {
                    Some((vec![pc + 1, pc + 2], pc + 1))
                }
            }
            Op::LoadBool if ins.c != 0 => Some((vec![pc + 2], pc + 1)),
            Op::ForLoop => Some((vec![jump(pc, ins.sbx), pc + 1], pc + 1)),
            Op::TForLoop => Some((vec![pc + 1, pc + 2], pc + 1)),
            Op::TForPrep => Some((vec![jump(pc, ins.sbx)], pc + 1)),
            Op::Return | Op::TailCall => Some((vec![], pc + 1)),
            _ => None,
        }
    }

    /// Whether register `reg` is read after `pc` before anything writes it
    /// (a linear scan: good enough to keep values conditions consume).
    fn read_later(&self, reg: usize, pc: usize) -> bool {
        let rk = |x: usize| x < MAXSTACK && x == reg;
        for ins in self.ins.iter().skip(pc + 1) {
            let (a, b, c) = (ins.a, ins.b, ins.c);
            let (reads, writes) = match ins.op {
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

    fn graph(&self) -> (Graph, HashMap<usize, String>) {
        let n = self.ins.len();
        let mut leaders = BTreeSet::from([0usize]);
        let mut pc = 0;
        while pc < n {
            if self.ins[pc].op == Op::Closure {
                pc += 1 + self.closure_tail(&self.ins[pc]);
                continue;
            }
            if let Some((succ, end)) = self.flow(pc) {
                leaders.extend(succ.into_iter().filter(|s| *s < n));
                if end < n {
                    leaders.insert(end);
                }
                pc = end;
            } else {
                pc += 1;
            }
        }
        let starts: Vec<usize> = leaders.into_iter().filter(|l| *l < n).collect();
        let block_of = |pc: usize| starts.partition_point(|s| *s <= pc).saturating_sub(1);
        let mut names = HashMap::new();
        let mut values = HashMap::new();
        let mut blocks = Vec::with_capacity(starts.len());
        for (id, &start) in starts.iter().enumerate() {
            let end = starts.get(id + 1).copied().unwrap_or(n);
            let mut sim = Sim {
                ctx: self,
                regs: BTreeMap::new(),
                stmts: Vec::new(),
                multret: None,
                names: &mut names,
                values: &mut values,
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

struct Sim<'a, 'b> {
    ctx: &'b Ctx<'a>,
    regs: BTreeMap<usize, Slot>,
    stmts: Vec<Stmt>,
    multret: Option<usize>,
    names: &'b mut HashMap<usize, String>,
    /// Locals assigned a number literal, for resolving `AttID`-style args.
    values: &'b mut HashMap<String, f64>,
}

impl Sim<'_, '_> {
    fn emit(&mut self, text: String) {
        let attacks = attacks_of(&text, self.values);
        self.stmts.push(Stmt { text, attacks });
    }

    fn render(&self, val: &Val) -> (String, u8) {
        match val {
            Val::Expr(text, prec) => (text.clone(), *prec),
            Val::Method(obj, name) => (format!("{obj}.{name}"), ATOM),
            Val::Table(fields) => (format!("{{{}}}", fields.join(", ")), ATOM),
            Val::Closure(index) => {
                let name = self.names.get(index).cloned();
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
        if let Some(slot) = self.regs.get_mut(&reg) {
            slot.used = true;
            let val = slot.val.clone();
            return self.render(&val);
        }
        (format!("R{reg}"), ATOM)
    }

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
            match text.parse::<f64>() {
                Ok(value) => {
                    self.values.insert(name.to_owned(), value);
                }
                Err(_) => {
                    self.values.remove(name);
                }
            }
            self.regs.remove(&reg);
            self.emit(if declared {
                format!("local {name} = {text}")
            } else {
                format!("{name} = {text}")
            });
            return;
        }
        self.flush(reg);
        self.regs.insert(
            reg,
            Slot {
                val,
                used: false,
                call,
            },
        );
    }

    /// A call result a condition reads that later code reads again
    /// (`if GetDist() <= 10 then if 3 <= R3`): name it first, so both see
    /// one value.
    fn bind_live(&mut self, reg: usize, pc: usize) {
        if reg >= MAXSTACK || self.ctx.local_at(reg, pc).is_some() {
            return;
        }
        let Some(slot) = self.regs.get(&reg) else {
            return;
        };
        if !slot.call || !self.ctx.read_later(reg, pc) {
            return;
        }
        let text = self.render(&slot.val.clone()).0;
        self.emit(format!("R{reg} = {text}"));
        self.regs.insert(
            reg,
            Slot {
                val: Val::Expr(format!("R{reg}"), ATOM),
                used: true,
                call: false,
            },
        );
    }

    /// An unread call result that is about to be lost still ran.
    fn flush(&mut self, reg: usize) {
        if let Some(slot) = self.regs.remove(&reg)
            && slot.call
            && !slot.used
        {
            let text = self.render(&slot.val).0;
            self.push_call(text);
        }
    }

    fn push_call(&mut self, text: String) {
        self.emit(text);
    }

    fn call_text(&mut self, ins: &Ins, pc: usize) -> String {
        let a = ins.a;
        let last = if ins.b == 0 {
            self.multret.unwrap_or(a)
        } else {
            a + ins.b - 1
        };
        let func = self.regs.get(&a).map(|s| s.val.clone());
        let (callee, first) = match func {
            Some(Val::Method(obj, name)) => (format!("{obj}:{name}"), a + 2),
            _ => (paren(self.read(a, pc), ATOM), a + 1),
        };
        let args: Vec<String> = (first..=last)
            .filter(|r| *r > a)
            .map(|r| self.read(r, pc).0)
            .collect();
        for r in a..=last.max(a + 1) {
            if self.ctx.local_at(r, pc).is_none() {
                self.regs.remove(&r);
            }
        }
        self.multret = None;
        format!("{callee}({})", args.join(", "))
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
            let (a, b, c) = (ins.a, ins.b, ins.c);
            match ins.op {
                Op::Move => {
                    let v = self.read(b, pc);
                    self.write(a, pc, Val::Expr(v.0, v.1), false);
                }
                Op::LoadK => {
                    let text = self
                        .ctx
                        .f
                        .constants
                        .get(ins.bx)
                        .map_or("?".into(), constant);
                    self.write(a, pc, Val::Expr(text, ATOM), false);
                }
                Op::LoadBool => {
                    self.write(a, pc, Val::Expr((b != 0).to_string(), ATOM), false);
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
                        .unwrap_or(format!("U{b}"));
                    self.write(a, pc, Val::Expr(name, ATOM), false);
                }
                Op::GetGlobal => {
                    let name = match self.ctx.f.constants.get(ins.bx) {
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
                    let name = match self.ctx.f.constants.get(ins.bx) {
                        Some(Constant::String(s)) => s.clone(),
                        _ => "?".into(),
                    };
                    if let Some(Slot {
                        val: Val::Closure(i),
                        ..
                    }) = self.regs.get(&a)
                    {
                        self.names.insert(*i, name.clone());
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
                        .unwrap_or(format!("U{b}"));
                    let v = self.read(a, pc).0;
                    self.emit(format!("{name} = {v}"));
                }
                Op::SetTable => {
                    let key_text = match self.ctx.string_const(b) {
                        Some(k) if is_ident(k) => k.to_owned(),
                        _ => format!("[{}]", self.rk(b, pc).0),
                    };
                    let value = if c < MAXSTACK {
                        self.regs.get(&c).map(|s| s.val.clone())
                    } else {
                        None
                    };
                    let v = self.rk(c, pc).0;
                    let pending = self.ctx.local_at(a, pc).is_none()
                        && matches!(
                            self.regs.get(&a),
                            Some(Slot {
                                val: Val::Table(_),
                                ..
                            })
                        );
                    if pending {
                        if let Some(Slot {
                            val: Val::Table(fields),
                            ..
                        }) = self.regs.get_mut(&a)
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
                        if let Some(Val::Closure(i)) = value {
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
                    self.regs.insert(
                        a + 1,
                        Slot {
                            val: Val::Expr(obj.clone(), ATOM),
                            used: true,
                            call: false,
                        },
                    );
                    self.regs.insert(
                        a,
                        Slot {
                            val: Val::Method(obj, name),
                            used: true,
                            call: false,
                        },
                    );
                }
                Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow => {
                    let (sym, prec) = match ins.op {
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
                    let text = if ins.op == Op::Unm {
                        format!("-{v}")
                    } else {
                        format!("not {v}")
                    };
                    self.write(a, pc, Val::Expr(text, UNARY), false);
                }
                Op::Concat => {
                    let parts: Vec<String> = (b..=c)
                        .map(|r| paren(self.read(r, pc), CONCAT + 1))
                        .collect();
                    self.write(a, pc, Val::Expr(parts.join(" .. "), CONCAT), false);
                }
                Op::Jmp => {
                    let target = (pc as i64 + 1 + ins.sbx).max(0) as usize;
                    return self.finish(Exit::Goto(block_of(target.min(n.saturating_sub(1)))));
                }
                Op::Eq | Op::Lt | Op::Le => {
                    self.bind_live(b, pc);
                    self.bind_live(c, pc);
                    let l = paren(self.rk(b, pc), CMP + 1);
                    let r = paren(self.rk(c, pc), CMP + 1);
                    let sym = match (ins.op, a != 0) {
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
                            let names: Vec<String> = (a..a + c - 1)
                                .map(|r| {
                                    self.ctx
                                        .local_at(r, pc + 1)
                                        .map_or(format!("R{r}"), str::to_owned)
                                })
                                .collect();
                            let local = self.ctx.declared_at(a, pc + 1);
                            self.emit(format!(
                                "{}{} = {text}",
                                if local { "local " } else { "" },
                                names.join(", ")
                            ));
                        }
                    }
                }
                Op::TailCall => {
                    let text = self.call_text(&ins, pc);
                    self.emit(format!("return {text}"));
                    return self.finish(Exit::Return);
                }
                Op::Return => {
                    let last = if b == 0 {
                        self.multret.unwrap_or(a)
                    } else {
                        a + b - 1
                    };
                    let values: Vec<String> = (a..last.max(a))
                        .chain(if b == 0 { Some(last) } else { None })
                        .filter(|r| b != 1 && *r >= a)
                        .map(|r| self.read(r, pc).0)
                        .collect();
                    let values = if b == 1 { Vec::new() } else { values };
                    self.emit(if values.is_empty() {
                        "return".into()
                    } else {
                        format!("return {}", values.join(", "))
                    });
                    return self.finish(Exit::Return);
                }
                Op::ForLoop => {
                    let var = self.read(a, pc).0;
                    let limit = self.read(a + 1, pc).0;
                    let step = self.read(a + 2, pc).0;
                    let body = (pc as i64 + 1 + ins.sbx).max(0) as usize;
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
                    let vars: Vec<String> = (a + 2..a + 2 + c.max(1))
                        .map(|r| self.read(r, pc).0)
                        .collect();
                    let iter = self.read(a, pc).0;
                    let cond = format!("for {} in {iter}", vars.join(", "));
                    return self.finish(Exit::Branch {
                        cond,
                        yes: block_of(pc + 1),
                        no: block_of((pc + 2).min(n - 1)),
                    });
                }
                Op::TForPrep => {
                    let target = (pc as i64 + 1 + ins.sbx).max(0) as usize;
                    return self.finish(Exit::Goto(block_of(target.min(n - 1))));
                }
                Op::SetList | Op::SetListO => {
                    let last = if ins.op == Op::SetListO {
                        self.multret.unwrap_or(a)
                    } else {
                        a + (ins.bx % 32) + 1
                    };
                    let items: Vec<String> = (a + 1..=last).map(|r| self.read(r, pc).0).collect();
                    for r in a + 1..=last {
                        self.regs.remove(&r);
                    }
                    if let Some(Slot {
                        val: Val::Table(fields),
                        ..
                    }) = self.regs.get_mut(&a)
                    {
                        fields.extend(items);
                    }
                }
                Op::Close => {}
                Op::Closure => {
                    self.write(a, pc, Val::Closure(ins.bx), false);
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
        let (succ, _) = self.ctx.flow(pc).unwrap_or((vec![pc + 1, pc + 2], pc + 1));
        let clamp = |p: usize| block_of(p.min(n.saturating_sub(1)));
        self.finish(Exit::Branch {
            cond,
            yes: clamp(succ[0]),
            no: clamp(succ[1]),
        })
    }

    /// End the block. Unread values left in registers are locals the debug
    /// info did not name (or and/or results); show them as `Rn = value` so
    /// later blocks reading `Rn` make sense.
    fn finish(&mut self, exit: Exit) -> Exit {
        let pending: Vec<usize> = self
            .regs
            .iter()
            .filter(|(_, s)| !s.used)
            .map(|(r, _)| *r)
            .collect();
        for reg in pending {
            if let Some(slot) = self.regs.remove(&reg) {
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
fn attacks_of(text: &str, values: &HashMap<String, f64>) -> Vec<Attack> {
    let mut out = Vec::new();
    let resolve = |arg: &str| -> Option<u32> {
        let arg = arg.trim();
        let value = arg
            .parse::<f64>()
            .ok()
            .or_else(|| values.get(arg).copied())?;
        (value.fract() == 0.0 && (0.0..1e9).contains(&value)).then_some(value as u32)
    };
    let mut rest = text;
    while let Some(open) = rest.find(['(', '{']) {
        let callee = rest[..open]
            .rsplit([' ', '=', '(', ',', '{'])
            .next()
            .unwrap_or("");
        let name = callee.rsplit([':', '.']).next().unwrap_or("").to_owned();
        let close = matching(&rest[open..]).map_or(rest.len(), |c| open + c);
        let inner = &rest[open + 1..close.min(rest.len())];
        let args = split_args(inner);
        let sub_goal = matches!(
            name.as_str(),
            "AddSubGoal" | "AddSubGoal_Front" | "AddFinallySubGoal" | "AddTopGoal"
        );
        if sub_goal {
            if let (Some(goal), Some(anim)) = (args.first(), args.get(2).and_then(|a| resolve(a)))
                && anim >= 100
            {
                out.push(Attack {
                    animation: anim,
                    goal: goal.trim().to_owned(),
                });
            }
        } else if rest.as_bytes()[open] == b'{'
            || name.contains("Attack")
            || name.starts_with("Att") && !name.starts_with("Attr")
        {
            for arg in &args {
                if let Some(anim) = resolve(arg).filter(|a| (3000..10_000).contains(a)) {
                    let goal = if name.is_empty() {
                        "act table".to_owned()
                    } else {
                        name.clone()
                    };
                    out.push(Attack {
                        animation: anim,
                        goal,
                    });
                }
            }
        }
        rest = &rest[open + 1..];
    }
    out.dedup();
    out
}

/// Index of the bracket closing the one at `s[0]`.
fn matching(s: &str) -> Option<usize> {
    let mut depth = 0;
    let mut quoted = false;
    for (i, ch) in s.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            '(' | '{' | '[' if !quoted => depth += 1,
            ')' | '}' | ']' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn split_args(s: &str) -> Vec<&str> {
    let (mut depth, mut start, mut out) = (0i32, 0usize, Vec::new());
    let mut quoted = false;
    for (i, ch) in s.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            '(' | '{' | '[' if !quoted => depth += 1,
            ')' | '}' | ']' if !quoted => depth -= 1,
            ',' if depth == 0 && !quoted => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if !s[start..].trim().is_empty() {
        out.push(&s[start..]);
    }
    out
}

impl Graph {
    pub fn successors(&self, id: usize) -> Vec<(usize, &'static str)> {
        match &self.blocks[id].exit {
            Exit::Return => vec![],
            Exit::Goto(t) => vec![(*t, "")],
            Exit::Branch { yes, no, .. } => vec![(*yes, "yes"), (*no, "no")],
        }
    }

    pub fn is_back(&self, from: usize, to: usize) -> bool {
        self.blocks[to].start <= self.blocks[from].start
    }

    pub fn edges(&self) -> Vec<Edge> {
        (0..self.blocks.len())
            .flat_map(|from| {
                self.successors(from)
                    .into_iter()
                    .map(move |(to, label)| (from, to, label))
            })
            .map(|(from, to, label)| Edge {
                from,
                to,
                label,
                back: self.is_back(from, to),
            })
            .collect()
    }

    /// Blocks reachable from the entry (the compiler leaves an implicit
    /// `return` after explicit ones that nothing jumps to).
    pub fn reachable(&self) -> Vec<bool> {
        let mut seen = vec![false; self.blocks.len()];
        let mut stack = vec![0];
        while let Some(id) = stack.pop() {
            if id >= seen.len() || seen[id] {
                continue;
            }
            seen[id] = true;
            stack.extend(self.successors(id).into_iter().map(|(t, _)| t));
        }
        seen
    }

    /// (column, row) for each block: rows are the longest forward path from
    /// the entry, columns order blocks within a row by bytecode position.
    /// Unreachable blocks share row 0 after the reachable ones.
    pub fn layout(&self) -> Vec<(usize, usize)> {
        let n = self.blocks.len();
        let reachable = self.reachable();
        let mut row = vec![0usize; n];
        for id in (0..n).filter(|id| reachable[*id]) {
            for (to, _) in self.successors(id) {
                if !self.is_back(id, to) {
                    row[to] = row[to].max(row[id] + 1);
                }
            }
        }
        let mut col = vec![0usize; n];
        let mut used: HashMap<usize, usize> = HashMap::new();
        for id in (0..n)
            .filter(|id| reachable[*id])
            .chain((0..n).filter(|id| !reachable[*id]))
        {
            let c = used.entry(row[id]).or_default();
            col[id] = *c;
            *c += 1;
        }
        col.into_iter().zip(row).collect()
    }

    /// Immediate post-dominator over forward edges (`None` = function exit).
    fn ipdom(&self) -> Vec<Option<usize>> {
        let n = self.blocks.len();
        // Forward edges always go to later blocks, so one reverse pass works.
        let mut pdom: Vec<Option<BTreeSet<usize>>> = vec![None; n];
        for id in (0..n).rev() {
            let succ: Vec<usize> = self
                .successors(id)
                .into_iter()
                .map(|(t, _)| t)
                .filter(|t| !self.is_back(id, *t))
                .collect();
            let mut set: Option<BTreeSet<usize>> = None;
            for s in succ {
                let other = pdom[s].clone().unwrap_or_default();
                set = Some(match set {
                    None => other,
                    Some(current) => current.intersection(&other).copied().collect(),
                });
            }
            let mut set = set.unwrap_or_default();
            set.insert(id);
            pdom[id] = Some(set);
        }
        pdom.into_iter()
            .enumerate()
            .map(|(id, set)| set.and_then(|s| s.into_iter().find(|b| *b != id && *b > id)))
            .collect()
    }

    /// Readable pseudo-Lua. Structured `if`/`else` where the graph allows,
    /// labels and `goto` for loops and anything irreducible.
    pub fn source(&self) -> String {
        let ipdom = self.ipdom();
        let mut preds = vec![0usize; self.blocks.len()];
        for edge in self.edges() {
            preds[edge.to] += 1;
        }
        let mut out: Vec<(usize, String)> = Vec::new();
        let mut emitted = vec![false; self.blocks.len()];
        let mut labels = BTreeSet::new();
        let mut starts = HashMap::new();
        self.emit(
            0,
            None,
            0,
            &ipdom,
            &preds,
            &mut out,
            &mut emitted,
            &mut labels,
            &mut starts,
        );
        // Anything unreachable from the structure walk (rare) goes last.
        for id in 0..self.blocks.len() {
            let block = &self.blocks[id];
            if !emitted[id] && !(block.stmts.is_empty() && matches!(block.exit, Exit::Return)) {
                labels.insert(id);
                self.emit(
                    id,
                    None,
                    0,
                    &ipdom,
                    &preds,
                    &mut out,
                    &mut emitted,
                    &mut labels,
                    &mut starts,
                );
            }
        }
        let mut inserts: Vec<(usize, usize, usize)> = labels
            .iter()
            .filter_map(|l| starts.get(l).map(|&(at, depth)| (at, depth, *l)))
            .collect();
        inserts.sort_by_key(|i| std::cmp::Reverse(i.0));
        for (at, depth, label) in inserts {
            out.insert(at, (depth, format!("::L{label}::")));
        }
        let mut text = String::new();
        for (depth, line) in out {
            text.push_str(&"    ".repeat(depth));
            text.push_str(&line);
            text.push('\n');
        }
        text
    }

    #[allow(clippy::too_many_arguments)]
    fn emit(
        &self,
        first: usize,
        stop: Option<usize>,
        depth: usize,
        ipdom: &[Option<usize>],
        preds: &[usize],
        out: &mut Vec<(usize, String)>,
        emitted: &mut [bool],
        labels: &mut BTreeSet<usize>,
        starts: &mut HashMap<usize, (usize, usize)>,
    ) {
        let mut current = Some(first);
        while let Some(id) = current {
            if Some(id) == stop {
                return;
            }
            if emitted[id] {
                labels.insert(id);
                out.push((depth, format!("goto L{id}")));
                return;
            }
            emitted[id] = true;
            starts.insert(id, (out.len(), depth));
            let block = &self.blocks[id];
            for stmt in &block.stmts {
                out.push((depth, stmt.text.clone()));
            }
            match &block.exit {
                Exit::Return => return,
                Exit::Goto(t) => {
                    if self.is_back(id, *t) {
                        labels.insert(*t);
                        out.push((depth, format!("goto L{t}")));
                        return;
                    }
                    current = Some(*t);
                }
                Exit::Branch { cond, yes, no } => {
                    let (yes, no) = (*yes, *no);
                    if self.is_back(id, yes) || self.is_back(id, no) {
                        // Loop footer (for/repeat): jump back while it holds.
                        let (back, cont, cond) = if self.is_back(id, yes) {
                            (yes, no, cond.clone())
                        } else {
                            (no, yes, format!("not ({cond})"))
                        };
                        labels.insert(back);
                        out.push((depth, format!("if {cond} then goto L{back} end")));
                        current = Some(cont);
                        continue;
                    }
                    let join = ipdom[id];
                    if Some(yes) == join {
                        out.push((depth, format!("if not ({cond}) then")));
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
                        out.push((depth, format!("if {cond} then")));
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
                                    && !emitted[no]
                                    && ipdom[no] == join
                                    && Some(*yes) != join
                                    && !self.is_back(no, *yes)
                                    && !self.is_back(no, *other) =>
                                {
                                    emitted[no] = true;
                                    starts.insert(no, (out.len(), depth));
                                    out.push((depth, format!("elseif {cond} then")));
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
                                    out.push((depth, "else".into()));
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
                    out.push((depth, "end".into()));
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
        let none = HashMap::new();
        let a = attacks_of(
            "goal:AddSubGoal(GOAL_COMMON_Attack, 10, 3000, TARGET_ENE_0, DIST_Middle, 0)",
            &none,
        );
        assert_eq!(
            a,
            vec![Attack {
                animation: 3000,
                goal: "GOAL_COMMON_Attack".into()
            }]
        );
        assert!(attacks_of("goal:AddSubGoal(GOAL_COMMON_ApproachTarget, 5, TARGET_ENE_0, 2, TARGET_SELF, false, -1)", &none).is_empty());
        let values = HashMap::from([("AttID".to_owned(), 3005.0)]);
        let b = attacks_of(
            "Approach_and_Attack_Act(ai, goal, AppDist, DashDist, Odds_Guard, AttID, AttDist)",
            &values,
        );
        assert_eq!(b[0].animation, 3005);
        let c = attacks_of(
            "defFuncParamTbl[3] = {Att3002_Dist_max, 0, 3002, DIST_Middle}",
            &none,
        );
        assert_eq!(c[0].animation, 3002);
    }
}
