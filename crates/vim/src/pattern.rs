//! Vim's patterns as patterns of the `regex` crate.
use regex::{Regex, RegexBuilder};
use std::iter::Peekable;
use std::str::Chars;

/// How much has a meaning without a backslash.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Magic {
    None,
    Some,
    All,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Case {
    pub ignore: bool,
    /// A capital in the pattern makes case matter.
    pub smart: bool,
}

pub fn compile(pattern: &str, case: Case) -> Result<Regex, String> {
    let mut ignore = case.ignore;
    if case.smart && has_capital(pattern) {
        ignore = false;
    }
    let mut reader = Reader {
        chars: pattern.chars().peekable(),
        magic: Magic::Some,
        out: String::new(),
        ignore: None,
    };
    reader.read()?;
    RegexBuilder::new(&reader.out)
        .multi_line(true)
        .case_insensitive(reader.ignore.unwrap_or(ignore))
        .size_limit(1 << 20)
        .build()
        .map_err(|_| format!("Can't search for {pattern}"))
}

fn has_capital(pattern: &str) -> bool {
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if c.is_uppercase() {
            return true;
        }
    }
    false
}

struct Reader<'a> {
    chars: Peekable<Chars<'a>>,
    magic: Magic,
    out: String,
    ignore: Option<bool>,
}

impl Reader<'_> {
    fn read(&mut self) -> Result<(), String> {
        // `^` and `*` mean something else at the start of a branch.
        let mut is_start = true;
        while let Some(c) = self.chars.next() {
            let (c, is_escaped) = if c == '\\' {
                let Some(c) = self.chars.next() else {
                    return Err("Nothing after the \\".into());
                };
                (c, true)
            } else {
                (c, false)
            };
            is_start = self.one(c, is_escaped, is_start)?;
        }
        Ok(())
    }

    /// Whether `c` has its meaning, which some need a backslash for.
    fn means(&self, c: char, is_escaped: bool) -> bool {
        let from = match c {
            '^' | '$' => Magic::None,
            '.' | '*' | '[' | '~' => Magic::Some,
            _ => Magic::All,
        };
        (self.magic >= from) != is_escaped
    }

    /// Returns whether a branch starts after it.
    fn one(&mut self, c: char, is_escaped: bool, is_start: bool) -> Result<bool, String> {
        if c.is_ascii_alphanumeric() {
            if is_escaped {
                return self
                    .letter(c)
                    .map(|()| is_start && matches!(c, 'v' | 'V' | 'c' | 'C'));
            }
            self.out.push(c);
            return Ok(false);
        }
        if !self.means(c, is_escaped) {
            self.literal(c);
            return Ok(false);
        }
        match c {
            '^' if is_start => self.out.push('^'),
            '$' if self.is_end() => self.out.push('$'),
            '.' => self.out.push('.'),
            '*' if !is_start => self.out.push('*'),
            '[' => self.collection()?,
            '(' => {
                self.out.push('(');
                return Ok(true);
            }
            '%' if self.chars.peek() == Some(&'(') => {
                self.chars.next();
                self.out.push_str("(?:");
                return Ok(true);
            }
            '%' if self.magic != Magic::All && self.chars.peek() == Some(&'\\') => {
                return Err("\\% isn't supported".into());
            }
            ')' => self.out.push(')'),
            '|' => {
                self.out.push('|');
                return Ok(true);
            }
            '+' => self.out.push('+'),
            '=' | '?' => self.out.push('?'),
            '{' => self.times()?,
            '<' => self.out.push_str(r"\b{start}"),
            '>' => self.out.push_str(r"\b{end}"),
            '@' | '&' | '%' | '~' => return Err(format!("{c} isn't supported in a search")),
            c => self.literal(c),
        }
        Ok(false)
    }

    fn is_end(&self) -> bool {
        let mut rest = self.chars.clone();
        match rest.next() {
            None => true,
            Some('\\') => matches!(rest.next(), Some('|' | ')' | 'n')),
            Some('|' | ')') => self.magic == Magic::All,
            _ => false,
        }
    }

    fn literal(&mut self, c: char) {
        self.out
            .push_str(&regex::escape(c.encode_utf8(&mut [0; 4])));
    }

    /// A letter or digit after a backslash.
    fn letter(&mut self, c: char) -> Result<(), String> {
        self.out.push_str(match c {
            'v' => {
                self.magic = Magic::All;
                ""
            }
            'm' => {
                self.magic = Magic::Some;
                ""
            }
            'M' | 'V' => {
                self.magic = Magic::None;
                ""
            }
            'c' | 'C' => {
                self.ignore = Some(c == 'c');
                ""
            }
            's' => r"[ \t]",
            'S' => r"[^ \t\n]",
            'd' => "[0-9]",
            'D' => r"[^0-9\n]",
            'w' => "[0-9A-Za-z_]",
            'W' => r"[^0-9A-Za-z_\n]",
            'h' => "[A-Za-z_]",
            'H' => r"[^A-Za-z_\n]",
            'a' => "[A-Za-z]",
            'A' => r"[^A-Za-z\n]",
            'l' => "[a-z]",
            'L' => r"[^a-z\n]",
            'u' => "[A-Z]",
            'U' => r"[^A-Z\n]",
            'x' => "[0-9A-Fa-f]",
            'X' => r"[^0-9A-Fa-f\n]",
            'k' | 'i' => r"[\p{Alphabetic}0-9_]",
            'n' | 'r' => r"\n",
            't' => r"\t",
            'e' => r"\x1b",
            c => return Err(format!("\\{c} isn't supported in a search")),
        });
        Ok(())
    }

    /// `{2,5}`, with `-` for as few as possible.
    fn times(&mut self) -> Result<(), String> {
        let mut inner = String::new();
        loop {
            match self.chars.next() {
                Some('\\') => {}
                Some('}') => break,
                Some(c) if c.is_ascii_digit() || matches!(c, ',' | '-') => inner.push(c),
                _ => return Err("{ isn't closed".into()),
            }
        }
        let (range, few) = match inner.strip_prefix('-') {
            Some(range) => (range, "?"),
            None => (inner.as_str(), ""),
        };
        let range = match range {
            "" | "," => "*".to_owned(),
            range => match range.strip_prefix(',') {
                Some(most) => format!("{{0,{most}}}"),
                None => format!("{{{range}}}"),
            },
        };
        self.out.push_str(&range);
        self.out.push_str(few);
        Ok(())
    }

    fn collection(&mut self) -> Result<(), String> {
        // Without an end it's only a bracket.
        let rest: String = self.chars.clone().collect();
        let body = rest.strip_prefix('^').unwrap_or(&rest);
        if !body.chars().skip(1).any(|c| c == ']') {
            self.literal('[');
            return Ok(());
        }
        self.out.push('[');
        if self.chars.next_if_eq(&'^').is_some() {
            self.out.push_str(r"^\n");
        }
        let mut is_first = true;
        while let Some(c) = self.chars.next() {
            match c {
                ']' if !is_first => {
                    self.out.push(']');
                    return Ok(());
                }
                '[' if self.chars.peek() == Some(&':') => {
                    self.out.push('[');
                    for c in self.chars.by_ref() {
                        self.out.push(c);
                        if c == ']' {
                            break;
                        }
                    }
                }
                '\\' => match self.chars.next() {
                    Some('n') => self.out.push_str(r"\n"),
                    Some('t') => self.out.push_str(r"\t"),
                    Some('e') => self.out.push_str(r"\x1b"),
                    Some(c @ (']' | '\\' | '^' | '-')) => {
                        self.out.push('\\');
                        self.out.push(c);
                    }
                    Some(c) => {
                        self.out.push_str(r"\\");
                        self.literal(c);
                    }
                    None => break,
                },
                '-' if !is_first && self.chars.peek() != Some(&']') => self.out.push('-'),
                '[' | ']' | '&' | '~' | '-' | '^' => {
                    self.out.push('\\');
                    self.out.push(c);
                }
                c => self.out.push(c),
            }
            is_first = false;
        }
        Err("[ isn't closed".into())
    }
}
