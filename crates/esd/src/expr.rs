//! Expression bytecode: a stack machine whose operations build a small tree,
//! written out as text in one pass.
use veyveytool_arena::{Arena, ArenaString, ArenaVec};
use veyveytool_formats::reader::{decode_utf16le, find_utf16_nul};

const SMALL_INTS: [&str; 128] = [
    "-64", "-63", "-62", "-61", "-60", "-59", "-58", "-57", "-56", "-55", "-54", "-53", "-52",
    "-51", "-50", "-49", "-48", "-47", "-46", "-45", "-44", "-43", "-42", "-41", "-40", "-39",
    "-38", "-37", "-36", "-35", "-34", "-33", "-32", "-31", "-30", "-29", "-28", "-27", "-26",
    "-25", "-24", "-23", "-22", "-21", "-20", "-19", "-18", "-17", "-16", "-15", "-14", "-13",
    "-12", "-11", "-10", "-9", "-8", "-7", "-6", "-5", "-4", "-3", "-2", "-1", "0", "1", "2", "3",
    "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20",
    "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32", "33", "34", "35", "36",
    "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47", "48", "49", "50", "51", "52",
    "53", "54", "55", "56", "57", "58", "59", "60", "61", "62", "63",
];

const REGS: [&str; 8] = ["r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7"];

const FLAG_HAS_SPACE: u8 = 1;
const FLAG_STARTS_LPAREN: u8 = 2;
const FLAG_ENDS_RPAREN: u8 = 4;

#[derive(Clone, Copy)]
enum ExprKind<'a> {
    Static(&'static str),
    Int(i32),
    Float(f64),
    Str(&'a [u8]),
    Call {
        callee: u32,
        args_start: u32,
        args_len: u8,
    },
    Binary {
        op: &'static str,
        lhs: u32,
        rhs: u32,
    },
    Neg(u32),
    Not(u32),
    Id(u32),
    Store {
        reg: u8,
        val: u32,
    },
    Unknown(u8),
}

#[derive(Clone, Copy)]
struct ExprNode<'a> {
    kind: ExprKind<'a>,
    flags: u8,
    /// How many nodes lie below it at most.
    depth: u8,
}

/// Deeper expressions, which no game has, end in `…`: writing them recurses.
const MAX_DEPTH: u8 = 200;

#[inline]
fn needs_wrap(flags: u8) -> bool {
    (flags & FLAG_HAS_SPACE != 0)
        && !((flags & FLAG_STARTS_LPAREN != 0) && (flags & FLAG_ENDS_RPAREN != 0))
}

/// Text an expression is written to.
pub(crate) trait Text: std::fmt::Write {
    fn push(&mut self, c: char);
    fn push_str(&mut self, s: &str);
    fn text(&self) -> &str;
    fn truncate(&mut self, len: usize);
}

macro_rules! impl_text {
    ($($t:ty),*) => {$(
        impl Text for $t {
            #[inline]
            fn push(&mut self, c: char) {
                self.push(c);
            }
            #[inline]
            fn push_str(&mut self, s: &str) {
                self.push_str(s);
            }
            #[inline]
            fn text(&self) -> &str {
                self.as_str()
            }
            #[inline]
            fn truncate(&mut self, len: usize) {
                self.truncate(len);
            }
        }
    )*};
}

impl_text!(String, ArenaString<'_>);

/// Up to three decimals, without zeros at the end.
#[inline]
fn write_number(out: &mut impl Text, v: f64) {
    if v.fract() == 0.0 && v.abs() < 1e9 {
        let _ = write!(out, "{}", v as i64);
        return;
    }
    let start = out.text().len();
    let _ = write!(out, "{v:.3}");
    let number = &out.text()[start..];
    let kept = number.trim_end_matches('0').trim_end_matches('.').len();
    out.truncate(start + kept);
}

/// The tree under construction. Operands name nodes by index.
struct Builder<'c, 'a> {
    nodes: ArenaVec<'a, ExprNode<'c>>,
    stack: ArenaVec<'a, u32>,
    call_args: ArenaVec<'a, u32>,
}

impl<'c, 'a> Builder<'c, 'a> {
    fn new(arena: &'a Arena, code_len: usize) -> Self {
        Self {
            nodes: arena.vec_with_capacity(code_len.min(64)),
            stack: arena.vec_with_capacity(16),
            call_args: arena.vec_with_capacity(16),
        }
    }

    #[inline]
    fn node(&mut self, kind: ExprKind<'c>, flags: u8) -> u32 {
        let depth = match kind {
            ExprKind::Neg(v) | ExprKind::Not(v) | ExprKind::Id(v) => self.depth(v) + 1,
            ExprKind::Store { val, .. } => self.depth(val) + 1,
            ExprKind::Binary { lhs, rhs, .. } => self.depth(lhs).max(self.depth(rhs)) + 1,
            ExprKind::Call {
                callee,
                args_start,
                args_len,
            } => {
                let args = &self.call_args[args_start as usize..][..args_len as usize];
                let deepest = args.iter().map(|&arg| self.depth(arg)).max();
                self.depth(callee).max(deepest.unwrap_or(0)) + 1
            }
            _ => 0,
        };
        let node = if depth > MAX_DEPTH {
            ExprNode {
                kind: ExprKind::Static("…"),
                flags: 0,
                depth: 0,
            }
        } else {
            ExprNode { kind, flags, depth }
        };
        let id = self.nodes.len() as u32;
        self.nodes.push(node);
        id
    }

    #[inline]
    fn depth(&self, id: u32) -> u8 {
        self.nodes[id as usize].depth
    }

    #[inline]
    fn push(&mut self, kind: ExprKind<'c>, flags: u8) {
        let id = self.node(kind, flags);
        self.stack.push(id);
    }

    /// The top of the stack, or `?` when the code takes more than it pushed.
    #[inline]
    fn pop(&mut self) -> u32 {
        match self.stack.pop() {
            Some(id) => id,
            None => self.node(ExprKind::Static("?"), 0),
        }
    }

    #[inline]
    fn flags(&self, id: u32) -> u8 {
        self.nodes[id as usize].flags
    }

    fn run(&mut self, code: &'c [u8]) {
        let mut i = 0usize;
        while i < code.len() {
            let b = code[i];
            i += 1;
            match b {
                0x00..=0x7F => self.push(ExprKind::Static(SMALL_INTS[b as usize]), 0),
                0x80 => {
                    if let Some(v) = operand(code, &mut i) {
                        self.push(ExprKind::Float(f32::from_le_bytes(v) as f64), 0);
                    }
                }
                0x81 => {
                    if let Some(v) = operand(code, &mut i) {
                        self.push(ExprKind::Float(f64::from_le_bytes(v)), 0);
                    }
                }
                0x82 => {
                    if let Some(v) = operand(code, &mut i) {
                        self.push(ExprKind::Int(i32::from_le_bytes(v)), 0);
                    }
                }
                0x84..=0x8A => self.call((b - 0x84) as usize),
                0x8C | 0x8E..=0x96 | 0x98 | 0x99 => self.binary(b),
                0x8D => {
                    let v = self.pop();
                    let flags = self.flags(v) & (FLAG_HAS_SPACE | FLAG_ENDS_RPAREN);
                    self.push(ExprKind::Neg(v), flags);
                }
                0x9A => {
                    let v = self.pop();
                    let flags = (self.flags(v) & FLAG_HAS_SPACE) | FLAG_ENDS_RPAREN;
                    self.push(ExprKind::Not(v), flags);
                }
                0xA1 => break,
                0xA5 => self.string(code, &mut i),
                0xA6 | 0xB7 => {}
                0xA7..=0xAE => {
                    let val = self.pop();
                    let flags = FLAG_HAS_SPACE | (self.flags(val) & FLAG_ENDS_RPAREN);
                    let reg = b - 0xA7;
                    self.push(ExprKind::Store { reg, val }, flags);
                }
                0xAF..=0xB6 => self.push(ExprKind::Static(REGS[(b - 0xAF) as usize]), 0),
                0xB8 => {
                    let v = self.pop();
                    let flags = (self.flags(v) & FLAG_HAS_SPACE) | FLAG_ENDS_RPAREN;
                    self.push(ExprKind::Id(v), flags);
                }
                0xB9 => self.push(ExprKind::Static("call_result"), 0),
                0xBA => self.push(ExprKind::Static("call_ongoing"), 0),
                other => self.push(ExprKind::Unknown(other), 0),
            }
        }
    }

    /// Call the function id below `n` arguments.
    fn call(&mut self, n: usize) {
        let mut args = [0u32; 6];
        for arg in args[..n].iter_mut().rev() {
            *arg = self.pop();
        }
        let callee = self.pop();
        let args_start = self.call_args.len() as u32;
        let mut has_space = n >= 2 || self.flags(callee) & FLAG_HAS_SPACE != 0;
        for &arg in &args[..n] {
            has_space |= self.flags(arg) & FLAG_HAS_SPACE != 0;
            self.call_args.push(arg);
        }
        self.push(
            ExprKind::Call {
                callee,
                args_start,
                args_len: n as u8,
            },
            FLAG_ENDS_RPAREN | if has_space { FLAG_HAS_SPACE } else { 0 },
        );
    }

    fn binary(&mut self, code: u8) {
        let op = match code {
            0x8C => "+",
            0x8E => "-",
            0x8F => "*",
            0x90 => "/",
            0x91 => "<=",
            0x92 => ">=",
            0x93 => "<",
            0x94 => ">",
            0x95 => "==",
            0x96 => "!=",
            0x98 => "&&",
            _ => "||",
        };
        let rhs = self.pop();
        let lhs = self.pop();
        let (left, right) = (self.flags(lhs), self.flags(rhs));
        let mut flags = FLAG_HAS_SPACE;
        if needs_wrap(left) || left & FLAG_STARTS_LPAREN != 0 {
            flags |= FLAG_STARTS_LPAREN;
        }
        if needs_wrap(right) || right & FLAG_ENDS_RPAREN != 0 {
            flags |= FLAG_ENDS_RPAREN;
        }
        self.push(ExprKind::Binary { op, lhs, rhs }, flags);
    }

    /// UTF-16 text up to its nul, or to the end of the code without one.
    fn string(&mut self, code: &'c [u8], i: &mut usize) {
        let rest = code.get(*i..).unwrap_or_default();
        let (raw, advance) = match find_utf16_nul(rest) {
            Some(end) => (&rest[..end], end + 2),
            None => {
                let even = rest.len() & !1;
                (&rest[..even], even)
            }
        };
        *i += advance;
        let has_space = raw
            .as_chunks::<2>()
            .0
            .iter()
            .any(|c| c[0] == b' ' && c[1] == 0);
        self.push(
            ExprKind::Str(raw),
            if has_space { FLAG_HAS_SPACE } else { 0 },
        );
    }

    fn write<S: Text>(&self, id: u32, out: &mut S) {
        match self.nodes[id as usize].kind {
            ExprKind::Static(s) => out.push_str(s),
            ExprKind::Int(v) => {
                let _ = write!(out, "{v}");
            }
            ExprKind::Float(v) => write_number(out, v),
            ExprKind::Str(raw) => {
                out.push('"');
                out.push_str(&decode_utf16le(raw));
                out.push('"');
            }
            ExprKind::Call {
                callee,
                args_start,
                args_len,
            } => {
                out.push('f');
                self.write(callee, out);
                out.push('(');
                let args = &self.call_args[args_start as usize..][..args_len as usize];
                for (k, &arg) in args.iter().enumerate() {
                    if k > 0 {
                        out.push_str(", ");
                    }
                    self.write(arg, out);
                }
                out.push(')');
            }
            ExprKind::Binary { op, lhs, rhs } => {
                self.write_wrapped(lhs, out);
                out.push(' ');
                out.push_str(op);
                out.push(' ');
                self.write_wrapped(rhs, out);
            }
            ExprKind::Neg(v) => {
                out.push('-');
                self.write(v, out);
            }
            ExprKind::Not(v) => {
                out.push_str("!(");
                self.write(v, out);
                out.push(')');
            }
            ExprKind::Id(v) => {
                out.push_str("id(");
                self.write(v, out);
                out.push(')');
            }
            ExprKind::Store { reg, val } => {
                out.push_str(REGS[reg as usize]);
                out.push_str(" = ");
                self.write(val, out);
            }
            ExprKind::Unknown(b) => {
                let _ = write!(out, "?{b:02x}");
            }
        }
    }

    fn write_wrapped<S: Text>(&self, id: u32, out: &mut S) {
        let wrap = needs_wrap(self.flags(id));
        if wrap {
            out.push('(');
        }
        self.write(id, out);
        if wrap {
            out.push(')');
        }
    }
}

/// The `N` bytes at `i`, which moves past them even when they are cut short.
#[inline]
fn operand<const N: usize>(code: &[u8], i: &mut usize) -> Option<[u8; N]> {
    let bytes = code.get(*i..).and_then(|rest| rest.first_chunk::<N>());
    *i += N;
    bytes.copied()
}

/// Append `code` as text; values left on the stack are joined with `; `.
pub(crate) fn decompile_into<S: Text>(arena: &Arena, code: &[u8], out: &mut S) {
    if code.is_empty() {
        return;
    }
    let mut builder = Builder::new(arena, code.len());
    builder.run(code);
    for (idx, &root) in builder.stack.iter().enumerate() {
        if idx > 0 {
            out.push_str("; ");
        }
        builder.write(root, out);
    }
}
