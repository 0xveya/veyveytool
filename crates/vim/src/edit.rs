//! What commands do to the text.
use crate::{
    Vim,
    insert::Rows,
    motion::{Goal, Reach, lines_on},
    parse::{Look, Motion, Op, Over},
    register::{Clipboard, Register, Shape},
    text::*,
};
use std::ops::Range;

/// What an operator works on.
#[derive(Clone, Debug)]
pub struct Area {
    /// Whole lines come without the newline of the last one.
    pub range: Range<usize>,
    pub look: Look,
    /// The columns of a block, the second one not in it.
    pub columns: Option<(usize, usize)>,
    /// Where the cursor goes afterwards if nothing moves.
    pub first: usize,
    /// From a motion that goes far: what is deleted is worth keeping longer.
    is_far: bool,
}

impl Vim {
    pub(crate) fn area(
        &mut self,
        op: Op,
        over: &Over,
        force: Option<Look>,
        count: Option<usize>,
    ) -> Option<Area> {
        let n = count.unwrap_or(1).max(1);
        match over {
            Over::Visual => {
                let mut area = self.visual_area();
                if force == Some(Look::Lines) {
                    let start = line_start(&self.text, area.range.start);
                    area = self.lines(area.range.start, area.range.end, start);
                } else if force == Some(Look::Block)
                    && let Some(columns) = &mut area.columns
                {
                    columns.1 = usize::MAX;
                }
                Some(area)
            }
            Over::Lines => {
                let line = lines_on(&self.text, self.cursor, n)?;
                let last = start_of(&self.text, line);
                Some(self.lines(self.cursor, last, self.cursor))
            }
            Over::Found { back } => {
                let found = self.next_found(*back)?;
                let goal = Goal {
                    at: found.end,
                    reach: Reach::Exclusive,
                    adjusts: false,
                };
                Some(self.area_to(op, found.start, goal, force))
            }
            Over::Object { object, around } => {
                let found = self.object(*object, *around, n)?;
                if found.lines && force != Some(Look::Chars) {
                    return Some(self.lines(found.start, found.end, found.start));
                }
                let goal = Goal {
                    at: found.end,
                    reach: Reach::Exclusive,
                    adjusts: true,
                };
                Some(self.area_to(op, found.start, goal, force))
            }
            Over::Motion(motion) => {
                let goal = self.go(motion, count, Some(op));
                self.jumped_from = None;
                // At the start of the text these go nowhere, and `c(` still
                // starts to insert.
                let stays = matches!(
                    motion,
                    Motion::Paragraph { back: true } | Motion::Sentence { back: true }
                );
                let here = Goal {
                    at: self.cursor,
                    reach: Reach::Exclusive,
                    adjusts: false,
                };
                let goal = goal.or((stays && n == 1 && self.cursor == 0).then_some(here))?;
                let mut area = self.area_to(op, self.cursor, goal, force);
                area.is_far = matches!(
                    motion,
                    Motion::Match
                        | Motion::Sentence { .. }
                        | Motion::Paragraph { .. }
                        | Motion::Search { .. }
                        | Motion::SearchAgain { .. }
                        | Motion::Mark { .. }
                );
                Some(area)
            }
        }
    }

    pub(crate) fn lines(&self, a: usize, b: usize, first: usize) -> Area {
        let (a, b) = (a.min(b), a.max(b));
        Area {
            range: line_start(&self.text, a)..line_end(&self.text, b),
            look: Look::Lines,
            columns: None,
            first,
            is_far: false,
        }
    }

    fn area_to(&self, op: Op, from: usize, goal: Goal, force: Option<Look>) -> Area {
        let t = self.text.as_str();
        let (start, mut end) = (from.min(goal.at), from.max(goal.at));
        let mut reach = goal.reach;
        match force {
            Some(Look::Lines) => reach = Reach::Lines,
            Some(_) => {
                reach = match reach {
                    Reach::Lines | Reach::Inclusive => Reach::Exclusive,
                    Reach::Exclusive => Reach::Inclusive,
                }
            }
            None => {}
        }
        if reach == Reach::Lines {
            return self.lines(start, end, start);
        }
        let is_over_lines = t[start..end].contains('\n');
        if reach == Reach::Inclusive && end < line_end(t, end) {
            end = next(t, end);
        } else if reach == Reach::Exclusive
            && goal.adjusts
            && force.is_none()
            && is_over_lines
            && end == line_start(t, end)
        {
            end -= 1;
            if start <= first_word(t, start) {
                return self.lines(start, end, start);
            }
        }
        let is_whole = op == Op::Delete
            && force.is_none()
            && t[start..end].contains('\n')
            && start <= first_word(t, start)
            && t[end..line_end(t, end)].trim().is_empty();
        if is_whole {
            return self.lines(start, end, start);
        }
        Area {
            range: start..end,
            look: Look::Chars,
            columns: None,
            first: start,
            is_far: false,
        }
    }

    /// `$` in a block selects to the end of every line.
    pub(crate) fn is_to_end(&self) -> bool {
        self.want == Some(usize::MAX)
    }

    pub(crate) fn visual_area(&self) -> Area {
        let t = self.text.as_str();
        let (a, b) = (self.anchor.min(self.cursor), self.anchor.max(self.cursor));
        match self.look().unwrap_or(Look::Chars) {
            Look::Lines => self.lines(a, b, line_start(t, a)),
            Look::Chars => Area {
                range: a..next(t, b),
                look: Look::Chars,
                columns: None,
                first: a,
                is_far: false,
            },
            Look::Block => {
                let (x, y) = (column(t, self.anchor), column(t, self.cursor));
                let left = x.min(y);
                let right = if self.is_to_end() {
                    usize::MAX
                } else {
                    x.max(y) + 1
                };
                let top = at_column(t, line_start(t, a), left);
                Area {
                    range: top..b.max(top),
                    look: Look::Block,
                    columns: Some((left, right)),
                    first: top,
                    is_far: false,
                }
            }
        }
    }

    /// The parts of an area, one per line for a block.
    fn parts(&self, area: &Area) -> Vec<Range<usize>> {
        let Some((left, right)) = area.columns else {
            return vec![area.range.clone()];
        };
        let t = self.text.as_str();
        let lines = line_of(t, area.range.start)..=line_of(t, area.range.end);
        let part = |line| {
            let start = start_of(t, line);
            at_column(t, start, left)..at_column(t, start, right)
        };
        lines.map(part).collect()
    }

    pub(crate) fn selected(&self) -> Vec<Range<usize>> {
        if self.look().is_none() {
            return Vec::new();
        }
        self.parts(&self.visual_area())
    }

    pub(crate) fn selected_size(&self) -> (usize, usize) {
        let t = self.text.as_str();
        let (a, b) = (self.anchor.min(self.cursor), self.anchor.max(self.cursor));
        let lines = line_of(t, b) - line_of(t, a);
        let (x, y) = (column(t, a), column(t, b));
        let columns = match self.look() {
            Some(Look::Block) if self.is_to_end() => usize::MAX,
            Some(Look::Block) => x.abs_diff(y),
            _ if lines == 0 => y - x,
            _ => y,
        };
        (lines, columns)
    }

    /// Selects as much as before, from the cursor on.
    pub(crate) fn select_again(&mut self, lines: usize, columns: usize, look: Look) {
        self.anchor = self.cursor;
        self.mode = crate::mode_of(look);
        let t = self.text.as_str();
        let line = (line_of(t, self.cursor) + lines).min(last_line(t));
        let from = if lines == 0 || look != Look::Chars {
            column(t, self.cursor)
        } else {
            0
        };
        if columns == usize::MAX {
            self.want = Some(columns);
        }
        let to = if look == Look::Lines {
            from
        } else {
            from.saturating_add(columns)
        };
        self.cursor = on_char(t, at_column(t, start_of(t, line), to));
    }

    pub(crate) fn other_corner(&mut self) {
        if self.look() != Some(Look::Block) {
            return std::mem::swap(&mut self.anchor, &mut self.cursor);
        }
        let t = self.text.as_str();
        let (x, y) = (column(t, self.anchor), column(t, self.cursor));
        let anchor = at_column(t, line_start(t, self.anchor), y);
        self.cursor = on_char(t, at_column(t, line_start(t, self.cursor), x));
        self.anchor = on_char(t, anchor);
    }

    fn register_of(&self, area: &Area) -> Register {
        let parts = self.parts(area);
        let blanks = match area.columns {
            Some((left, right)) if right != usize::MAX => " ".repeat(right - left),
            _ => String::new(),
        };
        let left = area.columns.map_or(0, |c| c.0);
        let of_part = |p: &Range<usize>| {
            // A line that ends before the block is blank in it.
            if p.is_empty() && column(&self.text, p.start) < left {
                return blanks.as_str();
            }
            &self.text[p.clone()]
        };
        let texts: Vec<_> = parts.iter().map(of_part).collect();
        let mut text = texts.join("\n");
        let shape = match area.look {
            Look::Chars => Shape::Chars,
            Look::Lines => {
                text.push('\n');
                Shape::Lines
            }
            Look::Block => {
                let widths = texts.iter().map(|t| column(t, t.len()));
                Shape::Block(widths.max().unwrap_or(0))
            }
        };
        Register { text, shape }
    }

    pub(crate) fn operate(
        &mut self,
        op: Op,
        area: &Area,
        register: Option<char>,
        by: usize,
        clipboard: &mut dyn Clipboard,
    ) {
        match op {
            Op::Yank => {
                let text = self.register_of(area);
                self.registers.yank(register, text, clipboard);
                self.cursor = area.first;
            }
            Op::Delete | Op::Change => {
                let text = self.register_of(area);
                let is_big = area.is_far || text.text.contains('\n');
                let is_nothing = area.look == Look::Chars && area.range.is_empty();
                if !is_nothing && !self.text.is_empty() {
                    self.registers.delete(register, text, is_big, clipboard);
                }
                if op == Op::Delete {
                    self.delete(area);
                } else {
                    self.change(area);
                }
            }
            Op::Indent | Op::Outdent => self.shift(area, op == Op::Indent, by),
            Op::Upper | Op::Lower | Op::Swap => {
                for part in self.parts(area).into_iter().rev() {
                    let text = &self.text[part.clone()];
                    let new: String = match op {
                        Op::Upper => text.to_uppercase(),
                        Op::Lower => text.to_lowercase(),
                        _ => text.chars().flat_map(swapped).collect(),
                    };
                    self.replace(part, &new);
                }
                self.cursor = area.first.min(self.text.len());
            }
        }
    }

    fn delete(&mut self, area: &Area) {
        if area.look == Look::Lines {
            let Range { mut start, mut end } = area.range.clone();
            if end < self.text.len() {
                end += 1;
            } else {
                start = start.saturating_sub(1);
            }
            self.replace(start..end, "");
            self.cursor = first_word(&self.text, area.range.start.min(self.text.len()));
            return;
        }
        for part in self.parts(area).into_iter().rev() {
            self.replace(part, "");
        }
        self.cursor = area.range.start;
    }

    fn change(&mut self, area: &Area) {
        match area.look {
            Look::Chars => {
                self.delete(area);
                self.insert_after(area, None);
            }
            Look::Lines => {
                let start = area.range.start + self.indent_of(area.range.start).len();
                self.replace(start..area.range.end, "");
                self.cursor = start;
                self.begin_line(1);
                if let Some(insert) = &mut self.insert {
                    insert.keeps_line();
                }
            }
            Look::Block => {
                let lines =
                    line_of(&self.text, area.range.start)..line_of(&self.text, area.range.end) + 1;
                self.delete(area);
                let rows = Rows {
                    lines,
                    column: area.columns.map(|c| c.0),
                    fills: false,
                    back: None,
                };
                self.insert_after(area, Some(rows));
            }
        }
    }

    pub(crate) fn shift(&mut self, area: &Area, is_in: bool, by: usize) {
        let by = by * self.options.shift_width;
        let first = line_of(&self.text, area.range.start);
        for line in first..=line_of(&self.text, area.range.end) {
            let start = start_of(&self.text, line);
            let word = first_word(&self.text, start);
            if start == line_end(&self.text, start) {
                continue;
            }
            // A tab goes to the next column of eight.
            let has = self.text[start..word].chars().fold(0, |n, c| match c {
                '\t' => (n / 8 + 1) * 8,
                _ => n + 1,
            });
            let wanted = if is_in {
                has + by
            } else {
                has.saturating_sub(by)
            };
            self.replace(start..word, &" ".repeat(wanted));
        }
        self.cursor = first_word(&self.text, start_of(&self.text, first));
    }

    pub(crate) fn put(
        &mut self,
        name: Option<char>,
        before: bool,
        leave_after: bool,
        count: usize,
        clipboard: &mut dyn Clipboard,
    ) -> Option<()> {
        let register = self.registers.get(name, clipboard)?;
        if register.text.is_empty() && !self.is_visual() {
            return Some(());
        }
        let mut at = self.cursor;
        let mut is_before = before;
        let mut splits = false;
        let mut below = false;
        if self.is_visual() {
            let area = self.visual_area();
            let old = self.register_of(&area);
            self.leave_visual();
            if area.look == Look::Lines {
                // An empty line stays, and what is put takes its place.
                self.replace(area.range.clone(), "");
                at = area.range.start;
                if register.shape == Shape::Lines {
                    let text = register.text.repeat(count);
                    let text = text.strip_suffix('\n').unwrap_or(&text);
                    self.replace(at..at, text);
                    self.cursor = if leave_after {
                        (at + text.len() + 1).min(self.text.len())
                    } else {
                        first_word(&self.text, at)
                    };
                    self.keep(old, before, clipboard);
                    return Some(());
                }
            } else {
                self.delete(&area);
                at = self.cursor;
                splits = register.shape == Shape::Lines && area.look == Look::Chars;
                // Lines go below a block.
                below = register.shape == Shape::Lines && area.look == Look::Block;
            }
            is_before = !below;
            self.keep(old, before, clipboard);
        }
        self.cursor = at;
        let is_over_line = is_before && !before && !splits && is_empty_line(&self.text, at);
        match register.shape {
            Shape::Chars => {
                let is_end = at == line_end(&self.text, at);
                let at = if is_before || is_end {
                    at
                } else {
                    next(&self.text, at)
                };
                let text = register.text.repeat(count);
                self.replace(at..at, &text);
                self.cursor = if leave_after {
                    at + text.len()
                } else if text.contains('\n') || is_over_line {
                    at
                } else {
                    at + prev(&text, text.len())
                };
            }
            Shape::Lines => {
                let text = register.text.repeat(count);
                let (at, text, start) = if splits {
                    (at, format!("\n{text}"), at + 1)
                } else if is_before {
                    let at = line_start(&self.text, at);
                    (at, text, at)
                } else {
                    let end = line_end(&self.text, at);
                    let text = text.strip_suffix('\n').unwrap_or(&text);
                    (end, format!("\n{text}"), end + 1)
                };
                self.replace(at..at, &text);
                self.cursor = if leave_after {
                    let after = at + text.len() + usize::from(!splits && !is_before);
                    line_start(&self.text, after.min(self.text.len()))
                } else {
                    first_word(&self.text, start)
                };
            }
            Shape::Block(width) => {
                self.put_block(&register.text, width, is_before, leave_after, count)
            }
        }
        Some(())
    }

    /// What was put over goes to the unnamed register, not with `P`.
    fn keep(&mut self, old: Register, before: bool, clipboard: &mut dyn Clipboard) {
        if !before {
            let is_big = old.text.contains('\n');
            self.registers.delete(None, old, is_big, clipboard);
        }
    }

    fn put_block(
        &mut self,
        text: &str,
        width: usize,
        before: bool,
        leave_after: bool,
        count: usize,
    ) {
        let line = line_of(&self.text, self.cursor);
        let is_empty = is_empty_line(&self.text, self.cursor);
        let wanted = column(&self.text, self.cursor) + usize::from(!before && !is_empty);
        let mut end = self.cursor;
        for (n, part) in text.split('\n').enumerate() {
            if line + n > last_line(&self.text) {
                let end = self.text.len();
                self.replace(end..end, "\n");
            }
            let start = start_of(&self.text, line + n);
            let line_end = line_end(&self.text, start);
            let has = column(&self.text, line_end);
            let at = at_column(&self.text, start, wanted);
            let blanks = " ".repeat(wanted.saturating_sub(has));
            let filled = format!(
                "{part}{}",
                " ".repeat(width.saturating_sub(column(part, part.len())))
            );
            // Nothing follows at the end of a line, so nothing has to line up.
            let last = if at == line_end { part } else { &filled };
            let new = format!("{blanks}{}{last}", filled.repeat(count - 1));
            self.replace(at..at, &new);
            end = at + new.len();
        }
        let start = start_of(&self.text, line);
        self.cursor = if leave_after {
            end
        } else {
            at_column(&self.text, start, wanted)
        };
    }

    pub(crate) fn replace_char(&mut self, c: char, count: usize) -> Option<()> {
        if self.is_visual() {
            let area = self.visual_area();
            self.leave_visual();
            for part in self.parts(&area).into_iter().rev() {
                let old = &self.text[part.clone()];
                let mut new = String::new();
                for line in old.split_inclusive('\n') {
                    let text = line.strip_suffix('\n').unwrap_or(line);
                    new.extend(std::iter::repeat_n(c, column(text, text.len())));
                    new.push_str(&line[text.len()..]);
                }
                self.replace(part, &new);
            }
            self.cursor = area.range.start;
            return Some(());
        }
        let at = self.cursor;
        let line = line_end(&self.text, at);
        let end = at_column(
            &self.text,
            line_start(&self.text, at),
            column(&self.text, at) + count,
        );
        if column(&self.text, line) < column(&self.text, at) + count {
            return None;
        }
        if c == '\n' {
            let start = line_start(&self.text, at);
            let is_blank = self.text[start..at].trim().is_empty() && self.options.auto_indent;
            // Blanks don't stay behind alone.
            let (at, new) = if is_blank {
                (start, "\n".to_owned())
            } else {
                (at, format!("\n{}", self.indent_of(at)))
            };
            let rest = &self.text[end..];
            let end = if self.options.auto_indent {
                end + rest.len() - rest.trim_start_matches([' ', '\t']).len()
            } else {
                end
            };
            self.replace(at..end, &new);
            self.cursor = at + new.len();
        } else {
            let new = c.to_string().repeat(count);
            self.replace(at..end, &new);
            self.cursor = at + new.len() - c.len_utf8();
        }
        Some(())
    }

    pub(crate) fn swap_case(&mut self, count: usize) -> Option<()> {
        let at = self.cursor;
        let start = line_start(&self.text, at);
        let end = at_column(&self.text, start, column(&self.text, at) + count);
        if end == at {
            return None;
        }
        let new: String = self.text[at..end].chars().flat_map(swapped).collect();
        self.replace(at..end, &new);
        self.cursor = at + new.len();
        Some(())
    }

    pub(crate) fn join(&mut self, spaces: bool, count: Option<usize>) -> Option<()> {
        let (first, last) = if self.is_visual() {
            let area = self.visual_area();
            self.leave_visual();
            self.cursor = area.first;
            let first = line_of(&self.text, area.range.start);
            let end = area
                .range
                .end
                .max(area.range.start + 1)
                .min(self.text.len());
            let last = line_of(
                &self.text,
                if area.look == Look::Chars {
                    end.saturating_sub(1)
                } else {
                    end
                },
            );
            (first, last.max(first + 1))
        } else {
            let line = line_of(&self.text, self.cursor);
            (line, line + count.unwrap_or(2).max(2) - 1)
        };
        let end = last_line(&self.text);
        if first == end {
            return None;
        }
        self.join_lines(first, last.min(end), spaces);
        Some(())
    }

    pub(crate) fn join_lines(&mut self, first: usize, last: usize, spaces: bool) {
        for _ in first..last {
            let start = start_of(&self.text, first);
            let end = line_end(&self.text, start);
            let mut after = end + 1;
            let mut between = "";
            if spaces {
                after = first_word(&self.text, after);
                let next = char_at(&self.text, after).filter(|c| *c != '\n');
                let last = self.text[start..end].chars().next_back();
                if next.is_some_and(|c| c != ')') && !matches!(last, None | Some(' ' | '\t')) {
                    between = " ";
                }
            }
            self.replace(end..after, between);
            self.cursor = end;
        }
    }

    /// Ctrl+A and Ctrl+X: the number at or after the cursor.
    pub(crate) fn add(&mut self, by: i64) -> Option<()> {
        let is_visual = self.is_visual();
        let at = if is_visual {
            self.visual_area().range.start
        } else {
            self.cursor
        };
        self.leave_visual();
        let t = self.text.as_str();
        let bytes = t.as_bytes();
        let line = line_start(t, at);
        let end = line_end(t, at);
        let mut start = (at..end).find(|i| bytes[*i].is_ascii_digit())?;
        while !is_visual && start > line && bytes[start - 1].is_ascii_digit() {
            start -= 1;
        }
        let digits = t[start..end].bytes().take_while(u8::is_ascii_digit).count();
        let stop = start + digits;
        if start > line && bytes[start - 1] == b'-' {
            start -= 1;
        }
        let number: i64 = t[start..stop].parse().ok()?;
        let number = number.checked_add(by)?;
        // Zeros in front keep the number as wide as it was.
        let has_zeros = t[start..stop].trim_start_matches('-').starts_with('0') && digits > 1;
        let width = if has_zeros { digits } else { 1 };
        let sign = if number < 0 { "-" } else { "" };
        let new = format!("{sign}{:0width$}", number.unsigned_abs());
        self.replace(start..stop, &new);
        self.cursor = start + new.len() - 1;
        Some(())
    }

    pub(crate) fn step_back(&mut self, count: usize) -> Option<()> {
        for n in 0..count {
            let Some((text, cursor)) = self.history.undo(&self.text) else {
                return (n > 0).then_some(());
            };
            self.set_text(&text, cursor);
        }
        Some(())
    }

    pub(crate) fn step_forward(&mut self, count: usize) -> Option<()> {
        for n in 0..count {
            let Some((text, cursor)) = self.history.redo(&self.text) else {
                return (n > 0).then_some(());
            };
            self.set_text(&text, cursor);
        }
        Some(())
    }

    fn set_text(&mut self, text: &str, cursor: usize) {
        if let Some((range, new)) = difference(&self.text, text) {
            let new = new.to_owned();
            self.replace(range, &new);
        }
        self.cursor = cursor;
    }
}

fn swapped(c: char) -> impl Iterator<Item = char> {
    let (upper, lower) = if c.is_lowercase() {
        (Some(c.to_uppercase()), None)
    } else {
        (None, Some(c.to_lowercase()))
    };
    upper
        .into_iter()
        .flatten()
        .chain(lower.into_iter().flatten())
}
