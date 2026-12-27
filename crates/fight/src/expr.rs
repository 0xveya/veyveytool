//! A parser for the statement and condition texts the decompiler emits
//! (single Lua 5.0 statements and expressions).

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Nil,
    Bool(bool),
    Num(f64),
    Str(String),
    Name(String),
    Index(Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>),
    Method(Box<Expr>, String, Vec<Expr>),
    Bin(Bin, Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Len(Box<Expr>),
    Table(Vec<(Option<Expr>, Expr)>),
    /// Anything the parser does not understand (kept as text).
    Opaque(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bin {
    Or,
    And,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    Concat,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    Assign(Vec<Expr>, Vec<Expr>),
    Call(Expr),
    Return(Vec<Expr>),
    Other(String),
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Name(String),
    Num(f64),
    Str(String),
    Sym(&'static str),
}

const SYMS: [&str; 27] = [
    "...", "==", "~=", "<=", ">=", "..", ".", "::", "<", ">", "=", "+", "-", "*", "/", "%", "^",
    "#", "(", ")", "{", "}", "[", "]", ";", ":", ",",
];

fn lex(s: &str) -> Option<Vec<Tok>> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'-' && b.get(i + 1) == Some(&b'-') {
            break; // comment
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            let st = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push(Tok::Name(s[st..i].to_owned()));
            continue;
        }
        if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let st = i;
            if c == b'0' && matches!(b.get(i + 1), Some(b'x' | b'X')) {
                i += 2;
                while i < b.len() && b[i].is_ascii_hexdigit() {
                    i += 1;
                }
                out.push(Tok::Num(i64::from_str_radix(&s[st + 2..i], 16).ok()? as f64));
                continue;
            }
            while i < b.len()
                && (b[i].is_ascii_digit()
                    || b[i] == b'.'
                    || b[i] == b'e'
                    || b[i] == b'E'
                    || ((b[i] == b'-' || b[i] == b'+') && matches!(b[i - 1], b'e' | b'E')))
            {
                i += 1;
            }
            out.push(Tok::Num(s[st..i].parse().ok()?));
            continue;
        }
        if c == b'"' || c == b'\'' {
            let q = c;
            i += 1;
            let mut v = String::new();
            while i < b.len() && b[i] != q {
                if b[i] == b'\\' && i + 1 < b.len() {
                    i += 1;
                    let ch = s[i..].chars().next()?;
                    v.push(match ch {
                        'n' => '\n',
                        't' => '\t',
                        other => other,
                    });
                    i += ch.len_utf8() - 1;
                } else {
                    let ch = s[i..].chars().next()?;
                    v.push(ch);
                    i += ch.len_utf8() - 1;
                }
                i += 1;
            }
            i += 1;
            out.push(Tok::Str(v));
            continue;
        }
        let sym = SYMS.iter().find(|p| s[i..].starts_with(**p))?;
        out.push(Tok::Sym(sym));
        i += sym.len();
    }
    Some(out)
}

/// Operators, calls and brackets one statement may hold. Each can put its
/// operands one level deeper, and everything that reads the result recurses.
/// No statement in Dark Souls Remastered has more than 40. An unoptimized
/// build needs several kilobytes of stack for each.
const MAX_LINKS: usize = 250;

struct P {
    t: Vec<Tok>,
    i: usize,
    links: usize,
}

impl P {
    fn new(t: Vec<Tok>) -> Self {
        Self { t, i: 0, links: 0 }
    }
    fn link(&mut self) -> Option<()> {
        self.links += 1;
        (self.links <= MAX_LINKS).then_some(())
    }
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn sym(&self, s: &str) -> bool {
        matches!(self.peek(), Some(Tok::Sym(x)) if *x == s)
    }
    fn kw(&self, s: &str) -> bool {
        matches!(self.peek(), Some(Tok::Name(x)) if x == s)
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.sym(s) || self.kw(s) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, s: &str) -> Option<()> {
        self.eat(s).then_some(())
    }

    fn binop(&self) -> Option<(Bin, u8, u8)> {
        // (op, left priority, right priority) as in the Lua 5.0 grammar.
        Some(match self.peek()? {
            Tok::Name(n) if n == "or" => (Bin::Or, 1, 1),
            Tok::Name(n) if n == "and" => (Bin::And, 2, 2),
            Tok::Sym("<") => (Bin::Lt, 3, 3),
            Tok::Sym("<=") => (Bin::Le, 3, 3),
            Tok::Sym(">") => (Bin::Gt, 3, 3),
            Tok::Sym(">=") => (Bin::Ge, 3, 3),
            Tok::Sym("==") => (Bin::Eq, 3, 3),
            Tok::Sym("~=") => (Bin::Ne, 3, 3),
            Tok::Sym("..") => (Bin::Concat, 5, 4),
            Tok::Sym("+") => (Bin::Add, 6, 6),
            Tok::Sym("-") => (Bin::Sub, 6, 6),
            Tok::Sym("*") => (Bin::Mul, 7, 7),
            Tok::Sym("/") => (Bin::Div, 7, 7),
            Tok::Sym("%") => (Bin::Mod, 7, 7),
            Tok::Sym("^") => (Bin::Pow, 10, 9),
            _ => return None,
        })
    }

    fn expr(&mut self, limit: u8) -> Option<Expr> {
        let mut left = if self.eat("not") {
            self.link()?;
            Expr::Not(Box::new(self.expr(8)?))
        } else if self.eat("-") {
            self.link()?;
            Expr::Neg(Box::new(self.expr(8)?))
        } else if self.eat("#") {
            self.link()?;
            Expr::Len(Box::new(self.expr(8)?))
        } else {
            self.simple()?
        };
        while let Some((op, lp, rp)) = self.binop() {
            if lp <= limit {
                break;
            }
            self.i += 1;
            self.link()?;
            let right = self.expr(rp)?;
            left = Expr::Bin(op, Box::new(left), Box::new(right));
        }
        Some(left)
    }

    fn simple(&mut self) -> Option<Expr> {
        match self.peek()?.clone() {
            Tok::Num(n) => {
                self.i += 1;
                Some(Expr::Num(n))
            }
            Tok::Str(s) => {
                self.i += 1;
                Some(Expr::Str(s))
            }
            Tok::Name(n) if n == "nil" => {
                self.i += 1;
                Some(Expr::Nil)
            }
            Tok::Name(n) if n == "true" || n == "false" => {
                self.i += 1;
                Some(Expr::Bool(n == "true"))
            }
            _ => self.suffixed(),
        }
    }

    fn table(&mut self) -> Option<Expr> {
        self.link()?;
        self.expect("{")?;
        let mut fields = Vec::new();
        while !self.sym("}") {
            if self.eat("[") {
                let k = self.expr(0)?;
                self.expect("]")?;
                self.expect("=")?;
                fields.push((Some(k), self.expr(0)?));
            } else if matches!(self.peek(), Some(Tok::Name(_)))
                && matches!(self.t.get(self.i + 1), Some(Tok::Sym("=")))
            {
                let Some(Tok::Name(n)) = self.peek().cloned() else {
                    return None;
                };
                self.i += 2;
                fields.push((Some(Expr::Str(n)), self.expr(0)?));
            } else {
                fields.push((None, self.expr(0)?));
            }
            if !self.eat(",") && !self.eat(";") {
                break;
            }
        }
        self.expect("}")?;
        Some(Expr::Table(fields))
    }

    fn args(&mut self) -> Option<Vec<Expr>> {
        if let Some(Tok::Str(s)) = self.peek().cloned() {
            self.i += 1;
            return Some(vec![Expr::Str(s)]);
        }
        if self.sym("{") {
            return Some(vec![self.table()?]);
        }
        self.expect("(")?;
        let mut out = Vec::new();
        while !self.sym(")") {
            out.push(self.expr(0)?);
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        Some(out)
    }

    fn suffixed(&mut self) -> Option<Expr> {
        let mut e = match self.peek()?.clone() {
            Tok::Sym("{") => self.table()?,
            Tok::Name(n) => {
                self.i += 1;
                Expr::Name(n)
            }
            Tok::Sym("(") => {
                self.i += 1;
                self.link()?;
                let e = self.expr(0)?;
                self.expect(")")?;
                e
            }
            _ => return None,
        };
        loop {
            if self.eat(".") {
                self.link()?;
                let Some(Tok::Name(n)) = self.peek().cloned() else {
                    return None;
                };
                self.i += 1;
                e = Expr::Index(Box::new(e), Box::new(Expr::Str(n)));
            } else if self.sym("[") {
                self.i += 1;
                self.link()?;
                let k = self.expr(0)?;
                self.expect("]")?;
                e = Expr::Index(Box::new(e), Box::new(k));
            } else if self.eat(":") {
                self.link()?;
                let Some(Tok::Name(n)) = self.peek().cloned() else {
                    return None;
                };
                self.i += 1;
                let args = self.args()?;
                e = Expr::Method(Box::new(e), n, args);
            } else if self.sym("(") || self.sym("{") || matches!(self.peek(), Some(Tok::Str(_))) {
                self.link()?;
                let args = self.args()?;
                e = Expr::Call(Box::new(e), args);
            } else {
                return Some(e);
            }
        }
    }
}

pub fn expr(text: &str) -> Expr {
    lex(text)
        .and_then(|t| {
            let mut p = P::new(t);
            let e = p.expr(0)?;
            (p.i == p.t.len()).then_some(e)
        })
        .unwrap_or_else(|| Expr::Opaque(text.to_owned()))
}

pub fn stmt(text: &str) -> Stmt {
    let t = text.trim();
    if t.starts_with("function ") || t.contains('…') {
        return Stmt::Other(t.to_owned());
    }
    let parsed = lex(t).and_then(|toks| {
        let mut p = P::new(toks);
        let local = p.eat("local");
        if p.eat("return") {
            let mut out = Vec::new();
            while p.i < p.t.len() {
                out.push(p.expr(0)?);
                if !p.eat(",") {
                    break;
                }
            }
            return (p.i == p.t.len()).then_some(Stmt::Return(out));
        }
        let mut targets = vec![p.suffixed()?];
        while p.eat(",") {
            targets.push(p.suffixed()?);
        }
        if p.eat("=") {
            let mut values = vec![p.expr(0)?];
            while p.eat(",") {
                values.push(p.expr(0)?);
            }
            return (p.i == p.t.len()).then_some(Stmt::Assign(targets, values));
        }
        if local {
            let n = targets.len();
            return Some(Stmt::Assign(targets, vec![Expr::Nil; n]));
        }
        (p.i == p.t.len() && targets.len() == 1).then(|| Stmt::Call(targets.remove(0)))
    });
    parsed.unwrap_or_else(|| Stmt::Other(t.to_owned()))
}

impl Expr {
    /// Lua-ish text of the expression.
    pub fn text(&self) -> String {
        match self {
            Expr::Nil => "nil".into(),
            Expr::Bool(b) => b.to_string(),
            Expr::Num(n) => num(*n),
            Expr::Str(s) => format!("{s:?}"),
            Expr::Name(n) => n.clone(),
            Expr::Index(t, k) => match &**k {
                Expr::Str(s) => format!("{}.{s}", t.text()),
                k => format!("{}[{}]", t.text(), k.text()),
            },
            Expr::Call(f, a) => format!("{}({})", f.text(), list(a)),
            Expr::Method(o, m, a) => format!("{}:{m}({})", o.text(), list(a)),
            Expr::Bin(op, a, b) => format!("{} {} {}", a.text(), op.text(), b.text()),
            Expr::Not(e) => format!("not {}", e.text()),
            Expr::Neg(e) => format!("-{}", e.text()),
            Expr::Len(e) => format!("#{}", e.text()),
            Expr::Table(f) => format!("{{{}}}", f.len()),
            Expr::Opaque(s) => s.clone(),
        }
    }
}

impl Bin {
    pub fn text(self) -> &'static str {
        match self {
            Bin::Or => "or",
            Bin::And => "and",
            Bin::Lt => "<",
            Bin::Le => "<=",
            Bin::Gt => ">",
            Bin::Ge => ">=",
            Bin::Eq => "==",
            Bin::Ne => "~=",
            Bin::Concat => "..",
            Bin::Add => "+",
            Bin::Sub => "-",
            Bin::Mul => "*",
            Bin::Div => "/",
            Bin::Mod => "%",
            Bin::Pow => "^",
        }
    }
}

pub fn num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{}", (n * 1000.0).round() / 1000.0)
    }
}

fn list(a: &[Expr]) -> String {
    a.iter().map(Expr::text).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        assert_eq!(
            stmt("local targetDist = ai:GetDist(TARGET_ENE_0)"),
            Stmt::Assign(
                vec![Expr::Name("targetDist".into())],
                vec![Expr::Method(
                    Box::new(Expr::Name("ai".into())),
                    "GetDist".into(),
                    vec![Expr::Name("TARGET_ENE_0".into())]
                )]
            )
        );
        assert!(matches!(stmt("R3[5] = 20"), Stmt::Assign(..)));
        assert!(matches!(
            stmt("goal:AddSubGoal(GOAL_COMMON_Attack, 10, 3000, TARGET_ENE_0, DIST_Middle, 0)"),
            Stmt::Call(Expr::Method(..))
        ));
        assert!(matches!(expr("8 <= targetDist"), Expr::Bin(Bin::Le, ..)));
        assert!(matches!(
            expr("arg1:HasSpecialEffectId(TARGET_SELF, 14547) == false"),
            Expr::Bin(Bin::Eq, ..)
        ));
        assert!(matches!(expr("a and not b or c"), Expr::Bin(Bin::Or, ..)));
        assert!(matches!(stmt("return GetWellSpace_Odds"), Stmt::Return(_)));
        assert!(matches!(
            stmt("Goal.Update = table.getn(list)"),
            Stmt::Assign(..)
        ));
        assert_eq!(
            expr("16.8 - x:F(TARGET_SELF) + 1").text(),
            "16.8 - x:F(TARGET_SELF) + 1"
        );
    }

    #[test]
    fn endless_nesting_stays_text() {
        for (open, close) in [
            ("not ", ""),
            ("- ", ""),
            ("(", ")"),
            ("{", "}"),
            ("x + ", ""),
        ] {
            let nested = |times| format!("{}x{}", open.repeat(times), close.repeat(times));
            assert!(!matches!(expr(&nested(100)), Expr::Opaque(_)), "{open}");
            assert!(matches!(expr(&nested(100_000)), Expr::Opaque(_)), "{open}");
        }
        for suffix in [".y", "[1]", "()", ":f()"] {
            let text = format!("x{}", suffix.repeat(100_000));
            assert!(matches!(expr(&text), Expr::Opaque(_)), "{suffix}");
        }
    }
}
