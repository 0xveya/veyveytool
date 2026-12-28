//! Blocks, `if` ladders and loops.
use super::chain::{Chain, not};
use super::{
    Binary, Block, Expr, Sim, Slot, Stat, StatKind, Step, Stop, Unary, check_depth, is_test, jump,
};
use crate::lua::Arm;
use crate::op::{Ins, Op};
use anyhow::Result;

/// What a block stands in.
#[derive(Clone, Copy, Default)]
pub(super) struct Around {
    /// Where `break` goes.
    after_loop: Option<usize>,
    /// The first instruction of the `repeat` whose block this is.
    repeats: Option<usize>,
}

impl Sim<'_> {
    /// The statements from `start` up to `end`.
    pub(super) fn block(&mut self, start: usize, end: usize, around: Around) -> Result<Block> {
        check_depth(self.depth)?;
        self.depth += 1;
        let outside = std::mem::take(&mut self.out);
        let (base, filled) = (self.base, self.filled.clone());
        let mut pc = start;
        while pc < end {
            self.follow_declared(pc)?;
            pc = self.statement_at(pc, end, around)?;
        }
        self.settle(end)?;
        self.close(base, filled, end);
        self.depth -= 1;
        Ok(std::mem::replace(&mut self.out, outside))
    }

    /// Forget what a block up to `end` had in its registers from `base` on.
    /// `filled` is what had filled them before it.
    fn close(&mut self, base: usize, filled: Vec<usize>, end: usize) {
        self.filled = filled;
        for reg in base..self.base {
            // Still read later: it already was a variable before, whose last
            // value only the condition of the block used.
            if self.live.at(end, reg)
                && let Some(&before) = self.filled.get(reg)
                && before != usize::MAX
            {
                self.found.variables.push(before);
            }
        }
        self.base = base;
        self.cut(base);
    }

    /// Make a variable of every register the debug info has a name for.
    fn follow_declared(&mut self, pc: usize) -> Step<()> {
        if let Some(count) = self.declared_at(pc) {
            if count > self.base {
                self.promote(count - 1, pc)?;
            } else if count < self.base {
                // A plain `do … end` is over.
                self.settle(pc)?;
                let first = match self.slots.get(count) {
                    Some(Slot::Local(local)) => *local,
                    _ => return Err(Stop::Broken("a variable that ends too early")),
                };
                let from = self.out.iter().position(|stat| match &stat.kind {
                    StatKind::Local { locals, .. } => locals.contains(&first),
                    StatKind::LocalFunction { local, .. } => *local == first,
                    _ => false,
                });
                let from = from.ok_or(Stop::Broken("a variable that ends too early"))?;
                let inside = self.out.split_off(from);
                self.out.push(Stat {
                    code: pc..pc,
                    kind: StatKind::Do(inside),
                });
                self.base = count;
                self.cut(count);
            }
        }
        Ok(())
    }

    /// Read what starts at `pc`; it may only be a part of a statement.
    fn statement_at(&mut self, pc: usize, end: usize, around: Around) -> Result<usize> {
        let ins = self.at(pc)?;
        if around.repeats != Some(pc)
            && let Some(last) = self.repeat_end(pc, end)
        {
            return self.repeat(pc, last);
        }
        match ins.op {
            op if is_test(op) => match self.chain(pc, end)? {
                Chain::Value { value, into, next } => {
                    self.put(into, value.0, value.1, next - 1)?;
                    Ok(next)
                }
                Chain::Condition {
                    condition,
                    next,
                    otherwise,
                } => {
                    self.settle(pc)?;
                    self.if_else(condition, next, otherwise, end, around)
                }
            },
            Op::Sub if self.is_numeric_for(&ins, pc) => self.numeric_for(&ins, pc),
            Op::TForPrep => self.generic_for(&ins, pc),
            Op::Jmp => self.jump(&ins, pc, end, around),
            Op::Return | Op::TailCall => self.leave(&ins, pc, end),
            _ => Ok(self.step(pc)?),
        }
    }

    /// Where a jump to `target` leads in a block that goes up to `end`: to
    /// its end, even when the code jumps on from there right away.
    fn within(&self, target: usize, end: usize) -> Option<usize> {
        if target <= end {
            Some(target)
        } else {
            self.leads(end, target).then_some(end)
        }
    }

    /// Where a jump from before `start` to `target` was meant to go. When that
    /// is a `while`, the compiler lets it do the first jump of the loop, too,
    /// from its start to its condition.
    fn before_loop(&self, target: usize, start: usize) -> usize {
        let whiles = &self.code.whiles;
        let at = whiles.partition_point(|(test, _)| *test < target);
        match whiles.get(at) {
            Some((test, first)) if *test == target && *first >= start => *first,
            _ => target,
        }
    }

    /// Whether the jump at `pc`, if there is one, ends up at `target`.
    pub(super) fn leads(&self, mut pc: usize, target: usize) -> bool {
        for _ in 0..64 {
            match self.code.ins.get(pc) {
                Some(ins) if ins.op == Op::Jmp => pc = jump(ins, pc),
                _ => return false,
            }
            if pc == target {
                return true;
            }
        }
        false
    }

    fn is_break(&self, target: usize, around: Around) -> bool {
        (around.after_loop).is_some_and(|after| after == target || self.leads(after, target))
    }

    /// Where the jump at the end of a block goes that isn't part of a test.
    fn last_jump(&self, start: usize, end: usize) -> Option<usize> {
        let at = end.checked_sub(1).filter(|at| *at >= start)?;
        let ins = &self.code.ins[at];
        let tests = at > start && is_test(self.code.ins[at - 1].op);
        (ins.op == Op::Jmp && !tests).then(|| jump(ins, at))
    }

    /// The first jump to `target` between `start` and `end` whose next
    /// instruction nothing gets to, unless it is the last one there.
    fn dead_jump(&self, start: usize, end: usize, target: usize) -> Option<usize> {
        let dead = &self.code.dead;
        let first = dead.partition_point(|at| *at < start);
        (dead[first..].iter().copied())
            .take_while(|at| at + 1 < end)
            .find(|at| jump(&self.code.ins[*at], *at) == target)
    }

    /// `if condition then … end` with the `then` at `start`. Returns where
    /// it goes on.
    fn if_else(
        &mut self,
        condition: Expr,
        start: usize,
        otherwise: usize,
        end: usize,
        around: Around,
    ) -> Result<usize> {
        let inside = Around {
            repeats: None,
            ..around
        };
        let (skips, otherwise) = (otherwise, self.before_loop(otherwise, start));
        let mut then = match self.within(otherwise, end) {
            Some(then) if then >= start => then,
            // Back to the start of a loop, from its very end.
            Some(_) if self.leads(end, otherwise) => end,
            // Up to a `break`, and on with that.
            None if self.last_jump(start, end) == Some(otherwise)
                && self.is_break(otherwise, around) =>
            {
                end - 1
            }
            _ => return Err(Stop::Broken("an if that leaves its block").into()),
        };
        // An `if false then … else` right after this one took over the jump to
        // its end.
        if let Some(dead) = self.dead_jump(start, then, skips)
            && (self.last_jump(dead + 1, then)).is_some_and(|target| target > then)
        {
            then = dead;
        }
        let mut join = then;
        let mut other = None;
        if let Some(target) = self.last_jump(start, then)
            && !self.is_break(target, around)
            && let target = self.before_loop(target, then)
            && let Some(after) = self.within(target, end)
            && after >= then
        {
            // The jump over `else`.
            other = Some((then, after));
            join = after;
            then -= 1;
        }
        let code = self.code_up_to(start);
        let body = self.block(start, then, inside)?;
        let mut arms = vec![Arm {
            code: code.clone(),
            condition,
            body,
        }];
        let mut otherwise = None;
        if let Some((start, end)) = other {
            self.since = self.since.max(start);
            let mut block = self.block(start, end, inside)?;
            if let [
                Stat {
                    kind:
                        StatKind::If {
                            arms: more,
                            otherwise: last,
                        },
                    ..
                },
            ] = block.as_mut_slice()
            {
                // Nothing but another `if`: that is `elseif`.
                arms.append(more);
                otherwise = last.take();
            } else {
                otherwise = Some(block);
            }
        }
        let kind =
            if_missing(&mut arms, otherwise.is_some()).unwrap_or(StatKind::If { arms, otherwise });
        self.out.push(Stat { code, kind });
        Ok(join)
    }

    /// A jump that no test leads to.
    fn jump(&mut self, ins: &Ins, pc: usize, end: usize, around: Around) -> Result<usize> {
        self.settle(pc)?;
        let target = jump(ins, pc);
        // The condition of a `while` stands after its block and jumps back.
        if self.code.loops && target > pc && target < end {
            let ins = &self.code.ins;
            let back = |at: &usize| ins[*at].op == Op::Jmp && jump(&ins[*at], *at) == pc + 1;
            if let Some(last) = (target..end).rev().find(back) {
                return self.while_loop(pc + 1, target, last);
            }
        }
        if self.is_break(target, around) {
            self.push(StatKind::Break, pc + 1);
            return Ok(pc + 1);
        }
        // Nothing gets here but `if false then`.
        self.if_else(Expr::Bool(false), pc + 1, target, end, around)
    }

    /// A `while` with its block at `body` and its condition from `test` up to
    /// the jump at `last`.
    fn while_loop(&mut self, body: usize, test: usize, last: usize) -> Result<usize> {
        let after = last + 1;
        let condition = not(self.leaves(test, last, body)?);
        let around = Around {
            after_loop: Some(after),
            repeats: None,
        };
        self.since = body;
        let body = self.block(body, test, around)?;
        self.since = after;
        self.out.push(Stat {
            code: test..after,
            kind: StatKind::While { condition, body },
        });
        Ok(after)
    }

    /// When the loop is left whose condition is the code from `pc` up to the
    /// jump at `last`, back to `start`.
    fn leaves(&mut self, mut pc: usize, last: usize, start: usize) -> Result<Expr> {
        let after = last + 1;
        let base = self.base;
        let condition = loop {
            if pc >= after {
                return Err(Stop::Broken("a loop without a condition").into());
            }
            let op = self.at(pc)?.op;
            if pc == last && op == Op::Jmp {
                break Expr::Bool(false);
            }
            if !is_test(op) {
                pc = self.step(pc)?;
                continue;
            }
            match self.chain(pc, after)? {
                Chain::Value { value, into, next } => {
                    self.put(into, value.0, value.1, next - 1)?;
                    pc = next;
                }
                Chain::Condition {
                    condition,
                    next,
                    otherwise,
                } if next == after && otherwise == start => break condition,
                Chain::Condition { .. } => {
                    return Err(Stop::Broken("a loop with a strange condition").into());
                }
            }
        };
        if self.base != base || self.top() != base {
            return Err(Stop::Broken("a loop that keeps its condition").into());
        }
        Ok(condition)
    }

    /// The last jump back to `pc` if a `repeat` starts there.
    fn repeat_end(&self, pc: usize, end: usize) -> Option<usize> {
        if !self.code.loops {
            return None;
        }
        let ins = &self.code.ins;
        // The block of any other loop follows the jump to its end.
        if let Some(before) = pc.checked_sub(1)
            && (ins[before].op == Op::TForPrep
                || (ins[before].op == Op::Jmp && !(before > 0 && is_test(ins[before - 1].op))))
        {
            return None;
        }
        (pc..end)
            .rev()
            .find(|at| ins[*at].op == Op::Jmp && jump(&ins[*at], *at) == pc)
    }

    fn repeat(&mut self, start: usize, last: usize) -> Result<usize> {
        self.settle(start)?;
        let after = last + 1;
        let around = Around {
            after_loop: Some(after),
            repeats: Some(start),
        };
        let until = self.until(start, last);
        let body = self.block(start, until, around)?;
        self.since = after;
        // The variables of the block are gone already: unlike in later
        // versions of Lua, the condition doesn't see them.
        let kind = StatKind::Repeat {
            body,
            until: self.leaves(until, last, start)?,
        };
        self.out.push(Stat {
            code: until..after,
            kind,
        });
        Ok(after)
    }

    /// Where the condition of the `repeat` from `start` to the jump at `last`
    /// begins: with nothing left in the registers of the block.
    fn until(&self, start: usize, last: usize) -> usize {
        let ins = &self.code.ins;
        let mut from = last;
        loop {
            if from > start && is_test(ins[from - 1].op) {
                from -= 1;
            }
            while from > start && self.live.any(from, self.base) {
                from -= 1;
            }
            // Behind another test that is part of it?
            let tested =
                from >= start + 2 && ins[from - 1].op == Op::Jmp && is_test(ins[from - 2].op) && {
                    let target = jump(&ins[from - 1], from - 1);
                    target == start || (from..=last + 1).contains(&target)
                };
            if !tested {
                return from;
            }
            from -= 1;
        }
    }

    /// The start is made one step less before the first round.
    fn is_numeric_for(&self, ins: &Ins, pc: usize) -> bool {
        let Some(next) = self.code.ins.get(pc + 1) else {
            return false;
        };
        ins.b == ins.a
            && ins.c == ins.a + 2
            && next.op == Op::Jmp
            && (self.code.ins.get(jump(next, pc + 1)))
                .is_some_and(|last| last.op == Op::ForLoop && last.a == ins.a)
    }

    fn numeric_for(&mut self, ins: &Ins, pc: usize) -> Result<usize> {
        let last = jump(&self.code.ins[pc + 1], pc + 1);
        let a = ins.a;
        if self.top() != a + 3 || last < pc + 2 {
            return Err(Stop::Broken("a loop without its numbers").into());
        }
        let step = match self.take(a + 2)?.0 {
            Expr::Number(1.0) => None,
            step => Some(step),
        };
        let limit = self.take(a + 1)?.0;
        let start = self.take(a)?.0;
        self.settle(pc)?;
        let code = self.code_up_to(pc + 2);
        let (locals, body) = self.loop_block(a, a..a + 1, a + 3, pc + 2..last, last + 1)?;
        let kind = StatKind::NumericFor {
            local: locals[0],
            start,
            limit,
            step,
            body,
        };
        self.out.push(Stat { code, kind });
        self.since = last + 1;
        Ok(last + 1)
    }

    fn generic_for(&mut self, ins: &Ins, pc: usize) -> Result<usize> {
        let last = jump(ins, pc);
        let end = self.at(last)?;
        let a = ins.a;
        let first = a + 2;
        let top = first + end.c + 1;
        if end.op != Op::TForLoop || end.a != a || last <= pc || self.top() != top {
            return Err(Stop::Broken("a loop without its end").into());
        }
        let mut values = Vec::with_capacity(3);
        for reg in a..top {
            values.push(match std::mem::replace(self.slot(reg), Slot::Empty) {
                Slot::Results(call, _) => call,
                Slot::Result => continue,
                Slot::Value(value, _) => value,
                Slot::Table(fields, ..) => Expr::Table(fields),
                _ => return Err(Stop::Broken("a loop over nothing").into()),
            });
        }
        // What isn't given is nil.
        while values.len() > 1 && values.last() == Some(&Expr::Nil) {
            values.pop();
        }
        self.settle(pc)?;
        let code = self.code_up_to(pc + 1);
        let (locals, body) = self.loop_block(a, first..top, top, pc + 1..last, last + 2)?;
        let kind = StatKind::GenericFor {
            locals,
            values,
            body,
        };
        self.out.push(Stat { code, kind });
        self.since = last + 2;
        // Past the jump back.
        Ok(last + 2)
    }

    /// A loop's block, `code`, with the variables `shown` out of all the
    /// registers from `a` to `top` that the loop holds.
    fn loop_block(
        &mut self,
        a: usize,
        shown: std::ops::Range<usize>,
        top: usize,
        code: std::ops::Range<usize>,
        after: usize,
    ) -> Result<(Vec<usize>, Block)> {
        if self.base != a {
            return Err(Stop::Broken("a loop in a later register").into());
        }
        let mut locals = Vec::with_capacity(shown.len());
        for reg in a..top {
            *self.slot(reg) = if shown.contains(&reg) {
                let local = self.declare(reg, code.start);
                locals.push(local);
                Slot::Local(local)
            } else {
                Slot::Object
            };
        }
        self.base = top;
        let around = Around {
            after_loop: Some(after),
            repeats: None,
        };
        let body = self.block(code.start, code.end, around)?;
        self.base = a;
        self.cut(a);
        Ok((locals, body))
    }

    fn leave(&mut self, ins: &Ins, pc: usize, end: usize) -> Result<usize> {
        let Ins { a, b, .. } = *ins;
        let mut next = pc + 1;
        let mut values = Vec::new();
        if ins.op == Op::TailCall {
            values.push(self.call_value(a, b)?.0);
            // What follows returns the same results again.
            next += 1;
        } else if b == 2 {
            if self.is_step(a) && matches!(self.slots.get(a), Some(Slot::Value(Expr::Call(_), _))) {
                // `return f()` has an instruction of its own.
                self.promote(a, pc)?;
            }
            self.sort_out(&[a], None, pc)?;
            values.push(self.take(a)?.0);
        } else {
            let last = if b == 0 { self.top() } else { a + b - 1 };
            for reg in a..last {
                values.push(match self.use_up(reg)?.0 {
                    value @ Expr::Call(_) if reg + 1 == last && b != 0 => {
                        Expr::Paren(Box::new(value))
                    }
                    value => value,
                });
            }
        }
        self.settle(pc)?;
        self.push(StatKind::Return(values), next);
        // Nothing may follow it in the same block.
        if next < end
            && let Some(stat) = self.out.pop()
        {
            self.out.push(Stat {
                code: stat.code.clone(),
                kind: StatKind::Do(vec![stat]),
            });
        }
        Ok(next)
    }
}

/// `x = x or y` instead of `if not x then x = y end`, which is the same.
fn if_missing(arms: &mut [Arm], otherwise: bool) -> Option<StatKind> {
    let [
        Arm {
            condition: Expr::Unary(Unary::Not, tested),
            body,
            ..
        },
    ] = arms
    else {
        return None;
    };
    let [
        Stat {
            kind: StatKind::Assign { targets, values },
            ..
        },
    ] = body.as_mut_slice()
    else {
        return None;
    };
    let ([target @ Expr::Local(_)], 1, false) = (targets.as_slice(), values.len(), otherwise)
    else {
        return None;
    };
    if **tested != *target {
        return None;
    }
    let sides = Box::new((target.clone(), values.pop()?));
    Some(StatKind::Assign {
        targets: std::mem::take(targets),
        values: vec![Expr::Binary(Binary::Or, sides)],
    })
}
