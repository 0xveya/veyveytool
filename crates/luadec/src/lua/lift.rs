//! From code to a syntax tree.
//!
//! The compiler keeps variables in the lowest registers and builds
//! expressions in the ones above, always using up the last ones first. So a
//! value that is not used up like that, or that is read again later, was a
//! variable, and everything below it too. A `Sim` follows the code with one
//! slot per register that holds the expression so far.
use super::live::Live;
use super::names;
use super::{
    Binary, Block, Call, Expr, Field, Function, Local, Name, Script, Stat, StatKind, Unary,
};
use crate::chunk::{self, Chunk, Constant, Layout};
use crate::op::{Decoder, Ins, MAXSTACK, Op};
use anyhow::{Result, ensure};
use std::ops::Range;
use std::sync::Arc;

mod branch;
mod chain;

/// As deep as expressions and blocks may nest. Lua's own compiler stops at
/// 200; ladders of `elseif` count as nested here until they are flat.
const MAX_DEPTH: usize = 600;

/// How often a function is read again with what was found out about it.
const MAX_ROUNDS: usize = 100;

const MAX_SKIPPED: usize = 64;

pub(super) fn jump(ins: &Ins, pc: usize) -> usize {
    (pc as i64 + 1 + ins.sbx).max(0) as usize
}

pub(super) fn is_test(op: Op) -> bool {
    matches!(op, Op::Eq | Op::Lt | Op::Le | Op::Test)
}

/// A function's instructions. What tells a closure where its upvalues come
/// from is kept apart.
pub(crate) struct Code<'f> {
    pub function: &'f chunk::Function,
    pub ins: Vec<Ins>,
    /// Per closure: whether each upvalue is a register here, and which.
    captures: Vec<(usize, Vec<(bool, usize)>)>,
    /// Whether anything jumps back.
    pub loops: bool,
    /// How many constants an instruction can name itself. Any other is put in
    /// a register first.
    near: usize,
    /// Jumps that no test leads to and whose next instruction nothing gets to.
    dead: Vec<usize>,
    /// Comparisons with a constant that was written first, such as `5 < x`.
    first: Vec<usize>,
    /// Per `while`, sorted: where its condition is, and the jump there that
    /// it begins with.
    whiles: Vec<(usize, usize)>,
}

impl<'f> Code<'f> {
    pub fn new(function: &'f chunk::Function, layout: &Layout, decoder: &Decoder) -> Self {
        let mut ins: Vec<Ins> = function.code.iter().map(|w| decoder.decode(*w)).collect();
        let mut captures = Vec::new();
        let mut pc = 0;
        while pc < ins.len() {
            let count = match ins[pc] {
                Ins {
                    op: Op::Closure,
                    bx,
                    ..
                } => function
                    .functions
                    .get(bx)
                    .map_or(0, |child| usize::from(child.upvalue_count)),
                _ => 0,
            };
            if count > 0 {
                let end = (pc + 1 + count).min(ins.len());
                let mut from = Vec::with_capacity(count);
                for tail in &mut ins[pc + 1..end] {
                    from.push((tail.op == Op::Move, tail.b));
                    tail.op = Op::Close;
                }
                captures.push((pc, from));
                pc = end;
            } else {
                pc += 1;
            }
        }
        let loops = (ins.iter().enumerate())
            .any(|(pc, ins)| matches!(ins.op, Op::Jmp) && jump(ins, pc) <= pc);
        let first = constants_first(&ins, function.constants.len());
        Self {
            function,
            captures,
            loops,
            near: (1usize << layout.c).saturating_sub(MAXSTACK),
            dead: dead_jumps(&ins),
            whiles: if loops { whiles(&ins) } else { Vec::new() },
            ins,
            first,
        }
    }

    pub fn captures(&self, pc: usize) -> &[(bool, usize)] {
        match self.captures.binary_search_by_key(&pc, |(at, _)| *at) {
            Ok(at) => &self.captures[at].1,
            Err(_) => &[],
        }
    }
}

fn whiles(ins: &[Ins]) -> Vec<(usize, usize)> {
    let jumps = |at: usize| ins.get(at).filter(|ins| ins.op == Op::Jmp);
    let starts = (0..ins.len()).filter_map(|last| {
        // From behind the condition back to the block, which follows a jump.
        let first = jump(jumps(last)?, last).checked_sub(1)?;
        let test = jump(jumps(first)?, first);
        (first < test && test <= last).then_some((test, first))
    });
    let mut found: Vec<_> = starts.collect();
    found.sort_unstable();
    found
}

fn dead_jumps(ins: &[Ins]) -> Vec<usize> {
    let mut targets = vec![false; ins.len() + 1];
    for (pc, ins) in ins.iter().enumerate() {
        if matches!(ins.op, Op::Jmp | Op::ForLoop | Op::TForPrep)
            && let Some(target) = targets.get_mut(jump(ins, pc))
        {
            *target = true;
        }
    }
    let is_dead = |pc: &usize| {
        let tested = pc
            .checked_sub(1)
            .is_some_and(|before| is_test(ins[before].op));
        ins[*pc].op == Op::Jmp && !tested && !targets[pc + 1]
    };
    (0..ins.len()).filter(is_dead).collect()
}

/// Whether `ins` puts something in `reg`.
fn fills(ins: &Ins, reg: usize) -> bool {
    match ins.op {
        Op::LoadNil => (ins.a..=ins.b).contains(&reg),
        Op::SelfOp => (ins.a..=ins.a + 1).contains(&reg),
        Op::Call => ins.c > 0 && (ins.a..ins.a + ins.c - 1).contains(&reg),
        Op::Move
        | Op::LoadK
        | Op::LoadBool
        | Op::GetUpval
        | Op::GetGlobal
        | Op::GetTable
        | Op::NewTable
        | Op::Add
        | Op::Sub
        | Op::Mul
        | Op::Div
        | Op::Pow
        | Op::Unm
        | Op::Not
        | Op::Concat
        | Op::Closure => ins.a == reg,
        _ => false,
    }
}

/// The comparisons in `ins` whose constant stood on the left. Both `5 < x` and
/// `x > 5` compile to the same instruction. But constants are numbered as they
/// are read, so one that came before what it is compared with has a smaller
/// number than those there, although it is only used after them.
fn constants_first(ins: &[Ins], count: usize) -> Vec<usize> {
    let mut found = Vec::new();
    let mut used = vec![false; count];
    // Below `next` all are used. Those skipped wait for their comparison.
    let mut next = 0;
    let mut skipped: Vec<usize> = Vec::new();
    for (pc, ins) in ins.iter().enumerate() {
        let operands = match ins.op {
            Op::LoadK | Op::GetGlobal | Op::SetGlobal => [Some(ins.bx), None],
            Op::GetTable | Op::SelfOp => [ins.c.checked_sub(MAXSTACK), None],
            Op::SetTable
            | Op::Add
            | Op::Sub
            | Op::Mul
            | Op::Div
            | Op::Pow
            | Op::Eq
            | Op::Lt
            | Op::Le => [ins.b.checked_sub(MAXSTACK), ins.c.checked_sub(MAXSTACK)],
            _ => continue,
        };
        if matches!(ins.op, Op::Lt | Op::Le)
            && let [Some(constant), None] | [None, Some(constant)] = operands
            && let Some(at) = skipped.iter().position(|skipped| *skipped == constant)
        {
            skipped.swap_remove(at);
            found.push(pc);
        }
        for constant in operands.into_iter().flatten().filter(|at| *at < count) {
            if !used[constant] {
                // Only a few can be waiting in code from a compiler.
                skipped.extend((next..constant).filter(|at| !used[*at]).take(MAX_SKIPPED));
                skipped.truncate(MAX_SKIPPED);
                next = next.max(constant + 1);
                used[constant] = true;
            }
        }
    }
    found
}

pub(super) fn script(chunk: &Chunk) -> Script {
    let decoder = Decoder::new(&chunk.layout);
    let mut functions = Vec::new();
    let root = Pending {
        name: "main chunk".into(),
        depth: 0,
        upvalues: Vec::new(),
    };
    function(&chunk.main, &chunk.layout, &decoder, root, &mut functions);
    Script { functions }
}

/// What the function around one knows about it.
struct Pending {
    name: String,
    depth: usize,
    upvalues: Vec<Name>,
}

fn constant(constant: &Constant) -> Expr {
    match constant {
        Constant::Nil => Expr::Nil,
        Constant::Bool(value) => Expr::Bool(*value),
        Constant::Number(value) => Expr::Number(*value),
        Constant::String(text) => Expr::String(Arc::from(text.as_str())),
    }
}

/// How many variables the debug info has at each instruction; empty without
/// any.
fn active(f: &chunk::Function) -> Vec<usize> {
    if f.locals.is_empty() {
        return Vec::new();
    }
    let mut change = vec![0isize; f.code.len() + 1];
    for local in &f.locals {
        let end = local.end.min(f.code.len());
        if local.start < end {
            change[local.start] += 1;
            change[end] -= 1;
        }
    }
    let mut count = 0;
    let counts = change.into_iter().map(|change| {
        count += change;
        count as usize
    });
    counts.collect()
}

fn function(
    f: &chunk::Function,
    layout: &Layout,
    decoder: &Decoder,
    pending: Pending,
    out: &mut Vec<Function>,
) {
    let index = out.len();
    // The functions inside follow this one, each with those inside itself.
    let mut children = Vec::with_capacity(f.functions.len());
    let mut next = index + 1;
    for child in &f.functions {
        children.push(next);
        next += count(child);
    }
    let code = Code::new(f, layout, decoder);
    let live = Live::new(&code);
    let Pending {
        name,
        depth,
        upvalues,
    } = pending;
    let constants: Vec<Expr> = f.constants.iter().map(constant).collect();
    let active = active(f);
    let texts = constants.iter().filter_map(|constant| match constant {
        Expr::String(text) => Some(text),
        _ => None,
    });
    let numbered = |name: &&Name| {
        (name.strip_prefix('v')).is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    };
    let taken: Vec<Name> = texts.chain(&upvalues).filter(numbered).cloned().collect();
    let mut hints = Hints::default();
    let mut rounds = 0;
    let (body, locals, mut inner) = loop {
        let known = Known {
            code: &code,
            live: &live,
            children: &children,
            constants: &constants,
            active: &active,
            taken: &taken,
            upvalues: &upvalues,
            hints: &hints,
        };
        let mut sim = Sim::new(known, &name);
        let body = sim.function_body();
        let (found, locals, inner) = (sim.found, sim.locals, sim.inner);
        rounds += 1;
        if rounds == MAX_ROUNDS || !hints.add(found) {
            break (body, locals, inner);
        }
    };
    // The others can still be read.
    let body = body.unwrap_or_else(|why| {
        let kind = StatKind::Unread(why.to_string().into());
        vec![Stat {
            code: 0..f.code.len(),
            kind,
        }]
    });
    out.push(Function {
        name,
        line: f.line,
        depth,
        params: usize::from(f.params),
        vararg: f.vararg,
        locals,
        upvalues,
        body,
    });
    for (at, child) in f.functions.iter().enumerate() {
        let known = inner[at].take();
        let (name, upvalues) = known.unwrap_or_default();
        let pending = Pending {
            name: name.unwrap_or_else(|| format!("function@{}", child.line)),
            depth: depth + 1,
            upvalues,
        };
        function(child, layout, decoder, pending, out);
    }
}

fn count(f: &chunk::Function) -> usize {
    1 + f.functions.iter().map(count).sum::<usize>()
}

/// What a register holds.
#[derive(Clone, Debug)]
enum Slot {
    Empty,
    /// A variable, as an index into the function's locals.
    Local(usize),
    /// A step of an expression, and how deep it nests.
    Value(Expr, usize),
    /// A method and, in the next register, the object it is called on.
    Method(Box<(Expr, Name)>, usize),
    Object,
    /// A call with this many results, the others in the next registers.
    Results(Expr, usize),
    Result,
    /// A table being written, and how many more keyed fields it may have.
    Table(Vec<Field>, usize, usize),
    /// A value that already is in the table below it.
    Listed,
}

/// What only shows later than it is needed, as sorted instructions. A function
/// is read again when there is more of it.
#[derive(Default)]
struct Hints {
    /// These fill a variable although it is only read once.
    variables: Vec<usize>,
    /// These start a table that is written with fields like `[1] = …`, which
    /// looks like changing a finished one.
    tables: Vec<usize>,
}

impl Hints {
    /// Whether there was anything new in `more`.
    fn add(&mut self, more: Self) -> bool {
        let mut grown = false;
        for (have, more) in [
            (&mut self.variables, more.variables),
            (&mut self.tables, more.tables),
        ] {
            let before = have.len();
            have.extend(more);
            have.sort_unstable();
            have.dedup();
            grown |= have.len() > before;
        }
        grown
    }
}

/// The values of what one instruction reads.
type Taken = (Expr, usize);

/// Why code isn't part of an expression after all.
#[derive(Debug)]
enum Stop {
    /// It is, or may be, one or more statements.
    Statement,
    /// Lua's compiler doesn't write this.
    Broken(&'static str),
}

impl From<Stop> for anyhow::Error {
    fn from(stop: Stop) -> Self {
        match stop {
            Stop::Statement => anyhow::anyhow!("a statement inside an expression"),
            Stop::Broken(why) => anyhow::anyhow!(why),
        }
    }
}

type Step<T> = std::result::Result<T, Stop>;

/// What stays the same however often a function is read.
#[derive(Clone, Copy)]
struct Known<'a> {
    code: &'a Code<'a>,
    live: &'a Live,
    /// The script's index of each function inside this one.
    children: &'a [usize],
    constants: &'a [Expr],
    /// See [`active`].
    active: &'a [usize],
    /// What looks like the name of a variable without one, but isn't.
    taken: &'a [Name],
    upvalues: &'a [Name],
    hints: &'a Hints,
}

struct Sim<'a> {
    code: &'a Code<'a>,
    live: &'a Live,
    children: &'a [usize],
    constants: &'a [Expr],
    active: &'a [usize],
    taken: &'a [Name],
    slots: Vec<Slot>,
    /// Registers below this are variables.
    base: usize,
    /// Which instruction last filled each register.
    filled: Vec<usize>,
    hints: &'a Hints,
    found: Hints,
    /// While trying out an expression, where its registers start: nothing
    /// from there on can be a variable.
    trying: Option<usize>,
    locals: Vec<Local>,
    upvalues: &'a [Name],
    /// The next number for a variable without a name.
    unnamed: usize,
    /// Where the code of the next statement starts.
    since: usize,
    /// The statements of the block being read.
    out: Block,
    /// The name and upvalues of each function inside, once known.
    inner: Vec<Option<(Option<String>, Vec<Name>)>>,
    depth: usize,
}

impl<'a> Sim<'a> {
    fn new(known: Known<'a>, name: &str) -> Self {
        let Known {
            code,
            live,
            children,
            constants,
            active,
            taken,
            upvalues,
            hints,
        } = known;
        let f = code.function;
        let mut sim = Self {
            code,
            live,
            children,
            constants,
            active,
            taken,
            slots: Vec::with_capacity(usize::from(f.max_stack) + 2),
            base: 0,
            filled: Vec::new(),
            hints,
            found: Hints::default(),
            trying: None,
            locals: Vec::new(),
            upvalues,
            unnamed: 1,
            since: 0,
            out: Vec::new(),
            inner: vec![None; f.functions.len()],
            depth: 0,
        };
        for index in 0..usize::from(f.params) {
            let (name, known) = match f.locals.get(index) {
                Some(local) if local.start == 0 => (Arc::from(local.name.as_str()), true),
                _ => match names::parameter(name, usize::from(f.params), index) {
                    Some(name) if !upvalues.iter().any(|up| **up == *name) => (name.into(), true),
                    _ => (format!("arg{index}").into(), false),
                },
            };
            sim.slots.push(Slot::Local(sim.locals.len()));
            sim.locals.push(Local { name, known });
        }
        if f.vararg {
            // What `...` is given comes as a table.
            sim.slots.push(Slot::Local(sim.locals.len()));
            sim.locals.push(Local {
                name: "arg".into(),
                known: true,
            });
        }
        sim.base = sim.slots.len();
        sim
    }

    fn at(&self, pc: usize) -> Step<Ins> {
        let ins = self.code.ins.get(pc).copied();
        ins.ok_or(Stop::Broken("the code ends in the middle"))
    }

    fn function_body(&mut self) -> Result<Block> {
        let ins = &self.code.ins;
        // The compiler ends every function with a return of its own.
        let end = match ins.last() {
            Some(last) if last.op == Op::Return && last.b == 1 => ins.len() - 1,
            _ => ins.len(),
        };
        let mut body = self.block(0, end, branch::Around::default())?;
        body.shrink_to_fit();
        Ok(body)
    }

    /// The first register above everything held.
    fn top(&self) -> usize {
        self.slots
            .iter()
            .rposition(|slot| !matches!(slot, Slot::Empty))
            .map_or(self.base, |last| (last + 1).max(self.base))
    }

    fn slot(&mut self, reg: usize) -> &mut Slot {
        if reg >= self.slots.len() {
            self.slots.resize(reg + 1, Slot::Empty);
        }
        &mut self.slots[reg]
    }

    fn cut(&mut self, top: usize) {
        self.slots.truncate(top);
    }

    fn constant(&self, index: usize) -> Expr {
        self.constants.get(index).cloned().unwrap_or(Expr::Nil)
    }

    fn name(&self, index: usize) -> Step<Name> {
        match self.constants.get(index) {
            Some(Expr::String(name)) => Ok(name.clone()),
            _ => Err(Stop::Broken("a name that is no text")),
        }
    }

    /// A new variable for `reg` from `pc` on.
    fn declare(&mut self, reg: usize, pc: usize) -> usize {
        let named = (self.code.function.locals.iter())
            .filter(|local| local.start <= pc && pc < local.end)
            .nth(reg)
            .map(|local| Arc::from(local.name.as_str()));
        let known = named.is_some();
        let name = named.unwrap_or_else(|| {
            loop {
                let name: Name = format!("v{}", self.unnamed).into();
                self.unnamed += 1;
                let taken = self.taken.contains(&name);
                if !taken {
                    return name;
                }
            }
        });
        self.locals.push(Local { name, known });
        self.locals.len() - 1
    }

    /// How many variables the debug info has at `pc`, if there is any.
    fn declared_at(&self, pc: usize) -> Option<usize> {
        (!self.active.is_empty()).then(|| self.active.get(pc).copied().unwrap_or(0))
    }

    /// Every register up to `reg` is a variable from here on.
    fn promote(&mut self, reg: usize, pc: usize) -> Step<()> {
        while self.base <= reg {
            let first = self.base;
            if self.trying.is_some_and(|floor| first >= floor) {
                return Err(Stop::Statement);
            }
            let end = self
                .filled
                .get(first)
                .map_or(pc, |filled| filled.saturating_add(1));
            let end = end.min(pc + 1);
            let (count, values) = match std::mem::replace(self.slot(first), Slot::Empty) {
                Slot::Empty | Slot::Value(Expr::Nil, _) => (1, Vec::new()),
                Slot::Value(Expr::Function(function), _) => {
                    let local = self.declare(first, pc);
                    let name = self.locals[local].name.clone();
                    self.name_function(function, &name);
                    *self.slot(first) = Slot::Local(local);
                    self.base += 1;
                    self.push(StatKind::LocalFunction { local, function }, end);
                    continue;
                }
                Slot::Value(value, _) => (1, vec![value]),
                Slot::Table(fields, ..) => (1, vec![Expr::Table(fields)]),
                Slot::Results(call, count) => (count, vec![call]),
                Slot::Listed => {
                    // The table that holds it wasn't finished yet.
                    let ins = &self.code.ins;
                    let is_table =
                        |at: &usize| ins.get(*at).is_some_and(|ins| ins.op == Op::NewTable);
                    let table = self.filled[..first].iter().rev().copied().find(is_table);
                    self.found.tables.extend(table);
                    return Err(Stop::Broken("a table that changes while it is written"));
                }
                Slot::Method(..) | Slot::Object | Slot::Result | Slot::Local(_) => {
                    return Err(Stop::Broken("half a value in a variable"));
                }
            };
            let mut locals = Vec::with_capacity(count);
            for at in first..first + count {
                let local = self.declare(at, pc);
                *self.slot(at) = Slot::Local(local);
                locals.push(local);
            }
            self.base += count;
            self.push(StatKind::Local { locals, values }, end);
        }
        Ok(())
    }

    /// Everything still held is a variable: the expressions are over.
    fn settle(&mut self, pc: usize) -> Step<()> {
        match self.top() {
            top if top > self.base => self.promote(top - 1, pc),
            _ => Ok(()),
        }
    }

    /// Add a statement whose code goes up to `end`.
    fn push(&mut self, kind: StatKind, end: usize) {
        let code = self.code_up_to(end);
        self.out.push(Stat { code, kind });
    }

    /// The code since the last statement. The next one starts at `end`.
    fn code_up_to(&mut self, end: usize) -> Range<usize> {
        let next = end.max(self.since);
        let start = std::mem::replace(&mut self.since, next);
        start.min(end)..end
    }

    /// Add a statement after what is still held.
    fn statement(&mut self, stat: StatKind, pc: usize) -> Step<()> {
        if self.trying.is_some() {
            return Err(Stop::Statement);
        }
        self.settle(pc)?;
        self.push(stat, pc + 1);
        Ok(())
    }

    /// Whether `reg` holds a step of an expression that ends where it is read.
    fn is_step(&self, reg: usize) -> bool {
        reg >= self.base
    }

    /// Find out which of the registers `reads`, in the order they were
    /// filled, are variables. `into` is where the result goes.
    fn sort_out(&mut self, reads: &[usize], into: Option<usize>, pc: usize) -> Step<()> {
        for (at, &reg) in reads.iter().enumerate() {
            if reg < MAXSTACK
                && self.is_step(reg)
                && (self.is_kept(reg)
                    // The steps of a chain start after it.
                    || self.trying.is_some_and(|floor| reg < floor)
                    || (into != Some(reg) && self.live.after(&self.code.ins, pc, reg))
                    || reads[..at].contains(&reg)
                    || into.is_some_and(|into| into > reg))
            {
                self.promote(reg, pc)?;
            }
        }
        // The last steps are used up first, without leaving one out.
        let mut next = self.top();
        for &reg in reads.iter().rev() {
            if reg >= MAXSTACK || !self.is_step(reg) {
                continue;
            }
            if reg + 1 != next {
                self.promote(reg, pc)?;
                break;
            }
            next = reg;
        }
        Ok(())
    }

    fn is_kept(&self, reg: usize) -> bool {
        let filled = self.filled.get(reg);
        filled.is_some_and(|pc| self.hints.variables.binary_search(pc).is_ok())
    }

    /// Whether `reg` holds a constant that an instruction could name itself:
    /// it only is in a register because that is a variable.
    fn is_near_constant(&self, reg: usize) -> bool {
        let ins = &self.code.ins;
        match self.filled.get(reg).and_then(|pc| ins.get(*pc)) {
            Some(ins) if ins.op == Op::LoadK => ins.bx < self.code.near,
            Some(ins) if ins.op == Op::LoadNil => self.constants.len() < self.code.near,
            _ => false,
        }
    }

    /// Like [`Self::sort_out`] for operands that may be constants.
    fn sort_out_operands(&mut self, reads: &[usize], into: Option<usize>, pc: usize) -> Step<()> {
        for &reg in reads {
            if reg < MAXSTACK && self.is_step(reg) && self.is_near_constant(reg) {
                self.promote(reg, pc)?;
            }
        }
        self.sort_out(reads, into, pc)
    }

    /// The value in `reg` that a call or a list uses up.
    fn use_up(&mut self, reg: usize) -> Step<Taken> {
        if reg < self.base {
            // Only a table that wasn't finished, here or after it, makes it
            // look like a variable.
            let ins = &self.code.ins;
            let filled = self.filled.iter().skip(reg).copied();
            (self.found.tables)
                .extend(filled.filter(|at| ins.get(*at).is_some_and(|ins| ins.op == Op::NewTable)));
            return Err(Stop::Broken("a variable is used up"));
        }
        self.take(reg)
    }

    /// The value in `reg`, which is empty afterwards unless it is a variable.
    fn take(&mut self, reg: usize) -> Step<Taken> {
        if let Some(Slot::Local(local)) = self.slots.get(reg) {
            return Ok((Expr::Local(*local), 1));
        }
        match std::mem::replace(self.slot(reg), Slot::Empty) {
            Slot::Value(value, depth) => Ok((value, depth)),
            Slot::Table(fields, _, depth) => Ok((Expr::Table(fields), depth)),
            Slot::Empty => Err(Stop::Broken("a register that holds nothing is read")),
            _ => Err(Stop::Broken("half a value is read")),
        }
    }

    /// The value of an operand that is a register or a constant.
    fn operand(&mut self, x: usize) -> Step<Taken> {
        match x.checked_sub(MAXSTACK) {
            Some(constant) => Ok((self.constant(constant), 1)),
            None => self.take(x),
        }
    }

    /// Put a value in `reg`: a new step, or something else in a variable.
    fn put(&mut self, reg: usize, value: Expr, depth: usize, pc: usize) -> Step<()> {
        if depth > MAX_DEPTH {
            return Err(Stop::Broken("an expression nested too deep"));
        }
        if self.prepare(reg, pc)? {
            let Slot::Local(local) = self.slots[reg] else {
                return Err(Stop::Broken("a loop's own register changes"));
            };
            let target = Expr::Local(local);
            return self.statement(one(target, value), pc);
        }
        *self.slot(reg) = Slot::Value(value, depth);
        Ok(())
    }

    /// Whether `reg` is a variable, which one filled again is. A new step
    /// goes right above the others.
    fn prepare(&mut self, reg: usize, pc: usize) -> Step<bool> {
        let top = self.top();
        if reg >= self.base && reg < top {
            self.promote(top - 1, pc)?;
        }
        if reg > top {
            // Something is still in between.
            for gap in top..reg {
                let filled = self.filled.get(gap).copied().unwrap_or(usize::MAX);
                if filled != usize::MAX {
                    self.found.variables.push(filled);
                }
            }
            self.promote(reg - 1, pc)?;
        }
        if self.filled.len() <= reg {
            self.filled.resize(reg + 1, usize::MAX);
        }
        self.filled[reg] = pc;
        Ok(reg < self.base)
    }

    /// Run the instruction at `pc`, which neither tests nor jumps. Returns
    /// where the next one is.
    fn step(&mut self, pc: usize) -> Step<usize> {
        let ins = self.at(pc)?;
        let Ins {
            op, a, b, c, bx, ..
        } = ins;
        match op {
            Op::Move => {
                // Steps go straight to where they are needed: only a variable
                // is copied up, and only a call's result comes down.
                self.sort_out(&[b], Some(a), pc)?;
                let (value, depth) = self.take(b)?;
                self.put(a, value, depth, pc)?;
            }
            // A method whose name has too large a number for its instruction.
            Op::LoadK if self.is_method_name(a, pc) => {}
            Op::LoadK => self.put(a, self.constant(bx), 1, pc)?,
            Op::LoadBool => self.put(a, Expr::Bool(b != 0), 1, pc)?,
            Op::LoadNil => {
                for reg in a..=b {
                    self.put(reg, Expr::Nil, 1, pc)?;
                }
            }
            Op::GetUpval => self.put(a, Expr::Upvalue(b), 1, pc)?,
            Op::GetGlobal => {
                let name = self.name(bx)?;
                self.put(a, Expr::Global(name), 1, pc)?;
            }
            Op::GetTable => {
                self.sort_out_operands(&[b, c], Some(a), pc)?;
                let (key, deep) = self.operand(c)?;
                let (object, depth) = self.take(b)?;
                let value = Expr::Index(Box::new((object, key)));
                self.put(a, value, depth.max(deep) + 1, pc)?;
            }
            Op::SetGlobal => {
                self.sort_out(&[a], None, pc)?;
                let target = Expr::Global(self.name(bx)?);
                let (value, _) = self.take(a)?;
                self.assign(target, value, pc)?;
            }
            Op::SetUpval => {
                self.sort_out(&[a], None, pc)?;
                let (value, _) = self.take(a)?;
                self.assign(Expr::Upvalue(b), value, pc)?;
            }
            Op::SetTable => self.set_table(&ins, pc)?,
            Op::NewTable => {
                // `c` holds how many bits the count of fields with a name has.
                let keyed = if self.hints.tables.binary_search(&pc).is_ok() {
                    usize::MAX
                } else {
                    1usize.checked_shl(c as u32).map_or(usize::MAX, |n| n - 1)
                };
                if self.prepare(a, pc)? {
                    self.put(a, Expr::Table(Vec::new()), 1, pc)?;
                } else {
                    *self.slot(a) = Slot::Table(Vec::new(), keyed, 1);
                }
            }
            Op::SelfOp => {
                let name = if c < MAXSTACK {
                    self.name(self.at(pc.saturating_sub(1))?.bx)?
                } else {
                    self.name(c - MAXSTACK)?
                };
                self.sort_out(&[b], Some(a), pc)?;
                let (object, depth) = self.take(b)?;
                if self.prepare(a, pc)? {
                    return Err(Stop::Broken("a method in a variable"));
                }
                *self.slot(a) = Slot::Method(Box::new((object, name)), depth);
                *self.slot(a + 1) = Slot::Object;
            }
            Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow => {
                self.sort_out_operands(&[b, c], Some(a), pc)?;
                let (right, deep) = self.operand(c)?;
                let (left, depth) = self.operand(b)?;
                let op = match op {
                    Op::Add => Binary::Add,
                    Op::Sub => Binary::Subtract,
                    Op::Mul => Binary::Multiply,
                    Op::Div => Binary::Divide,
                    _ => Binary::Power,
                };
                let value = Expr::Binary(op, Box::new((left, right)));
                self.put(a, value, depth.max(deep) + 1, pc)?;
            }
            Op::Unm | Op::Not => {
                self.sort_out(&[b], Some(a), pc)?;
                let (value, depth) = self.take(b)?;
                let op = if op == Op::Unm {
                    Unary::Minus
                } else {
                    Unary::Not
                };
                self.put(a, Expr::Unary(op, Box::new(value)), depth + 1, pc)?;
            }
            Op::Concat => {
                let parts: Vec<usize> = (b..=c).collect();
                self.sort_out(&parts, Some(a), pc)?;
                let (mut value, mut depth) = self.use_up(c)?;
                for reg in (b..c).rev() {
                    let (left, deep) = self.use_up(reg)?;
                    value = Expr::Binary(Binary::Concat, Box::new((left, value)));
                    depth = depth.max(deep) + 1;
                }
                self.put(a, value, depth, pc)?;
            }
            Op::Call => return self.call(&ins, pc),
            Op::SetList => self.set_list(a, a + bx % 32 + 1, false)?,
            Op::SetListO => self.set_list(a, self.top().saturating_sub(1), true)?,
            Op::Close => {}
            Op::Closure => self.closure(a, bx, pc)?,
            _ => return Err(Stop::Statement),
        }
        Ok(pc + 1)
    }

    /// Whether the constant put in `reg` at `pc` is only the name for the
    /// method call that comes next.
    fn is_method_name(&self, reg: usize, pc: usize) -> bool {
        (self.code.ins.get(pc + 1))
            .is_some_and(|next| next.op == Op::SelfOp && next.c == reg && next.a + 2 == reg)
    }

    /// `target = value`, which gives a function its name.
    fn assign(&mut self, target: Expr, value: Expr, pc: usize) -> Step<()> {
        if let Expr::Function(function) = value
            && let Some(name) = path(&target)
        {
            self.name_function(function, &name);
            return self.statement(StatKind::Function { target, function }, pc);
        }
        self.statement(one(target, value), pc)
    }

    fn name_function(&mut self, function: usize, name: &str) {
        if let Ok(at) = self.children.binary_search(&function)
            && let Some((known, _)) = &mut self.inner[at]
        {
            known.get_or_insert_with(|| name.to_owned());
        }
    }

    /// Add a field to a table being written, or change one.
    fn set_table(&mut self, ins: &Ins, pc: usize) -> Step<()> {
        let Ins { a, b, c, .. } = *ins;
        if self.is_step(a) && matches!(self.slots.get(a), Some(Slot::Table(_, 1.., _))) {
            // The table itself stays.
            for reg in [b, c] {
                if reg < MAXSTACK && self.is_step(reg) && reg <= a {
                    return Err(Stop::Broken("a table inside itself"));
                }
            }
            let (value, deep) = self.operand(c)?;
            let (key, deeper) = self.operand(b)?;
            // The fields without a key so far come before this one.
            let mut items = Vec::new();
            let mut deepest = 0;
            for reg in a + 1..self.top() {
                if !matches!(self.slots.get(reg), Some(Slot::Listed)) {
                    let (item, depth) = self.take(reg)?;
                    deepest = deepest.max(depth + 1);
                    items.push(Field::Item(item));
                    *self.slot(reg) = Slot::Listed;
                }
            }
            if let Slot::Table(fields, left, depth) = self.slot(a) {
                fields.extend(items);
                *depth = (*depth).max(deepest);
                fields.push(Field::Keyed(key, value));
                *left -= 1;
                *depth = (*depth).max(deep + 1).max(deeper + 1);
            }
            return Ok(());
        }
        self.sort_out_operands(&[a, b, c], None, pc)?;
        let (value, _) = self.operand(c)?;
        let (key, _) = self.operand(b)?;
        let (object, _) = self.take(a)?;
        self.assign(Expr::Index(Box::new((object, key))), value, pc)
    }

    /// Move the registers after `table` up to `last` into it. The last value
    /// is every result of a call when the list is `open`.
    fn set_list(&mut self, table: usize, last: usize, open: bool) -> Step<()> {
        if table < self.base {
            self.use_up(table)?;
        }
        let mut items = Vec::with_capacity(last.saturating_sub(table));
        let mut deepest = 0;
        for reg in table + 1..=last {
            if matches!(self.slots.get(reg), Some(Slot::Listed)) {
                *self.slot(reg) = Slot::Empty;
                continue;
            }
            let (value, depth) = self.use_up(reg)?;
            deepest = deepest.max(depth);
            items.push(match value {
                Expr::Call(_) if reg == last && !open => Expr::Paren(Box::new(value)),
                value => value,
            });
        }
        let Slot::Table(fields, _, depth) = self.slot(table) else {
            return Err(Stop::Broken("a list without its table"));
        };
        fields.extend(items.into_iter().map(Field::Item));
        *depth = (*depth).max(deepest + 1);
        Ok(())
    }

    fn closure(&mut self, reg: usize, child: usize, pc: usize) -> Step<()> {
        let code = self.code;
        let captures = code.captures(pc);
        let own = captures.iter().any(|(local, from)| *local && *from == reg);
        for (local, from) in captures {
            if *local && self.is_step(*from) && *from != reg {
                self.promote(*from, pc)?;
            }
        }
        let recursive = own && reg >= self.base;
        if recursive {
            // It can only name itself after `local function`.
            if self.trying.is_some() {
                return Err(Stop::Statement);
            }
            self.settle(pc)?;
            if self.base != reg {
                return Err(Stop::Broken("a function in a later register"));
            }
            let local = self.declare(reg, pc + 1 + captures.len());
            *self.slot(reg) = Slot::Local(local);
            self.base += 1;
        }
        let mut upvalues = Vec::with_capacity(captures.len());
        for (local, from) in captures {
            upvalues.push(match (local, self.slots.get(*from)) {
                (true, Some(Slot::Local(local))) => self.locals[*local].name.clone(),
                (true, _) => return Err(Stop::Broken("an upvalue without a variable")),
                (false, _) => (self.upvalues.get(*from).cloned())
                    .ok_or(Stop::Broken("an upvalue nobody passed on"))?,
            });
        }
        let (Some(&function), Some(inner)) = (self.children.get(child), self.inner.get_mut(child))
        else {
            return Err(Stop::Broken("a function that isn't there"));
        };
        if inner.is_none() {
            *inner = Some((None, upvalues));
        }
        if recursive && let Slot::Local(local) = self.slots[reg] {
            let name = self.locals[local].name.clone();
            self.name_function(function, &name);
            self.push(StatKind::LocalFunction { local, function }, pc + 1);
            return Ok(());
        }
        self.put(reg, Expr::Function(function), 1, pc)
    }

    /// The call at `pc` with everything it is given. `b` counts the
    /// arguments plus one; zero takes every result of the last one.
    fn call_value(&mut self, a: usize, b: usize) -> Step<Taken> {
        let last = if b == 0 {
            self.top().max(a + 1) - 1
        } else {
            a + b - 1
        };
        let top = self.top();
        if top > last + 1 {
            return Err(Stop::Broken("a call in the middle of the registers"));
        }
        let is_method = matches!(self.slots.get(a), Some(Slot::Method(..)));
        let first = if is_method { a + 2 } else { a + 1 };
        let mut args = Vec::with_capacity((last + 1).saturating_sub(first));
        let mut deepest = 0;
        for reg in first..=last {
            let (value, depth) = self.use_up(reg)?;
            deepest = deepest.max(depth);
            args.push(match value {
                Expr::Call(_) if reg == last && b != 0 => Expr::Paren(Box::new(value)),
                value => value,
            });
        }
        let (callee, method, depth) = if is_method {
            *self.slot(a + 1) = Slot::Empty;
            match std::mem::replace(self.slot(a), Slot::Empty) {
                Slot::Method(method, depth) => (method.0, Some(method.1), depth),
                _ => return Err(Stop::Broken("a method that isn't there")),
            }
        } else {
            let (callee, depth) = self.use_up(a)?;
            (callee, None, depth)
        };
        let call = Call {
            callee,
            method,
            args,
        };
        Ok((Expr::Call(Box::new(call)), depth.max(deepest) + 1))
    }

    /// Read the call at `pc`; returns where it goes on. `c` counts the results
    /// plus one; zero keeps all of them.
    fn call(&mut self, ins: &Ins, pc: usize) -> Step<usize> {
        let (value, depth) = self.call_value(ins.a, ins.b)?;
        match ins.c {
            1 => self.statement(StatKind::Call(value), pc)?,
            0 | 2 => self.put(ins.a, value, depth, pc)?,
            c if self.is_shared_out(ins.a, c - 1, pc) => {
                return self.share_out(value, c - 1, pc);
            }
            c => {
                self.prepare(ins.a, pc)?;
                *self.slot(ins.a) = Slot::Results(value, c - 1);
                for reg in ins.a + 1..ins.a + c - 1 {
                    *self.slot(reg) = Slot::Result;
                }
            }
        }
        Ok(pc + 1)
    }

    /// Whether all `count` results of the call at `pc`, from register `a` on,
    /// go somewhere else right away: the last one first, as `a, b = f()` does.
    fn is_shared_out(&self, a: usize, count: usize, pc: usize) -> bool {
        (0..count).all(|at| {
            let (pc, reg) = (pc + 1 + at, a + count - 1 - at);
            let stored = (self.code.ins.get(pc)).is_some_and(|ins| match ins.op {
                Op::Move => ins.b == reg && ins.a < a,
                Op::SetGlobal | Op::SetUpval => ins.a == reg,
                Op::SetTable => ins.c == reg && ins.a != reg && ins.b != reg,
                _ => false,
            });
            stored && !self.live.after(&self.code.ins, pc, reg)
        })
    }

    fn share_out(&mut self, value: Expr, count: usize, pc: usize) -> Step<usize> {
        if self.trying.is_some() {
            return Err(Stop::Statement);
        }
        let stores: Vec<Ins> = (0..count)
            .map(|at| self.at(pc + 1 + at))
            .collect::<Step<_>>()?;
        for ins in &stores {
            if ins.op == Op::Move && self.is_step(ins.a) {
                self.promote(ins.a, pc)?;
            }
        }
        let mut targets = Vec::with_capacity(count);
        for (at, ins) in stores.iter().enumerate() {
            targets.push(match ins.op {
                Op::Move => match self.slots.get(ins.a) {
                    Some(Slot::Local(local)) => Expr::Local(*local),
                    _ => return Err(Stop::Broken("a loop's own register changes")),
                },
                Op::SetGlobal => Expr::Global(self.name(ins.bx)?),
                Op::SetUpval => Expr::Upvalue(ins.b),
                _ => {
                    self.sort_out_operands(&[ins.a, ins.b], None, pc + 1 + at)?;
                    let (key, _) = self.operand(ins.b)?;
                    Expr::Index(Box::new((self.take(ins.a)?.0, key)))
                }
            });
        }
        targets.reverse();
        let values = vec![value];
        self.statement(StatKind::Assign { targets, values }, pc + count)?;
        Ok(pc + count + 1)
    }
}

/// `target = value`.
fn one(target: Expr, value: Expr) -> StatKind {
    StatKind::Assign {
        targets: vec![target],
        values: vec![value],
    }
}

/// `a.b.c` if `target` is only names.
fn path(target: &Expr) -> Option<String> {
    match target {
        Expr::Global(name) => Some(name.to_string()),
        Expr::Index(index) => match &index.1 {
            Expr::String(key) if names::is_name(key) => Some(format!("{}.{key}", path(&index.0)?)),
            _ => None,
        },
        _ => None,
    }
}

fn check_depth(depth: usize) -> Result<()> {
    ensure!(depth <= MAX_DEPTH, "blocks nested too deep");
    Ok(())
}
