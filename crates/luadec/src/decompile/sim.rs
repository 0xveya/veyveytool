//! Runs one basic block symbolically: registers hold source text, and
//! everything with an effect becomes a statement.
use super::context::{constant, is_ident, looks_numeric, paren};
use super::{Ctx, Exit, SmallSucc, Stmt, attacks_of_in, params};
use crate::chunk::Constant;
use crate::op::{MAXSTACK, Op};
use crate::simd::CompactIns;
use std::collections::HashMap;
use std::fmt::Write as _;
use veyveytool_arena::{Arena, ArenaHashMap, ArenaVec};
use veyveytool_formats::budget::Budget;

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

pub(super) struct Slot {
    val: Val,
    used: bool,
    call: bool,
}

/// Where the blocks of a function start, ascending.
#[derive(Clone, Copy)]
pub(super) struct Blocks<'a>(pub(super) &'a [usize]);

impl Blocks<'_> {
    /// The block holding `pc`; past the end, the last one.
    fn of(self, pc: usize) -> usize {
        self.0.partition_point(|s| *s <= pc).saturating_sub(1)
    }
}

#[inline(always)]
fn operands(ins: &CompactIns) -> (usize, usize, usize) {
    (usize::from(ins.a), usize::from(ins.b), usize::from(ins.c))
}

#[inline]
fn jump_target(ins: &CompactIns, pc: usize) -> usize {
    (pc as i64 + 1 + i64::from(ins.sbx)).max(0) as usize
}

pub(super) struct Sim<'a, 'b, 'arena> {
    pub(super) ctx: &'b Ctx<'a, 'arena>,
    /// Where the block ends.
    pub(super) end: usize,
    pub(super) regs: &'b mut ArenaVec<'arena, Option<Slot>>,
    pub(super) stmts: Vec<Stmt>,
    /// First register of a call that returned every result it had.
    pub(super) multret: Option<usize>,
    pub(super) blocks: Blocks<'b>,
    pub(super) names: &'b mut HashMap<usize, String>,
    /// Locals assigned a number literal, for resolving `AttID`-style args.
    pub(super) values: &'b mut ArenaHashMap<'arena, String, f64>,
    /// The text the chunk may still write.
    pub(super) text: &'b Budget,
    pub(super) arena: &'arena Arena,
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

    /// Whether `amount` more bytes of text may be written. When they may not,
    /// nothing is left for the rest either.
    #[inline]
    fn pay(&self, amount: usize) -> bool {
        let paid = self.text.take(amount).is_ok();
        if !paid {
            _ = self.text.take(self.text.left());
        }
        paid
    }

    #[inline]
    fn emit(&mut self, text: String) {
        self.pay(text.len());
        let attacks = attacks_of_in(&text, self.values, self.arena);
        self.stmts.push(Stmt { text, attacks });
    }

    fn render(&self, val: &Val) -> (String, u8) {
        let size = match val {
            Val::Expr(text, _) => text.len(),
            Val::Method(obj, name) => obj.len() + name.len(),
            Val::Table(fields) => fields.iter().map(|field| field.len() + 2).sum(),
            Val::Closure(_) => 0,
        };
        if !self.pay(size) {
            return (String::new(), ATOM);
        }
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
        self.bind_live(reg, pc);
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

    /// Name what `reg` holds before its first read, when it is read again and
    /// repeating it would lose or change something: a later block only knows
    /// registers by name, a call would run twice.
    fn bind_live(&mut self, reg: usize, pc: usize) {
        let Some(slot) = self.reg_get(reg).filter(|slot| !slot.used) else {
            return;
        };
        let repeats = match &slot.val {
            Val::Expr(_, prec) => !slot.call && *prec == ATOM,
            Val::Table(_) => false,
            Val::Method(..) | Val::Closure(_) => return,
        };
        if !self.ctx.keeps(reg, pc) || (repeats && !self.ctx.outlives(reg, pc, self.end)) {
            return;
        }
        let text = self.render(&slot.val).0;
        self.emit(format!("R{reg} = {text}"));
        if !repeats {
            self.reg_set(
                reg,
                Slot {
                    val: Val::Expr(format!("R{reg}"), ATOM),
                    used: true,
                    call: false,
                },
            );
        }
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

    fn upvalue(&self, index: usize) -> String {
        self.ctx
            .f
            .upvalues
            .get(index)
            .cloned()
            .unwrap_or_else(|| format!("U{index}"))
    }

    /// The last register of an open-ended list, which a call left behind.
    fn open_end(&self, first: usize) -> usize {
        self.multret.unwrap_or(first)
    }

    fn call_text(&mut self, ins: &CompactIns, pc: usize) -> String {
        let (a, b, _) = operands(ins);
        let last = if b == 0 { self.open_end(a) } else { a + b - 1 };
        let (callee, first) = match self.reg_get(a).map(|s| &s.val) {
            Some(Val::Method(obj, name)) => (format!("{obj}:{name}"), a + 2),
            _ => (paren(self.read(a, pc), ATOM), a + 1),
        };
        let mut out = String::with_capacity(callee.len() + 32);
        out.push_str(&callee);
        out.push('(');
        for r in first..=last {
            if r > first {
                out.push_str(", ");
            }
            out.push_str(&self.read(r, pc).0);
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

    /// Run the instructions `start..end` and say how the block ends. Stops
    /// early when no text is left.
    pub(super) fn run(&mut self, start: usize, end: usize) -> Exit {
        let mut pc = start;
        while pc < end && self.text.left() > 0 {
            let ins = self.ctx.ins[pc];
            let (a, b, c) = operands(&ins);
            let bx = ins.bx as usize;
            let op = Op::from(u32::from(ins.op));
            match op {
                Op::Move => {
                    let v = self.read(b, pc);
                    self.write(a, pc, Val::Expr(v.0, v.1), false);
                }
                Op::LoadK => {
                    let text = self.ctx.f.constants.get(bx).map_or("?".into(), constant);
                    self.write_atom(a, pc, text);
                }
                Op::LoadBool => {
                    self.write_atom(a, pc, if b != 0 { "true" } else { "false" }.into());
                    if c != 0 {
                        return self.finish(Exit::Goto(self.blocks.of(pc + 2)));
                    }
                }
                Op::LoadNil => {
                    for r in a..=b {
                        self.write_atom(r, pc, "nil".into());
                    }
                }
                Op::GetUpval => self.write_atom(a, pc, self.upvalue(b)),
                Op::GetGlobal => {
                    let name = match self.ctx.f.constants.get(bx) {
                        Some(Constant::String(s)) => s.clone(),
                        other => format!("_G[{}]", other.map_or("?".into(), constant)),
                    };
                    self.write_atom(a, pc, name);
                }
                Op::GetTable => {
                    let obj = self.read(b, pc);
                    let text = self.index(obj, c, pc);
                    self.write_atom(a, pc, text);
                }
                Op::SetGlobal => self.set_global(a, bx, pc),
                Op::SetUpval => {
                    let v = self.read(a, pc).0;
                    self.emit(format!("{} = {v}", self.upvalue(b)));
                }
                Op::SetTable => self.set_table(&ins, pc),
                Op::NewTable => self.write(a, pc, Val::Table(Vec::new()), false),
                Op::SelfOp => self.method(&ins, pc),
                Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow => self.arithmetic(op, &ins, pc),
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
                    for r in b..=c {
                        if r > b {
                            out.push_str(" .. ");
                        }
                        out.push_str(&paren(self.read(r, pc), CONCAT + 1));
                    }
                    self.write(a, pc, Val::Expr(out, CONCAT), false);
                }
                Op::Jmp | Op::TForPrep => {
                    return self.finish(Exit::Goto(self.blocks.of(jump_target(&ins, pc))));
                }
                Op::Eq | Op::Lt | Op::Le => {
                    let cond = self.comparison(op, &ins, pc);
                    return self.branch(cond, pc);
                }
                Op::Test => {
                    let v = self.read(b, pc);
                    let cond = if c == 0 {
                        v.0
                    } else {
                        format!("not {}", paren(v, UNARY))
                    };
                    return self.branch(cond, pc);
                }
                Op::Call => self.call(&ins, pc),
                Op::TailCall => {
                    let text = self.call_text(&ins, pc);
                    return self.leave(format!("return {text}"));
                }
                Op::Return => {
                    let line = self.return_values(&ins, pc);
                    return self.leave(line);
                }
                Op::ForLoop => return self.numeric_for(&ins, pc),
                Op::TForLoop => return self.generic_for(&ins, pc),
                Op::SetList => self.set_list(a, a + (bx % 32) + 1, pc),
                Op::SetListO => self.set_list(a, self.open_end(a), pc),
                Op::Close => {}
                Op::Closure => {
                    self.write(a, pc, Val::Closure(bx), false);
                    pc += self.ctx.closure_tail(&ins);
                }
                Op::Unknown(code) => self.emit(format!("-- unknown opcode {code}")),
            }
            pc += 1;
        }
        if end >= self.ctx.ins.len() {
            self.finish(Exit::Return)
        } else {
            self.finish(Exit::Goto(self.blocks.of(end)))
        }
    }

    #[inline]
    fn write_atom(&mut self, reg: usize, pc: usize, text: String) {
        self.write(reg, pc, Val::Expr(text, ATOM), false);
    }

    /// A function stored in a global takes its name; anything else is an
    /// assignment.
    fn set_global(&mut self, reg: usize, constant: usize, pc: usize) {
        let name = match self.ctx.f.constants.get(constant) {
            Some(Constant::String(s)) => s.clone(),
            _ => "?".into(),
        };
        if let Some(index) = self.closure_in(reg) {
            self.names.insert(index, name);
            let v = self.read(reg, pc).0;
            self.emit(v);
        } else {
            let v = self.read(reg, pc).0;
            self.emit(format!("{name} = {v}"));
        }
    }

    fn closure_in(&self, reg: usize) -> Option<usize> {
        match self.reg_get(reg)?.val {
            Val::Closure(index) => Some(index),
            _ => None,
        }
    }

    /// The table still being built in `reg`, before it has a name.
    fn pending_table(&mut self, reg: usize) -> Option<&mut Vec<String>> {
        match &mut self.reg_get_mut(reg)?.val {
            Val::Table(fields) => Some(fields),
            _ => None,
        }
    }

    /// Add a field to a table constructor, or assign to an existing table.
    fn set_table(&mut self, ins: &CompactIns, pc: usize) {
        let (a, b, c) = operands(ins);
        let key = match self.ctx.string_const(b) {
            Some(k) if is_ident(k) => k.to_owned(),
            _ => format!("[{}]", self.rk(b, pc).0),
        };
        let closure = if c < MAXSTACK {
            self.closure_in(c)
        } else {
            None
        };
        let v = self.rk(c, pc).0;
        self.pay(key.len() + v.len());
        if self.ctx.local_at(a, pc).is_none()
            && let Some(fields) = self.pending_table(a)
        {
            fields.push(format!("{key} = {v}"));
            return;
        }
        let obj = paren(self.read(a, pc), ATOM);
        let target = if key.starts_with('[') {
            format!("{obj}{key}")
        } else {
            format!("{obj}.{key}")
        };
        if let Some(index) = closure {
            self.names.insert(index, target.clone());
        }
        self.emit(format!("{target} = {v}"));
    }

    /// `obj:name`, which leaves the method in `a` and its receiver in `a + 1`.
    fn method(&mut self, ins: &CompactIns, pc: usize) {
        let (a, b, c) = operands(ins);
        let obj = paren(self.read(b, pc), ATOM);
        let name = match self.ctx.string_const(c) {
            Some(name) => name.to_owned(),
            // The number of the constant was too large for the instruction:
            // the name was loaded into a register just before.
            None => {
                let (text, _) = self.read(c, pc);
                let name = text
                    .strip_prefix('"')
                    .and_then(|text| text.strip_suffix('"'));
                name.unwrap_or("?").to_owned()
            }
        };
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

    fn arithmetic(&mut self, op: Op, ins: &CompactIns, pc: usize) {
        let (a, b, c) = operands(ins);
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

    /// The condition for skipping the jump to the other arm: the bytecode
    /// takes that jump when the result equals `a`, so `a != 0` reads inverted.
    fn comparison(&mut self, op: Op, ins: &CompactIns, pc: usize) -> String {
        let (a, b, c) = operands(ins);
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
        format!("{l} {sym} {r}")
    }

    /// `c` counts the results plus one; zero keeps all of them.
    fn call(&mut self, ins: &CompactIns, pc: usize) {
        let (a, _, c) = operands(ins);
        let text = self.call_text(ins, pc);
        match c {
            1 => self.push_call(text),
            2 => self.write(a, pc, Val::Expr(text, ATOM), true),
            0 => {
                self.write(a, pc, Val::Expr(text, ATOM), true);
                self.multret = Some(a);
            }
            _ => {
                let mut line = String::with_capacity(text.len() + 32);
                if self.ctx.declared_at(a, pc + 1) {
                    line.push_str("local ");
                }
                for r in a..a + c - 1 {
                    if r > a {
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

    fn return_values(&mut self, ins: &CompactIns, pc: usize) -> String {
        let (a, b, _) = operands(ins);
        let end = if b == 0 {
            self.open_end(a) + 1
        } else {
            a + b - 1
        };
        let mut line = String::from("return");
        for r in a..end {
            line.push_str(if r == a { " " } else { ", " });
            line.push_str(&self.read(r, pc).0);
        }
        line
    }

    fn numeric_for(&mut self, ins: &CompactIns, pc: usize) -> Exit {
        let a = usize::from(ins.a);
        let var = self.read(a, pc).0;
        let limit = self.read(a + 1, pc).0;
        let step = self.read(a + 2, pc).0;
        let cond = if step == "1" {
            format!("for {var} … {limit}")
        } else {
            format!("for {var} … {limit}, step {step}")
        };
        self.finish(Exit::Branch {
            cond,
            yes: self.blocks.of(jump_target(ins, pc)),
            no: self.blocks.of(pc + 1),
        })
    }

    fn generic_for(&mut self, ins: &CompactIns, pc: usize) -> Exit {
        let (a, _, c) = operands(ins);
        let first = a + 2;
        let mut vars = String::new();
        for r in first..first + c.max(1) {
            if r > first {
                vars.push_str(", ");
            }
            vars.push_str(&self.read(r, pc).0);
        }
        let iter = self.read(a, pc).0;
        self.finish(Exit::Branch {
            cond: format!("for {vars} in {iter}"),
            yes: self.blocks.of(pc + 1),
            no: self.blocks.of(pc + 2),
        })
    }

    /// Move the registers after `table`, up to `last`, into its constructor.
    fn set_list(&mut self, table: usize, last: usize, pc: usize) {
        let mut items = self.arena.vec_with_capacity(last.saturating_sub(table));
        for r in table + 1..=last {
            items.push(self.read(r, pc).0);
        }
        for r in table + 1..=last {
            let _ = self.reg_take(r);
        }
        if let Some(fields) = self.pending_table(table) {
            fields.extend(items);
        }
    }

    fn branch(&mut self, cond: String, pc: usize) -> Exit {
        let (succ, _) = self
            .ctx
            .flow(pc)
            .unwrap_or((SmallSucc::two(pc + 1, pc + 2), pc + 1));
        let s = succ.as_slice();
        self.finish(Exit::Branch {
            cond,
            yes: self.blocks.of(s[0]),
            no: self.blocks.of(s[1]),
        })
    }

    /// End the function with `line`, after the values it doesn't return.
    fn leave(&mut self, line: String) -> Exit {
        self.finish(Exit::Return);
        self.emit(line);
        Exit::Return
    }

    /// End the block. Unread values left in registers are emitted in ascending register order.
    fn finish(&mut self, exit: Exit) -> Exit {
        if let Exit::Branch { cond, .. } = &exit {
            self.pay(cond.len());
        }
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

#[cfg(test)]
mod tests;
