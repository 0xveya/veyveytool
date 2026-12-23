//! Expression bytecode: a stack machine whose operations build a small tree,
//! written out as text in one pass.
use std::fmt::Write as _;
use veyveytool_arena::{Arena, ArenaVec};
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
}

#[inline]
fn needs_wrap(flags: u8) -> bool {
    (flags & FLAG_HAS_SPACE != 0)
        && !((flags & FLAG_STARTS_LPAREN != 0) && (flags & FLAG_ENDS_RPAREN != 0))
}

#[inline]
fn write_trim_string(out: &mut String, v: f64) {
    if v.fract() == 0.0 && v.abs() < 1e9 {
        let _ = write!(out, "{}", v as i64);
    } else {
        let start = out.len();
        let _ = write!(out, "{v:.3}");
        while out.len() > start && out.as_bytes()[out.len() - 1] == b'0' {
            out.pop();
        }
        while out.len() > start && out.as_bytes()[out.len() - 1] == b'.' {
            out.pop();
        }
    }
}

#[inline]
fn write_trim_vec(out: &mut ArenaVec<'_, u8>, v: f64) {
    if v.fract() == 0.0 && v.abs() < 1e9 {
        let mut tmp = [0u8; 32];
        let mut cursor = StackFmt {
            buf: &mut tmp,
            len: 0,
        };
        let _ = write!(cursor, "{}", v as i64);
        out.extend_from_slice(&cursor.buf[..cursor.len]);
    } else {
        let mut tmp = [0u8; 64];
        let mut cursor = StackFmt {
            buf: &mut tmp,
            len: 0,
        };
        let _ = write!(cursor, "{v:.3}");
        let mut end = cursor.len;
        while end > 0 && cursor.buf[end - 1] == b'0' {
            end -= 1;
        }
        while end > 0 && cursor.buf[end - 1] == b'.' {
            end -= 1;
        }
        out.extend_from_slice(&cursor.buf[..end]);
    }
}

struct StackFmt<'a> {
    buf: &'a mut [u8],
    len: usize,
}

impl std::fmt::Write for StackFmt<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let bytes = s.as_bytes();
        let take = bytes.len().min(self.buf.len() - self.len);
        self.buf[self.len..self.len + take].copy_from_slice(&bytes[..take]);
        self.len += take;
        Ok(())
    }
}

pub(crate) struct ArenaUtf8<'a>(ArenaVec<'a, u8>);

impl<'a> ArenaUtf8<'a> {
    #[inline]
    pub(crate) fn with_capacity(cap: usize, arena: &'a Arena) -> Self {
        Self(arena.vec_with_capacity(cap))
    }
    #[inline]
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    #[inline]
    pub(crate) fn truncate(&mut self, len: usize) {
        self.0.truncate(len);
    }
    #[inline]
    pub(crate) fn push_str(&mut self, s: &str) {
        self.0.extend_from_slice(s.as_bytes());
    }
    #[inline]
    pub(crate) fn as_str(&self) -> &str {
        // SAFETY: only valid UTF-8 strings and chars are appended and truncation happens on UTF-8 boundaries.
        unsafe { std::str::from_utf8_unchecked(&self.0) }
    }
}

impl std::fmt::Write for ArenaUtf8<'_> {
    #[inline]
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.push_str(s);
        Ok(())
    }
}

pub(crate) trait StrSink: std::fmt::Write {
    fn push_str_sink(&mut self, s: &str);
    fn push_char_sink(&mut self, c: char);
    fn write_trimmed_f64(&mut self, v: f64);
}

impl StrSink for String {
    #[inline]
    fn push_str_sink(&mut self, s: &str) {
        self.push_str(s);
    }
    #[inline]
    fn push_char_sink(&mut self, c: char) {
        self.push(c);
    }
    #[inline]
    fn write_trimmed_f64(&mut self, v: f64) {
        write_trim_string(self, v);
    }
}

impl StrSink for ArenaUtf8<'_> {
    #[inline]
    fn push_str_sink(&mut self, s: &str) {
        self.push_str(s);
    }
    #[inline]
    fn push_char_sink(&mut self, c: char) {
        let mut buf = [0u8; 4];
        self.push_str(c.encode_utf8(&mut buf));
    }
    #[inline]
    fn write_trimmed_f64(&mut self, v: f64) {
        write_trim_vec(&mut self.0, v);
    }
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
        let id = self.nodes.len() as u32;
        self.nodes.push(ExprNode { kind, flags });
        id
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

    fn write<S: StrSink>(&self, id: u32, out: &mut S) {
        match self.nodes[id as usize].kind {
            ExprKind::Static(s) => out.push_str_sink(s),
            ExprKind::Int(v) => {
                let _ = write!(out, "{v}");
            }
            ExprKind::Float(v) => out.write_trimmed_f64(v),
            ExprKind::Str(raw) => {
                out.push_char_sink('"');
                out.push_str_sink(&decode_utf16le(raw));
                out.push_char_sink('"');
            }
            ExprKind::Call {
                callee,
                args_start,
                args_len,
            } => {
                out.push_char_sink('f');
                self.write(callee, out);
                out.push_char_sink('(');
                let args = &self.call_args[args_start as usize..][..args_len as usize];
                for (k, &arg) in args.iter().enumerate() {
                    if k > 0 {
                        out.push_str_sink(", ");
                    }
                    self.write(arg, out);
                }
                out.push_char_sink(')');
            }
            ExprKind::Binary { op, lhs, rhs } => {
                self.write_wrapped(lhs, out);
                out.push_char_sink(' ');
                out.push_str_sink(op);
                out.push_char_sink(' ');
                self.write_wrapped(rhs, out);
            }
            ExprKind::Neg(v) => {
                out.push_char_sink('-');
                self.write(v, out);
            }
            ExprKind::Not(v) => {
                out.push_str_sink("!(");
                self.write(v, out);
                out.push_char_sink(')');
            }
            ExprKind::Id(v) => {
                out.push_str_sink("id(");
                self.write(v, out);
                out.push_char_sink(')');
            }
            ExprKind::Store { reg, val } => {
                out.push_str_sink(REGS[reg as usize]);
                out.push_str_sink(" = ");
                self.write(val, out);
            }
            ExprKind::Unknown(b) => {
                let _ = write!(out, "?{b:02x}");
            }
        }
    }

    fn write_wrapped<S: StrSink>(&self, id: u32, out: &mut S) {
        let wrap = needs_wrap(self.flags(id));
        if wrap {
            out.push_char_sink('(');
        }
        self.write(id, out);
        if wrap {
            out.push_char_sink(')');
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
pub(crate) fn decompile_into<S: StrSink>(arena: &Arena, code: &[u8], out: &mut S) {
    if code.is_empty() {
        return;
    }
    let mut builder = Builder::new(arena, code.len());
    builder.run(code);
    for (idx, &root) in builder.stack.iter().enumerate() {
        if idx > 0 {
            out.push_str_sink("; ");
        }
        builder.write(root, out);
    }
}
