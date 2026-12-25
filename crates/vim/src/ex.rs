//! Lines after `:`.
use crate::{Ask, Does, MapMode, Mapping, Vim, key::Key, parse::Op, register::Clipboard, text::*};
use regex::Captures;

/// What `&` and `:s` without a pattern do again.
#[derive(Clone)]
pub struct Substitute {
    pattern: String,
    with: String,
}

/// Lines, both in it.
type Lines = (usize, usize);

impl Vim {
    pub(crate) fn ex(&mut self, line: &str, clipboard: &mut dyn Clipboard) -> Option<()> {
        self.leave_visual();
        let mut rest = line.trim_start_matches([' ', ':']);
        let lines = match self.range(&mut rest) {
            Ok(lines) => lines,
            Err(why) => return self.refuse(why),
        };
        let rest = rest.trim_start();
        let len = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let len = if len == 0 {
            rest.chars().next().map_or(0, char::len_utf8)
        } else {
            len
        };
        // A pattern may follow without a space: `:sno`, but `:s/a/b/`.
        let (name, args) = rest.split_at(len);
        let is_mark = name.len() == 2 && name.starts_with('k');
        if is_mark {
            return self.command("k", &name[1..], lines, clipboard);
        }
        self.command(name, args, lines, clipboard)
    }

    /// `:nnoremap a b` and the like. False if it's another command.
    fn map_line(&mut self, name: &str, args: &str) -> bool {
        use MapMode::{Insert, Normal, Operator, Visual};
        let kinds = [("noremap", false), ("unmap", false), ("map", true)];
        let found = kinds.iter().find_map(|(end, is_remap)| {
            let modes: &[MapMode] = match name.strip_suffix(end)? {
                "" => &[Normal, Visual, Operator],
                "n" => &[Normal],
                "v" | "x" => &[Visual],
                "i" => &[Insert],
                "o" => &[Operator],
                _ => return None,
            };
            Some((modes, *end == "unmap", *is_remap))
        });
        let Some((modes, is_unmap, is_remap)) = found else {
            return false;
        };
        let args = args.trim_start();
        let (from, to) = args.split_once(' ').unwrap_or((args, ""));
        let from = self.keymap.keys(from);
        let keys = self.keymap.keys(to.trim_start());
        for mode in modes {
            if is_unmap {
                self.keymap.remove(*mode, &from);
            } else {
                let does = Does::Keys {
                    keys: keys.clone(),
                    is_remap,
                };
                self.keymap.set(Mapping {
                    mode: *mode,
                    from: from.clone(),
                    does,
                });
            }
        }
        true
    }

    fn refuse(&mut self, why: impl Into<String>) -> Option<()> {
        self.message = Some(why.into());
        None
    }

    fn command(
        &mut self,
        name: &str,
        args: &str,
        lines: Option<Lines>,
        clipboard: &mut dyn Clipboard,
    ) -> Option<()> {
        let here = line_of(&self.text, self.cursor);
        let (first, last) = lines.unwrap_or((here, here));
        let arg = args.trim();
        let register = arg.chars().next().filter(|c| !c.is_ascii_digit());
        if self.map_line(name, args) {
            return Some(());
        }
        match name {
            "" => {
                self.cursor = first_word(&self.text, start_of(&self.text, last));
                self.marks.insert('\'', start_of(&self.text, here));
            }
            "w" | "write" | "up" | "update" => self.asks.push(Ask::Save),
            "q" | "quit" => self.asks.push(Ask::Close),
            "wq" | "x" | "xit" | "exit" => self.asks.extend([Ask::Save, Ask::Close]),
            "d" | "delete" | "y" | "yank" => {
                let op = if name.starts_with('d') {
                    Op::Delete
                } else {
                    Op::Yank
                };
                let area = self.whole(first, last);
                let at = self.cursor;
                self.operate(op, &area, register, 1, clipboard);
                if op == Op::Yank {
                    self.cursor = at;
                }
            }
            ">" | "<" => {
                let more = args.chars().take_while(|c| name.starts_with(*c)).count();
                let area = self.whole(first, last);
                self.shift(&area, name == ">", more + 1);
                self.cursor = first_word(&self.text, start_of(&self.text, last));
            }
            "j" | "join" => {
                let end = last_line(&self.text);
                if first == end {
                    return self.refuse("There's no line after it");
                }
                let last = if first == last { last + 1 } else { last };
                self.cursor = start_of(&self.text, first);
                let last = last.min(last_line(&self.text));
                self.join_lines(first, last, !args.starts_with('!'));
                self.cursor = first_word(&self.text, start_of(&self.text, first));
            }
            "m" | "move" | "t" | "co" | "copy" => {
                self.carry(name.starts_with('m'), arg, (first, last))?
            }
            "pu" | "put" => {
                self.cursor = start_of(&self.text, last);
                let before = arg.starts_with('!');
                let name = arg.trim_start_matches(['!', ' ']).chars().next();
                self.put(name, before, false, 1, clipboard)?;
            }
            "s" | "substitute" => self.substitute(args, (first, last))?,
            "&" => self.substitute("", (first, last))?,
            "g" | "global" | "v" | "vglobal" => {
                let is_not = name.starts_with('v') || args.starts_with('!');
                let lines = lines.unwrap_or((0, last_line(&self.text)));
                let args = args.strip_prefix('!').unwrap_or(args);
                self.global(args, is_not, lines, clipboard)?;
            }
            "norm" | "normal" => {
                let keys = args.trim_start_matches('!');
                let keys = keys.strip_prefix(' ').unwrap_or(keys).to_owned();
                let marks = self.line_marks(lines.map_or(first..first + 1, |l| l.0..l.1 + 1));
                let is_ranged = lines.is_some();
                self.on_lines(marks, |vim| {
                    if !is_ranged {
                        vim.cursor = vim.kept_cursor;
                    }
                    vim.type_keys(&keys, clipboard);
                });
            }
            "k" | "ma" | "mark" => {
                let at = start_of(&self.text, last);
                self.marks.insert(arg.chars().next()?, at);
            }
            "u" | "undo" => self.step_back(1)?,
            "red" | "redo" => self.step_forward(1)?,
            "noh" | "nohlsearch" => self.hides_found = true,
            "se" | "set" => match arg {
                "ic" | "ignorecase" => self.options.ignore_case = true,
                "noic" | "noignorecase" => self.options.ignore_case = false,
                "scs" | "smartcase" => self.options.smart_case = true,
                "noscs" | "nosmartcase" => self.options.smart_case = false,
                "ai" | "autoindent" => self.options.auto_indent = true,
                "noai" | "noautoindent" => self.options.auto_indent = false,
                _ => {
                    let width = arg.strip_prefix("sw=").or(arg.strip_prefix("shiftwidth="));
                    match width.and_then(|w| w.parse().ok()) {
                        Some(width) if (1..=16).contains(&width) => {
                            self.options.shift_width = width
                        }
                        _ => return self.refuse(format!("There's no option {arg}")),
                    }
                }
            },
            _ if name.starts_with(|c: char| c.is_ascii_uppercase()) => {
                let line = format!("{name}{}", args.trim_end());
                self.asks.push(Ask::Command(line));
            }
            _ => return self.refuse(format!("There's no command :{name}")),
        }
        Some(())
    }

    fn whole(&self, first: usize, last: usize) -> crate::edit::Area {
        self.lines(
            start_of(&self.text, first),
            start_of(&self.text, last),
            self.cursor,
        )
    }

    /// `:m` and `:t`.
    fn carry(&mut self, moves: bool, to: &str, (first, last): Lines) -> Option<()> {
        let mut rest = to;
        let to = if to.trim() == "0" {
            None
        } else {
            match self.address(&mut rest, line_of(&self.text, self.cursor)) {
                Ok(Some(line)) => Some(line),
                Ok(None) => return self.refuse("Where to?"),
                Err(why) => return self.refuse(why),
            }
        };
        let mut lines: Vec<_> = self.text.split('\n').map(str::to_owned).collect();
        let part: Vec<_> = lines[first..=last].to_vec();
        let count = part.len();
        let mut at = to.map_or(0, |l| l + 1);
        if moves {
            if at > first && at <= last {
                return self.refuse("Lines can't go into themselves");
            }
            lines.drain(first..=last);
            if at > last {
                at -= count;
            }
        }
        lines.splice(at..at, part);
        let text = lines.join("\n");
        if let Some((range, new)) = difference(&self.text, &text) {
            self.replace(range, new);
        }
        self.cursor = first_word(&self.text, start_of(&self.text, at + count - 1));
        Some(())
    }

    fn substitute(&mut self, args: &str, (first, last): Lines) -> Option<()> {
        let mut flags = args.trim();
        let mut what = self.substitute.clone();
        if let Some(sign) = args
            .chars()
            .next()
            .filter(|c| c.is_ascii_punctuation() && *c != '&')
        {
            let mut rest = &args[1..];
            let mut pattern = until(&mut rest, sign);
            let with = until(&mut rest, sign);
            if pattern.is_empty() {
                pattern = self
                    .search
                    .as_ref()
                    .map(|s| s.0.clone())
                    .unwrap_or_default();
            }
            what = Some(Substitute { pattern, with });
            flags = rest;
        }
        let what = what?;
        if what.with.starts_with("\\=") {
            return self.refuse("\\= isn't supported");
        }
        let mut pattern = what.pattern.clone();
        for flag in flags.chars() {
            match flag {
                'i' => pattern.insert_str(0, "\\c"),
                'I' => pattern.insert_str(0, "\\C"),
                'g' | 'e' | '&' | ' ' => {}
                _ => return self.refuse(format!("There's no flag {flag}")),
            }
        }
        let regex = match self.pattern(&pattern) {
            Ok(regex) => regex,
            Err(why) => return self.refuse(why),
        };
        self.search = Some((what.pattern.clone(), false));
        let (start, end) = (start_of(&self.text, first), start_of(&self.text, last));
        let end = line_end(&self.text, end);
        let mut out = String::new();
        let mut done = start;
        let mut count = 0;
        let mut last_at = 0;
        let mut line = None;
        for found in regex.captures_iter(&self.text[..end]) {
            let Some(whole) = found.get(0).filter(|m| m.start() >= start) else {
                continue;
            };
            let this = line_start(&self.text, whole.start());
            if !flags.contains('g') && line == Some(this) {
                continue;
            }
            line = Some(this);
            out.push_str(&self.text[done..whole.start()]);
            out.push_str(&expanded(&what.with, &found));
            last_at = start + out.len();
            done = whole.end();
            count += 1;
        }
        out.push_str(&self.text[done..end]);
        self.substitute = Some(what);
        if count == 0 {
            if flags.contains('e') {
                return Some(());
            }
            return self.refuse("Not found");
        }
        self.replace(start..end, &out);
        let at = last_at.min(self.text.len());
        // With new lines in it the last one is where it ends.
        self.cursor = first_word(&self.text, at);
        if count > 1 {
            self.message = Some(format!("{count} replaced"));
        }
        Some(())
    }

    fn global(
        &mut self,
        args: &str,
        is_not: bool,
        (first, last): Lines,
        clipboard: &mut dyn Clipboard,
    ) -> Option<()> {
        let sign = args.chars().next()?;
        let mut rest = args.strip_prefix(sign)?;
        let pattern = until(&mut rest, sign);
        let command = rest.trim_start().to_owned();
        let regex = match self.pattern(&pattern) {
            Ok(regex) => regex,
            Err(why) => return self.refuse(why),
        };
        self.search = Some((pattern, false));
        let mut marks = self.line_marks(first..last + 1);
        marks.retain(|at| {
            let line = &self.text[*at..line_end(&self.text, *at)];
            regex.is_match(line) != is_not
        });
        if marks.is_empty() {
            return self.refuse("Not found");
        }
        self.on_lines(marks, |vim| {
            // One line that can't do it doesn't stop the others.
            let _ = vim.ex(&command, clipboard);
        });
        Some(())
    }

    fn line_marks(&self, lines: std::ops::Range<usize>) -> Vec<usize> {
        lines.map(|line| start_of(&self.text, line)).collect()
    }

    /// Does something at the start of each of these lines, wherever they are
    /// by then. All of it is one step for undo.
    fn on_lines(&mut self, places: Vec<usize>, mut each: impl FnMut(&mut Self)) {
        // Marks nobody can set themselves.
        let names = |n: usize| char::from_u32(0xf_0000 + u32::try_from(n).unwrap_or(0));
        let count = places.len();
        self.kept_cursor = self.cursor;
        for (n, at) in places.into_iter().enumerate() {
            if let Some(name) = names(n) {
                self.marks.insert(name, at);
            }
        }
        let was_quiet = std::mem::replace(&mut self.is_quiet, true);
        for n in 0..count {
            let Some(at) = names(n).and_then(|name| self.marks.remove(&name)) else {
                continue;
            };
            self.cursor = line_start(&self.text, at.min(self.text.len()));
            each(self);
        }
        self.is_quiet = was_quiet;
    }

    fn type_keys(&mut self, keys: &str, clipboard: &mut dyn Clipboard) {
        self.play(keys, 1, clipboard);
        if self.insert.is_some() {
            self.press(Key::Esc, clipboard);
        }
    }

    fn range(&mut self, rest: &mut &str) -> Result<Option<Lines>, String> {
        if let Some(after) = rest.strip_prefix('%') {
            *rest = after;
            return Ok(Some((0, last_line(&self.text))));
        }
        let here = line_of(&self.text, self.cursor);
        let first = self.address(rest, here)?;
        *rest = rest.trim_start();
        let Some(sign) = rest.chars().next().filter(|c| matches!(c, ',' | ';')) else {
            return Ok(first.map(|l| (l, l)));
        };
        *rest = rest[1..].trim_start();
        let first = first.unwrap_or(here);
        let from = if sign == ';' { first } else { here };
        let last = self.address(rest, from)?.unwrap_or(here);
        Ok(Some((first.min(last), first.max(last))))
    }

    /// A line like `12`, `.`, `$`, `'a`, `/text/` or `+3`.
    fn address(&mut self, rest: &mut &str, here: usize) -> Result<Option<usize>, String> {
        *rest = rest.trim_start();
        let last = last_line(&self.text);
        let mut line = None;
        let sign = rest.chars().next().unwrap_or(' ');
        match sign {
            '0'..='9' => line = Some(number(rest).saturating_sub(1)),
            '.' | '$' => {
                *rest = &rest[1..];
                line = Some(if sign == '.' { here } else { last });
            }
            '\'' => {
                let name = rest[1..].chars().next().ok_or("Which mark?")?;
                *rest = &rest[1 + name.len_utf8()..];
                let at = self.mark(name).ok_or("That mark isn't set")?;
                line = Some(line_of(&self.text, at));
            }
            '/' | '?' => {
                *rest = &rest[1..];
                let pattern = until(rest, sign);
                let regex = self.pattern(&pattern)?;
                let lines: Vec<_> = self.text.split('\n').map(|l| regex.is_match(l)).collect();
                let count = lines.len();
                let step = |n: usize| {
                    if sign == '/' {
                        (here + n) % count
                    } else {
                        (here + count - n) % count
                    }
                };
                line = Some(
                    (1..=count)
                        .map(step)
                        .find(|l| lines[*l])
                        .ok_or("Not found")?,
                );
            }
            _ => {}
        }
        while let Some(sign) = rest.chars().next().filter(|c| matches!(c, '+' | '-')) {
            *rest = &rest[1..];
            let by = if rest.starts_with(|c: char| c.is_ascii_digit()) {
                number(rest)
            } else {
                1
            };
            let from = line.unwrap_or(here);
            line = Some(if sign == '+' {
                from + by
            } else {
                from.saturating_sub(by)
            });
        }
        match line {
            Some(line) if line > last => Err("There aren't that many lines".into()),
            line => Ok(line),
        }
    }
}

fn number(rest: &mut &str) -> usize {
    let len = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let (digits, after) = rest.split_at(len);
    *rest = after;
    digits.parse().unwrap_or(99_999)
}

/// Takes the text up to `sign`, which may be in it with a backslash.
fn until(rest: &mut &str, sign: char) -> String {
    let mut out = String::new();
    let mut chars = rest.char_indices();
    while let Some((i, c)) = chars.next() {
        if c == sign {
            *rest = &rest[i + c.len_utf8()..];
            return out;
        }
        if c == '\\'
            && let Some((_, c)) = chars.next()
        {
            if c != sign {
                out.push('\\');
            }
            out.push(c);
            continue;
        }
        out.push(c);
    }
    *rest = "";
    out
}

/// The text that takes the place of a match.
fn expanded(with: &str, found: &Captures) -> String {
    #[derive(Clone, Copy, PartialEq)]
    enum Case {
        Keep,
        Upper,
        Lower,
    }
    let mut out = String::new();
    let mut case = Case::Keep;
    let mut once = Case::Keep;
    let mut add = |text: &str, case: Case, once: &mut Case| {
        for c in text.chars() {
            match std::mem::replace(once, Case::Keep) {
                Case::Upper => out.extend(c.to_uppercase()),
                Case::Lower => out.extend(c.to_lowercase()),
                Case::Keep => match case {
                    Case::Upper => out.extend(c.to_uppercase()),
                    Case::Lower => out.extend(c.to_lowercase()),
                    Case::Keep => out.push(c),
                },
            }
        }
    };
    let group = |n: usize| found.get(n).map_or("", |m| m.as_str());
    let mut chars = with.chars();
    while let Some(c) = chars.next() {
        match c {
            '&' => add(group(0), case, &mut once),
            '\\' => match chars.next() {
                Some(d @ '0'..='9') => add(group(d as usize - '0' as usize), case, &mut once),
                Some('n' | 'r') => add("\n", case, &mut once),
                Some('t') => add("\t", case, &mut once),
                Some('u') => once = Case::Upper,
                Some('l') => once = Case::Lower,
                Some('U') => case = Case::Upper,
                Some('L') => case = Case::Lower,
                Some('e' | 'E') => case = Case::Keep,
                Some(c) => add(c.encode_utf8(&mut [0; 4]), case, &mut once),
                None => {}
            },
            c => add(c.encode_utf8(&mut [0; 4]), case, &mut once),
        }
    }
    out
}
