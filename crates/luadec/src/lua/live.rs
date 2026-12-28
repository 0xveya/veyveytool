//! Which registers are still read after an instruction, before anything else
//! is put in them. What is, was a variable and not a step of an expression.
use super::lift::{Code, jump};
use crate::op::{Ins, MAXSTACK, Op};
use std::ops::Range;

pub(crate) struct Live {
    /// Words per set.
    width: usize,
    /// For each instruction, the registers read from there on.
    before: Vec<u64>,
}

impl Live {
    pub(crate) fn new(code: &Code<'_>) -> Self {
        // The usual case fits in a single word.
        match code.function.max_stack {
            0..=63 => Self::build::<1>(code),
            64..=127 => Self::build::<2>(code),
            128..=191 => Self::build::<3>(code),
            _ => Self::build::<4>(code),
        }
    }

    fn build<const WIDTH: usize>(code: &Code<'_>) -> Self {
        let ins = code.ins.as_slice();
        let width = WIDTH;
        // One set more for the end of the code.
        let mut live = Self {
            width,
            before: vec![0; (ins.len() + 1) * width],
        };
        let mut set = [0u64; WIDTH];
        loop {
            let mut changed = false;
            let mut loops = false;
            for pc in (0..ins.len()).rev() {
                set.fill(0);
                live.successors(ins, pc, |to| {
                    loops |= to <= pc;
                    let from = to.min(ins.len()) * width;
                    for (word, more) in set.iter_mut().zip(&live.before[from..]) {
                        *word |= more;
                    }
                });
                transfer(code, pc, &mut Set(&mut set));
                let slot = &mut live.before[pc * width..(pc + 1) * width];
                if slot != set.as_slice() {
                    slot.copy_from_slice(&set);
                    changed = true;
                }
            }
            if !loops || !changed {
                return live;
            }
        }
    }

    fn successors(&self, ins: &[Ins], pc: usize, mut visit: impl FnMut(usize)) {
        let next = &ins[pc];
        match next.op {
            Op::Jmp | Op::TForPrep => visit(jump(next, pc)),
            Op::ForLoop => {
                visit(pc + 1);
                visit(jump(next, pc));
            }
            Op::Eq | Op::Lt | Op::Le | Op::Test | Op::TForLoop => {
                visit(pc + 1);
                visit(pc + 2);
            }
            Op::LoadBool if next.c != 0 => visit(pc + 2),
            Op::Return => {}
            _ => visit(pc + 1),
        }
    }

    /// Whether `reg` is read from the instruction at `pc` on.
    pub(crate) fn at(&self, pc: usize, reg: usize) -> bool {
        (self.before.get(pc * self.width + reg / 64))
            .is_some_and(|word| word >> (reg % 64) & 1 != 0)
    }

    /// Whether `reg` or one above it is read from the instruction at `pc` on.
    pub(super) fn any(&self, pc: usize, reg: usize) -> bool {
        (reg..self.width * 64).any(|reg| self.at(pc, reg))
    }

    /// Whether `reg` is read after the instruction at `pc`, unless that
    /// instruction itself puts something in it.
    pub(crate) fn after(&self, ins: &[Ins], pc: usize, reg: usize) -> bool {
        let mut read = false;
        self.successors(ins, pc, |to| {
            read |= self.at(to.min(ins.len()), reg);
        });
        read
    }

    /// Whether what `reg` holds before the instruction at `pc` is read after it.
    pub(crate) fn keeps(&self, ins: &[Ins], pc: usize, reg: usize) -> bool {
        !written(&ins[pc]).contains(&reg) && self.after(ins, pc, reg)
    }
}

/// The registers the instruction puts something new in.
fn written(ins: &Ins) -> Range<usize> {
    let Ins { op, a, b, c, .. } = *ins;
    match op {
        Op::Move
        | Op::Unm
        | Op::Not
        | Op::LoadK
        | Op::LoadBool
        | Op::GetUpval
        | Op::GetGlobal
        | Op::NewTable
        | Op::GetTable
        | Op::Add
        | Op::Sub
        | Op::Mul
        | Op::Div
        | Op::Pow
        | Op::Concat
        | Op::Closure => a..a + 1,
        Op::LoadNil => a..b + 1,
        Op::SelfOp => a..a + 2,
        // A call uses up everything above it.
        Op::Call | Op::TailCall => a..usize::MAX,
        Op::TForLoop => a + 3..a + 3 + c,
        _ => 0..0,
    }
}

struct Set<'a>(&'a mut [u64]);

impl Set<'_> {
    fn add(&mut self, reg: usize) {
        if let Some(word) = self.0.get_mut(reg / 64) {
            *word |= 1 << (reg % 64);
        }
    }

    fn remove(&mut self, regs: Range<usize>) {
        for reg in regs.start..regs.end.min(self.0.len() * 64) {
            self.0[reg / 64] &= !(1 << (reg % 64));
        }
    }
}

/// From what is read after an instruction to what is read before it.
fn transfer(code: &Code<'_>, pc: usize, set: &mut Set<'_>) {
    let ins = code.ins.as_slice();
    let Ins { op, a, b, c, .. } = ins[pc];
    set.remove(written(&ins[pc]));
    // The end of a list that a call left open.
    let open = || match pc.checked_sub(1).map(|before| ins[before]) {
        Some(call) if matches!(call.op, Op::Call) && call.c == 0 => call.a,
        _ => a,
    };
    let constant_or = |set: &mut Set<'_>, x: usize| {
        if x < MAXSTACK {
            set.add(x);
        }
    };
    match op {
        Op::Move | Op::Unm | Op::Not | Op::Test => set.add(b),
        Op::GetTable | Op::SelfOp => {
            set.add(b);
            constant_or(set, c);
        }
        Op::SetGlobal | Op::SetUpval => set.add(a),
        Op::SetTable => {
            set.add(a);
            constant_or(set, b);
            constant_or(set, c);
        }
        Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow | Op::Eq | Op::Lt | Op::Le => {
            constant_or(set, b);
            constant_or(set, c);
        }
        Op::Concat => (b..=c).for_each(|reg| set.add(reg)),
        Op::Call | Op::TailCall => {
            let last = if b == 0 { open() } else { a + b - 1 };
            (a..=last).for_each(|reg| set.add(reg));
        }
        Op::Return => {
            let end = if b == 0 { open() + 1 } else { a + b - 1 };
            (a..end).for_each(|reg| set.add(reg));
        }
        Op::ForLoop | Op::TForLoop => (a..=a + 2).for_each(|reg| set.add(reg)),
        Op::SetList => (a..=a + ins[pc].bx % 32 + 1).for_each(|reg| set.add(reg)),
        Op::SetListO => (a..=open()).for_each(|reg| set.add(reg)),
        Op::Closure => {
            for (_, reg) in code.captures(pc).iter().filter(|(local, _)| *local) {
                set.add(*reg);
            }
        }
        Op::LoadK
        | Op::LoadBool
        | Op::LoadNil
        | Op::GetUpval
        | Op::GetGlobal
        | Op::NewTable
        | Op::Jmp
        | Op::TForPrep
        | Op::Close
        | Op::Unknown(_) => {}
    }
}
