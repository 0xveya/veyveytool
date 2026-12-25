//! Insert and replace mode. The editor types; here is what comes before and
//! after it, and the keys Vim adds.
use crate::{
    Mode, Vim,
    edit::Area,
    key::Key,
    motion::Walk,
    parse::{Look, Place},
    register::Clipboard,
    text::*,
};

/// What was typed: characters taken away in front, and the text.
#[derive(Clone, Debug, Default)]
pub struct Typed {
    back: usize,
    text: String,
}

/// Lines that get what is typed in the first one.
pub struct Rows {
    pub lines: std::ops::Range<usize>,
    /// Without one it's their ends.
    pub column: Option<usize>,
    /// Lines that are too short are filled up, not left out.
    pub fills: bool,
    /// The column the cursor goes back to.
    pub back: Option<usize>,
}

pub struct Insert {
    /// The text and cursor before the command, for undo.
    pub before: Option<(String, usize)>,
    /// The text when the typing started, and where it did.
    text: String,
    at: usize,
    /// Ctrl+W and Ctrl+U stop here once.
    began: usize,
    count: usize,
    /// What is typed is a line of its own each time.
    is_line: bool,
    /// The new line starts with blanks nobody typed.
    has_indent: bool,
    rows: Option<Rows>,
    /// What replace mode wrote over.
    covered: Vec<Option<String>>,
}

impl Vim {
    pub(crate) fn begin_insert(&mut self, count: usize, rows: Option<Rows>) {
        self.mode = Mode::Insert;
        self.insert = Some(Insert {
            before: None,
            text: self.text.clone(),
            at: self.cursor,
            began: self.cursor,
            count,
            is_line: false,
            has_indent: false,
            rows,
            covered: Vec::new(),
        });
    }

    pub(crate) fn begin_line(&mut self, count: usize) {
        self.begin_insert(count, None);
        let has_indent = self.cursor > line_start(&self.text, self.cursor);
        if let Some(insert) = &mut self.insert {
            insert.is_line = true;
            insert.has_indent = has_indent;
        }
    }

    /// The blanks a line starts with, for a new one next to it.
    pub(crate) fn indent_of(&self, at: usize) -> String {
        if !self.options.auto_indent {
            return String::new();
        }
        let start = line_start(&self.text, at);
        self.text[start..first_word(&self.text, at)].to_owned()
    }

    pub(crate) fn start_insert(&mut self, place: Place, count: usize) -> Option<()> {
        self.leave_visual();
        let at = self.cursor;
        let t = &self.text;
        match place {
            Place::Before => {}
            Place::After if at == line_end(t, at) => {}
            Place::After => self.cursor = next(t, at),
            Place::FirstWord => self.cursor = first_word(t, at),
            Place::LineStart => self.cursor = line_start(t, at),
            Place::LineEnd => self.cursor = line_end(t, at),
            Place::Last => self.cursor = self.mark('^')?,
            Place::Below => {
                let line = format!("\n{}", self.indent_of(at));
                let end = line_end(t, at);
                self.replace(end..end, &line);
                self.cursor = end + line.len();
                self.begin_line(count);
                return Some(());
            }
            Place::Above => {
                let line = format!("{}\n", self.indent_of(at));
                let start = line_start(t, at);
                self.replace(start..start, &line);
                self.cursor = start + line.len() - 1;
                self.begin_line(count);
                return Some(());
            }
        }
        self.begin_insert(count, None);
        Some(())
    }

    pub(crate) fn start_replace(&mut self, count: usize) {
        self.begin_insert(count, None);
        self.mode = Mode::Replace;
    }

    /// `I` and `A` with something selected.
    pub(crate) fn start_block_insert(&mut self, append: bool) -> Option<()> {
        let look = self.look()?;
        let area = self.visual_area();
        let to_end = self.is_to_end();
        self.leave_visual();
        if look != Look::Block {
            self.cursor = if append {
                area.range.end.min(self.text.len())
            } else {
                area.range.start
            };
            self.begin_insert(1, None);
            return Some(());
        }
        let first = line_of(&self.text, area.range.start);
        let lines = first..line_of(&self.text, area.range.end) + 1;
        let (left, right) = area.columns?;
        let column = match (append, to_end) {
            (true, true) => None,
            (true, false) => Some(right),
            (false, _) => Some(left),
        };
        self.cursor = self.row(first, column, append)?;
        let rows = Rows {
            lines,
            column,
            fills: append,
            back: Some(left),
        };
        self.begin_insert(1, Some(rows));
        Some(())
    }

    /// Where a column is in a line; a short one may be filled up to it.
    fn row(&mut self, line: usize, wanted: Option<usize>, fills: bool) -> Option<usize> {
        let start = start_of(&self.text, line);
        let end = line_end(&self.text, start);
        let Some(wanted) = wanted else {
            return Some(end);
        };
        let has = column(&self.text, end);
        if has >= wanted {
            return Some(at_column(&self.text, start, wanted));
        }
        if !fills {
            return None;
        }
        let blanks = " ".repeat(wanted - has);
        self.replace(end..end, &blanks);
        Some(end + blanks.len())
    }

    pub(crate) fn insert_key(&mut self, key: Key, clipboard: &mut dyn Clipboard) -> Option<()> {
        if !self.pending.is_empty() {
            self.pending.clear();
            if let Key::Char(name) = key
                && let Some(register) = self.registers.get(Some(name), clipboard)
            {
                self.type_text(&register.text);
            }
            return Some(());
        }
        match key {
            Key::Esc | Key::Ctrl('[' | 'c') => self.leave_insert(),
            Key::Ctrl('r') => self.pending.push(crate::parse::Token::Key(key)),
            Key::Ctrl('w') => self.rub_out(|t, at| {
                let mut walk = Walk { t, at, big: false };
                walk.word_back(1);
                walk.at.max(line_start(t, at))
            }),
            Key::Ctrl('u') => self.rub_out(line_start),
            key if self.mode == Mode::Replace => return self.replace_key(key),
            // The editor's own keys, except in a macro.
            _ if self.depth == 0 && !self.types_itself => return None,
            Key::Char(c) => self.type_text(c.encode_utf8(&mut [0; 4])),
            Key::Enter | Key::Ctrl('m' | 'j') => self.type_text("\n"),
            Key::Tab => self.type_text("\t"),
            Key::Backspace | Key::Ctrl('h') => {
                let from = prev(&self.text, self.cursor);
                self.take_away(from);
            }
            _ => {}
        }
        Some(())
    }

    pub(crate) fn replace_key(&mut self, key: Key) -> Option<()> {
        let at = self.cursor;
        match key {
            Key::Char(c) => {
                let end = if at == line_end(&self.text, at) {
                    at
                } else {
                    next(&self.text, at)
                };
                let old = (end > at).then(|| self.text[at..end].to_owned());
                let new = c.to_string();
                self.replace(at..end, &new);
                self.cursor = at + new.len();
                if let Some(insert) = &mut self.insert {
                    insert.covered.push(old);
                }
            }
            Key::Enter => {
                self.type_text("\n");
                if let Some(insert) = &mut self.insert {
                    insert.covered.push(None);
                }
            }
            Key::Backspace | Key::Ctrl('h') => {
                let old = self.insert.as_mut().and_then(|i| i.covered.pop())?;
                let from = prev(&self.text, at);
                let old = old.unwrap_or_default();
                self.replace(from..at, &old);
                self.cursor = from;
            }
            _ => return None,
        }
        Some(())
    }

    fn rub_out(&mut self, to: impl Fn(&str, usize) -> usize) {
        let from = if self.cursor == line_start(&self.text, self.cursor) {
            self.cursor.saturating_sub(1)
        } else {
            let from = to(&self.text, self.cursor);
            // What was there before goes with a second press.
            let began = self.insert.as_ref().map_or(0, |i| i.began);
            if began < self.cursor {
                from.max(began)
            } else {
                from
            }
        };
        self.take_away(from);
    }

    pub(crate) fn take_away(&mut self, from: usize) {
        self.replace(from..self.cursor, "");
        self.cursor = from;
        if let Some(insert) = &mut self.insert {
            insert.began = insert.began.min(from);
        }
    }

    pub(crate) fn type_text(&mut self, text: &str) {
        let at = self.cursor;
        self.replace(at..at, text);
        self.cursor = at + text.len();
    }

    fn typed(&self, insert: &Insert) -> Typed {
        let (head, tail) = insert.text.split_at(insert.at);
        let Some(now) = self.text.strip_suffix(tail) else {
            return Typed::default();
        };
        if let Some(text) = now.strip_prefix(head) {
            return Typed {
                back: 0,
                text: text.to_owned(),
            };
        }
        let same = head.chars().zip(now.chars()).take_while(|(a, b)| a == b);
        let same: usize = same.map(|(c, _)| c.len_utf8()).sum();
        Typed {
            back: head[same..].chars().count(),
            text: now[same..].to_owned(),
        }
    }

    pub(crate) fn leave_insert(&mut self) {
        let Some(mut insert) = self.insert.take() else {
            return;
        };
        let is_replace = self.mode == Mode::Replace;
        let typed = if is_replace {
            Typed {
                back: 0,
                text: self.text[insert.began.min(self.cursor)..self.cursor].to_owned(),
            }
        } else {
            self.typed(&insert)
        };
        let is_empty = typed.text.is_empty() && typed.back == 0;
        if insert.has_indent && is_empty {
            let start = line_start(&self.text, self.cursor);
            self.take_away(start);
        }
        for _ in 1..insert.count {
            if insert.is_line {
                let line = format!("\n{}{}", self.indent_of(self.cursor), typed.text);
                self.cursor = line_end(&self.text, self.cursor);
                self.type_text(if is_empty { "\n" } else { &line });
            } else if is_replace {
                for c in typed.text.chars() {
                    self.replace_key(Key::Char(c));
                }
            } else {
                self.type_text(&typed.text);
            }
        }
        if let Some(rows) = insert.rows.take()
            && !typed.text.contains('\n')
            && !is_empty
        {
            let cursor = self.cursor;
            for line in rows.lines.clone().skip(1) {
                if let Some(at) = self.row(line, rows.column, rows.fills) {
                    self.replace(at..at, &typed.text);
                }
            }
            self.cursor = match rows.back {
                Some(back) => {
                    let start = start_of(&self.text, rows.lines.start);
                    next(&self.text, at_column(&self.text, start, back))
                }
                None => cursor,
            };
        }
        self.marks.insert('^', self.cursor);
        if self.cursor > line_start(&self.text, self.cursor) {
            self.cursor = prev(&self.text, self.cursor);
        }
        self.mode = Mode::Normal;
        if let Some((before, cursor)) = insert.before.filter(|_| !self.is_quiet) {
            self.history.add(&before, &self.text, cursor);
        }
        if self.depth == 0
            && let Some((_, keys)) = &mut self.recording
        {
            keys.extend(std::iter::repeat_n(Key::Backspace.as_text(), typed.back));
            keys.push_str(&typed.text);
            keys.push(Key::Esc.as_text());
        }
        if let Some(last) = &mut self.last {
            last.typed = typed;
        }
    }

    /// `.`
    pub(crate) fn repeat(
        &mut self,
        count: Option<usize>,
        clipboard: &mut dyn Clipboard,
    ) -> Option<()> {
        let mut last = self.last.clone()?;
        if count.is_some() {
            last.command.count = count;
        }
        if let Some((lines, columns)) = last.size {
            let what = &last.command.what;
            let look = last.look.filter(|_| *what != crate::What::Repeat)?;
            self.select_again(lines, columns, look);
        }
        self.depth += 1;
        let is_done = self.run(&last.command, clipboard);
        if self.insert.is_some() {
            if self.mode == Mode::Replace {
                for c in last.typed.text.chars() {
                    self.replace_key(Key::Char(c));
                }
            } else {
                for _ in 0..last.typed.back {
                    let from = prev(&self.text, self.cursor);
                    self.take_away(from);
                }
                self.type_text(&last.typed.text);
            }
            self.leave_insert();
        }
        self.depth -= 1;
        self.last = Some(last);
        is_done
    }

    pub(crate) fn insert_after(&mut self, area: &Area, rows: Option<Rows>) {
        self.cursor = area.range.start;
        self.begin_insert(1, rows);
    }
}

impl Insert {
    /// `cc` leaves a line where one was, so its count isn't one of lines.
    pub fn keeps_line(&mut self) {
        self.is_line = false;
    }
}
