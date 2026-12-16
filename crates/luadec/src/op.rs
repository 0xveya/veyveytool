//! Lua 5.0 opcodes and instruction fields.
use crate::chunk::Layout;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Move,
    LoadK,
    LoadBool,
    LoadNil,
    GetUpval,
    GetGlobal,
    GetTable,
    SetGlobal,
    SetUpval,
    SetTable,
    NewTable,
    SelfOp,
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Unm,
    Not,
    Concat,
    Jmp,
    Eq,
    Lt,
    Le,
    Test,
    Call,
    TailCall,
    Return,
    ForLoop,
    TForLoop,
    TForPrep,
    SetList,
    SetListO,
    Close,
    Closure,
    Unknown(u32),
}

impl Op {
    #[inline(always)]
    pub(crate) fn from(code: u32) -> Self {
        use Op::*;
        const ALL: [Op; 35] = [
            Move, LoadK, LoadBool, LoadNil, GetUpval, GetGlobal, GetTable, SetGlobal, SetUpval,
            SetTable, NewTable, SelfOp, Add, Sub, Mul, Div, Pow, Unm, Not, Concat, Jmp, Eq, Lt, Le,
            Test, Call, TailCall, Return, ForLoop, TForLoop, TForPrep, SetList, SetListO, Close,
            Closure,
        ];
        ALL.get(code as usize).copied().unwrap_or(Unknown(code))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Ins {
    pub op: Op,
    pub a: usize,
    pub b: usize,
    pub c: usize,
    pub bx: usize,
    pub sbx: i64,
}

/// Registers at or above this index in B/C operands name constants.
pub const MAXSTACK: usize = 250;

/// Precomputed bitmasks and shifts for decoding Lua 5.0 instructions without per-word mask math.
#[derive(Clone, Copy, Debug)]
pub struct Decoder {
    op_mask: u32,
    c_shift: u32,
    c_mask: u32,
    b_shift: u32,
    b_mask: u32,
    a_shift: u32,
    a_mask: u32,
    bx_mask: u32,
    max_sbx: i64,
}

#[inline(always)]
const fn bitmask(bits: u32) -> u32 {
    if bits >= 32 {
        u32::MAX
    } else {
        (1u32 << bits) - 1
    }
}

impl Decoder {
    #[inline]
    pub const fn new(layout: &Layout) -> Self {
        let bx_bits = layout.b.saturating_add(layout.c);
        let bx_mask = bitmask(bx_bits);
        Self {
            op_mask: bitmask(layout.op),
            c_shift: layout.op,
            c_mask: bitmask(layout.c),
            b_shift: layout.op.saturating_add(layout.c),
            b_mask: bitmask(layout.b),
            a_shift: layout.op.saturating_add(layout.c).saturating_add(layout.b),
            a_mask: bitmask(layout.a),
            bx_mask,
            max_sbx: (bx_mask >> 1) as i64,
        }
    }

    #[inline(always)]
    pub(crate) fn fields(&self) -> (u32, u32, u32, u32, u32, u32, u32, u32, u32) {
        (
            self.op_mask,
            self.c_shift,
            self.c_mask,
            self.b_shift,
            self.b_mask,
            self.a_shift,
            self.a_mask,
            self.bx_mask,
            self.max_sbx as u32,
        )
    }

    #[inline(always)]
    pub fn decode(&self, word: u32) -> Ins {
        let op = word & self.op_mask;
        let c = (word >> self.c_shift) & self.c_mask;
        let b = (word >> self.b_shift) & self.b_mask;
        let a = (word >> self.a_shift) & self.a_mask;
        let bx = (word >> self.c_shift) & self.bx_mask;
        Ins {
            op: Op::from(op),
            a: a as usize,
            b: b as usize,
            c: c as usize,
            bx: bx as usize,
            sbx: bx as i64 - self.max_sbx,
        }
    }
}

#[inline(always)]
pub fn decode(word: u32, layout: &Layout) -> Ins {
    Decoder::new(layout).decode(word)
}
