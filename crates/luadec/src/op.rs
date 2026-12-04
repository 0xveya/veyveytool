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
    fn from(code: u32) -> Self {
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

pub fn decode(word: u32, layout: &Layout) -> Ins {
    let mask = |bits: u32| (1u32 << bits) - 1;
    let op = word & mask(layout.op);
    let c = (word >> layout.op) & mask(layout.c);
    let b = (word >> (layout.op + layout.c)) & mask(layout.b);
    let a = (word >> (layout.op + layout.c + layout.b)) & mask(layout.a);
    let bx = (word >> layout.op) & mask(layout.b + layout.c);
    let max_sbx = (mask(layout.b + layout.c) >> 1) as i64;
    Ins {
        op: Op::from(op),
        a: a as usize,
        b: b as usize,
        c: c as usize,
        bx: bx as usize,
        sbx: bx as i64 - max_sbx,
    }
}
