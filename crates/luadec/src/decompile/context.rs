use super::sim::{Blocks, Sim, Slot};
use super::*;
use crate::op::MAXSTACK;
use anyhow::ensure;

#[inline]
pub(super) fn is_ident(s: &str) -> bool {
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
pub(super) fn looks_numeric(s: &str) -> bool {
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
pub(super) fn constant(c: &Constant) -> String {
    match c {
        Constant::Nil => "nil".into(),
        Constant::Bool(true) => "true".into(),
        Constant::Bool(false) => "false".into(),
        Constant::Number(n) => number(*n),
        Constant::String(s) => format!("{s:?}"),
    }
}

#[inline]
pub(super) fn paren((text, prec): (String, u8), min: u8) -> String {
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
    pub(super) fn new(f: &'a Function, decoder: Decoder, arena: &'arena Arena) -> Self {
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
    pub(super) fn local_at(&self, reg: usize, pc: usize) -> Option<&str> {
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
    pub(super) fn declared_at(&self, reg: usize, pc: usize) -> bool {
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
    pub(super) fn string_const(&self, x: usize) -> Option<&'a str> {
        match self.f.constants.get(x.checked_sub(MAXSTACK)?)? {
            Constant::String(s) => Some(s),
            _ => None,
        }
    }

    /// Instructions consumed by a CLOSURE for its upvalues.
    #[inline]
    pub(super) fn closure_tail(&self, ins: &CompactIns) -> usize {
        self.f
            .functions
            .get(ins.bx as usize)
            .map_or(0, |f| f.upvalue_count as usize)
    }

    /// Successors of the block-ending instruction at `pc`, or `None` if the
    /// instruction does not end a block. Returns (successors, block end).
    #[inline]
    pub(super) fn flow(&self, pc: usize) -> Option<(SmallSucc<usize>, usize)> {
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
    pub(super) fn read_later(&self, reg: usize, pc: usize) -> bool {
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

    pub(super) fn graph(
        &self,
        text: &Budget,
        arena: &'arena Arena,
    ) -> Result<(Graph, HashMap<usize, String>)> {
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
                blocks: Blocks(&starts),
                names: &mut names,
                values: &mut values,
                text,
                arena,
            };
            let exit = sim.run(start, end);
            let mut stmts = sim.stmts;
            ensure!(text.left() > 0, "the script unfolds into too much text");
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
        Ok((Graph { blocks }, names))
    }
}
