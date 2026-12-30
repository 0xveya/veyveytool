//! Compiled scripts as the Lua they were written in: a syntax tree per
//! function, and its text.
//!
//! Lua 5.0 compiles in one pass and leaves its blocks in order, so the tree is
//! read straight off the code ([`lift`]) instead of off a graph. Compiling the
//! text again gives the same instructions.
use crate::chunk::{self, Chunk};
use anyhow::Result;
use std::ops::Range;
use std::sync::Arc;

pub(crate) mod lift;
pub(crate) mod live;
mod locals;
mod marks;
mod names;
mod print;

pub use marks::{Kind, Mark};
pub use print::{Line, Text};

pub type Name = Arc<str>;
pub type Block = Vec<Stat>;

/// Every function of a chunk, depth first, the chunk itself first: the same
/// order as [`crate::decompile_chunk`].
#[derive(Clone, Debug, PartialEq)]
pub struct Script {
    pub functions: Vec<Function>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    /// Assigned name (`Foo_Activate`, `Goal.Update`) or `function@<line>`.
    pub name: String,
    pub line: i32,
    /// Nesting depth (0 = the chunk itself).
    pub depth: usize,
    /// How many of `locals` are parameters. They come first.
    pub params: usize,
    pub vararg: bool,
    pub locals: Vec<Local>,
    pub upvalues: Vec<Name>,
    pub body: Block,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Local {
    pub name: Name,
    /// Whether the name is the script's own, from its debug info or a
    /// signature every script shares. The others are called by what fills them
    /// or what they are given to, or only have a number.
    pub known: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Nil,
    Bool(bool),
    Number(f64),
    String(Name),
    /// An index into [`Function::locals`].
    Local(usize),
    /// An index into [`Function::upvalues`].
    Upvalue(usize),
    Global(Name),
    /// `object[key]`, written `object.key` for a name.
    Index(Box<(Expr, Expr)>),
    Call(Box<Call>),
    /// Keeps only the first result of a call.
    Paren(Box<Expr>),
    /// An index into [`Script::functions`].
    Function(usize),
    Table(Vec<Field>),
    Unary(Unary, Box<Expr>),
    Binary(Binary, Box<(Expr, Expr)>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    /// What is called, or the object of a method call.
    pub callee: Expr,
    pub method: Option<Name>,
    pub args: Vec<Expr>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    Item(Expr),
    Keyed(Expr, Expr),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unary {
    Minus,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binary {
    Or,
    And,
    Equal,
    Unequal,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Concat,
    Add,
    Subtract,
    Multiply,
    Divide,
    Power,
}

/// A statement and the instructions it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    /// For anything with a block, only what decides about it.
    pub code: Range<usize>,
    pub kind: StatKind,
}

/// A condition and what it leads to.
#[derive(Clone, Debug, PartialEq)]
pub struct Arm {
    /// The instructions of the condition.
    pub code: Range<usize>,
    pub condition: Expr,
    pub body: Block,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StatKind {
    /// `local a, b = …`; no values for a bare declaration.
    Local {
        locals: Vec<usize>,
        values: Vec<Expr>,
    },
    /// `a, b = …`, usually only one of each.
    Assign {
        targets: Vec<Expr>,
        values: Vec<Expr>,
    },
    Call(Expr),
    /// `function target(…) … end`.
    Function {
        target: Expr,
        function: usize,
    },
    LocalFunction {
        local: usize,
        function: usize,
    },
    /// `if`, each `elseif`, and what `else` runs.
    If {
        arms: Vec<Arm>,
        otherwise: Option<Block>,
    },
    While {
        condition: Expr,
        body: Block,
    },
    Repeat {
        body: Block,
        until: Expr,
    },
    NumericFor {
        local: usize,
        start: Expr,
        limit: Expr,
        step: Option<Expr>,
        body: Block,
    },
    GenericFor {
        locals: Vec<usize>,
        values: Vec<Expr>,
        body: Block,
    },
    Do(Block),
    Break,
    Return(Vec<Expr>),
    /// The whole body of a function whose code isn't what a compiler writes,
    /// and why.
    Unread(Name),
}

/// The syntax tree of every function in `data`.
pub fn read(data: &[u8]) -> Result<Script> {
    Ok(lift(&chunk::parse(data)?))
}

/// The syntax tree of every function in `chunk`.
pub fn lift(chunk: &Chunk) -> Script {
    let mut script = lift::script(chunk);
    locals::name(&mut script.functions);
    script
}

#[cfg(test)]
mod tests;
