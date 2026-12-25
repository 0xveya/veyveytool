//! Where a motion goes. The word motions step like Vim's own, as its
//! rules for blanks and line ends come from how it steps.
use crate::{
    Vim,
    parse::{Motion, Op},
    text::*,
};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The character it lands on isn't part of it.
    Exclusive,
    Inclusive,
    Lines,
}

#[derive(Clone, Copy, Debug)]
pub struct Goal {
    pub at: usize,
    pub reach: Reach,
    /// An exclusive one that ends at the start of a line ends on the line
    /// before instead.
    pub adjusts: bool,
}

impl Goal {
    fn new(at: usize, reach: Reach) -> Option<Self> {
        Some(Self {
            at,
            reach,
            adjusts: true,
        })
    }

    fn exclusive(at: usize) -> Option<Self> {
        Self::new(at, Reach::Exclusive)
    }

    fn inclusive(at: usize) -> Option<Self> {
        Self::new(at, Reach::Inclusive)
    }

    fn lines(at: usize) -> Option<Self> {
        Self::new(at, Reach::Lines)
    }
}

/// 0 for white, else what a word is made of.
pub fn class(c: Option<char>, big: bool) -> u8 {
    match c {
        None => 0,
        Some(c) if c.is_whitespace() => 0,
        Some(_) if big => 1,
        Some(c) if c.is_alphanumeric() || c == '_' => 2,
        Some(c) if c as u32 >= 0x2600 => 3,
        Some(_) => 1,
    }
}

/// Walks over a text like Vim's `inc` and `dec`: the end of a line is a place
/// of its own.
pub struct Walk<'a> {
    pub t: &'a str,
    pub at: usize,
    pub big: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Took {
    /// There's nothing further.
    Nothing,
    Step,
    /// To the end of the line, or over it.
    Line,
}

impl Walk<'_> {
    pub fn class(&self) -> u8 {
        class(char_at(self.t, self.at), self.big)
    }

    pub fn is_on_empty(&self) -> bool {
        is_empty_line(self.t, self.at)
    }

    pub fn forward(&mut self) -> Took {
        if self.at >= self.t.len() {
            return Took::Nothing;
        }
        let was_end = self.t.as_bytes()[self.at] == b'\n';
        self.at = next(self.t, self.at);
        if was_end || self.at == line_end(self.t, self.at) {
            Took::Line
        } else {
            Took::Step
        }
    }

    pub fn backward(&mut self) -> Took {
        if self.at == 0 {
            return Took::Nothing;
        }
        self.at = prev(self.t, self.at);
        if self.t.as_bytes()[self.at] == b'\n' {
            Took::Line
        } else {
            Took::Step
        }
    }

    /// Past all of this class. False at the end of the text.
    pub fn skip_forward(&mut self, class: u8) -> bool {
        while self.class() == class {
            if self.forward() == Took::Nothing {
                return false;
            }
        }
        true
    }

    fn skip_backward(&mut self, class: u8) -> bool {
        while self.class() == class {
            if self.backward() == Took::Nothing {
                return false;
            }
        }
        true
    }

    /// `w`. With `stops`, the last one doesn't leave the line.
    pub fn word(&mut self, count: usize, stops: bool) -> bool {
        for left in (0..count).rev() {
            let class = self.class();
            let is_last_line = line_end(self.t, self.at) == self.t.len();
            let stops = stops && left == 0;
            let took = self.forward();
            if took == Took::Nothing || (took == Took::Line && is_last_line) {
                return false;
            }
            if took == Took::Line && stops {
                return true;
            }
            if class != 0 {
                while self.class() == class {
                    let took = self.forward();
                    if took == Took::Nothing || (took == Took::Line && stops) {
                        return true;
                    }
                }
            }
            while self.class() == 0 {
                if self.is_on_empty() {
                    break;
                }
                let is_last_line = line_end(self.t, self.at) == self.t.len();
                let took = self.forward();
                if took == Took::Nothing || (took == Took::Line && is_last_line) {
                    return true;
                }
            }
        }
        true
    }

    /// `e`. With `stays`, the end of a word it's on already counts.
    pub fn word_end(&mut self, count: usize, mut stays: bool, stops_at_empty: bool) -> bool {
        for _ in 0..count {
            let class = self.class();
            if self.forward() == Took::Nothing {
                return false;
            }
            if self.class() == class && class != 0 {
                if !self.skip_forward(class) {
                    return false;
                }
            } else if !stays || class == 0 {
                let mut is_done = false;
                while self.class() == 0 {
                    if stops_at_empty && self.is_on_empty() {
                        is_done = true;
                        break;
                    }
                    if self.forward() == Took::Nothing {
                        return false;
                    }
                }
                if is_done {
                    stays = false;
                    continue;
                }
                let class = self.class();
                if !self.skip_forward(class) {
                    return false;
                }
            }
            self.backward();
            stays = false;
        }
        true
    }

    /// `b`.
    pub fn word_back(&mut self, count: usize) -> bool {
        'words: for _ in 0..count {
            if self.backward() == Took::Nothing {
                return false;
            }
            while self.class() == 0 {
                if self.is_on_empty() {
                    continue 'words;
                }
                if self.backward() == Took::Nothing {
                    return true;
                }
            }
            let class = self.class();
            if !self.skip_backward(class) {
                return true;
            }
            self.forward();
        }
        true
    }

    /// `ge`.
    fn word_end_back(&mut self, count: usize) -> bool {
        for _ in 0..count {
            let class = self.class();
            if self.backward() == Took::Nothing {
                return false;
            }
            if class != 0 {
                while self.class() == class {
                    if self.backward() == Took::Nothing {
                        return true;
                    }
                }
            }
            while self.class() == 0 {
                if self.is_on_empty() {
                    break;
                }
                if self.backward() == Took::Nothing {
                    return true;
                }
            }
        }
        true
    }
}

impl Vim {
    /// Where `motion` ends, or nothing if it can't be done from here.
    pub(crate) fn go(
        &mut self,
        motion: &Motion,
        count: Option<usize>,
        op: Option<Op>,
    ) -> Option<Goal> {
        let t = self.text.clone();
        let t = t.as_str();
        let at = self.cursor;
        let n = count.unwrap_or(1).max(1);
        // Operators and a selection may reach the end of a line.
        let is_free = op.is_some() || self.is_visual();
        self.jumped_from = None;
        if matches!(
            motion,
            Motion::Top
                | Motion::Bottom
                | Motion::Match
                | Motion::Paragraph { .. }
                | Motion::Sentence { .. }
                | Motion::Search { .. }
                | Motion::SearchAgain { .. }
                | Motion::SearchWord { .. }
                | Motion::Mark { .. }
        ) {
            self.jumped_from = Some(at);
        }
        match motion {
            Motion::Left => {
                let start = line_start(t, at);
                let to = (0..n).fold(at, |i, _| if i > start { prev(t, i) } else { i });
                // Operators work without anything there: `cl` in an empty line.
                (to < at || op.is_some()).then(|| Goal::exclusive(to))?
            }
            Motion::Right => {
                let end = line_end(t, at);
                let to = (0..n).fold(at, |i, _| if i < end { next(t, i) } else { i });
                let to = if is_free { to } else { on_char(t, to) };
                (to > at || op.is_some()).then(|| Goal::exclusive(to))?
            }
            Motion::Onward => {
                let to = (0..n).fold(at, |i, _| {
                    let to = next(t, i);
                    let is_past = !is_free && to == line_end(t, to) && !is_empty_line(t, to);
                    if is_past { next(t, to) } else { to }
                });
                let to = if is_free { to } else { on_char(t, to) };
                (to > at).then(|| Goal::exclusive(to))?
            }
            Motion::Backward => {
                let to = (0..n).fold(at, |i, _| {
                    let to = prev(t, i);
                    if op.is_none() { on_char(t, to) } else { to }
                });
                (to < at).then(|| Goal::exclusive(to))?
            }
            Motion::Up | Motion::Down => {
                let line = line_of(t, at);
                let last = last_line(t);
                let is_down = *motion == Motion::Down;
                if line == if is_down { last } else { 0 } {
                    return None;
                }
                let to = if is_down {
                    (line + n).min(last)
                } else {
                    line.saturating_sub(n)
                };
                let want = *self.want.get_or_insert_with(|| column(t, at));
                Goal::lines(at_column(t, start_of(t, to), want))
            }
            Motion::LineUp | Motion::LineDown | Motion::ThisLine => {
                let line = line_of(t, at);
                let to = match motion {
                    Motion::LineUp if line == 0 => return None,
                    Motion::LineUp => line.saturating_sub(n),
                    Motion::LineDown => lines_on(t, at, n + 1)?,
                    _ => lines_on(t, at, n)?,
                };
                Goal::lines(first_word(t, start_of(t, to)))
            }
            Motion::LineStart => Goal::exclusive(line_start(t, at)),
            Motion::FirstWord => Goal::exclusive(first_word(t, at)),
            Motion::LineEnd | Motion::LastWord => {
                let line = lines_on(t, at, n)?;
                let start = start_of(t, line);
                let end = line_end(t, start);
                if *motion == Motion::LastWord {
                    let words = t[start..end].trim_end_matches([' ', '\t']);
                    return Goal::inclusive(on_char(t, start) + prev(words, words.len()));
                }
                if self.is_visual() {
                    return Goal::inclusive(end);
                }
                Goal::inclusive(on_char(t, end))
            }
            Motion::Column => Goal::exclusive(at_column(t, line_start(t, at), n - 1)),
            Motion::Word { big } => self.word(n, *big, op),
            Motion::WordEnd { big } => {
                let mut walk = Walk { t, at, big: *big };
                let is_done = walk.word_end(n, false, false);
                if !is_done && op.is_none() && walk.at == at {
                    return None;
                }
                Goal::inclusive(on_char(t, walk.at))
            }
            Motion::WordBack { big } => {
                let mut walk = Walk { t, at, big: *big };
                walk.word_back(n)
                    .then(|| Goal::exclusive(walk.at))
                    .or_else(|| (walk.at < at).then(|| Goal::exclusive(walk.at)))?
            }
            Motion::WordEndBack { big } => {
                let mut walk = Walk { t, at, big: *big };
                walk.word_end_back(n)
                    .then(|| Goal::inclusive(on_char(t, walk.at)))?
            }
            Motion::Find { c, till, back } => {
                self.find = Some((*c, *till, *back));
                self.find_char(*c, *till, *back, n, false)
            }
            Motion::FindAgain { reverse } => {
                let (c, till, back) = self.find?;
                self.find_char(c, till, back != *reverse, n, true)
            }
            Motion::Top | Motion::Bottom => {
                let otherwise = if *motion == Motion::Top {
                    0
                } else {
                    usize::MAX
                };
                let line = count.map_or(otherwise, |n| n.saturating_sub(1));
                Goal::lines(first_word(t, start_of(t, line.min(last_line(t)))))
            }
            Motion::Paragraph { back } => paragraph(t, at, n, *back),
            Motion::Sentence { back } => {
                let starts = sentences(t);
                let to = if *back {
                    let before = starts.iter().rev().filter(|s| **s < at);
                    before.copied().nth(n - 1)?
                } else {
                    let end = if is_free {
                        t.len()
                    } else {
                        on_char(t, t.len())
                    };
                    if at == end {
                        return None;
                    }
                    let after = starts.iter().copied().filter(|s| *s > at);
                    after.chain([end]).nth(n - 1)?
                };
                Goal::exclusive(to)
            }
            Motion::Match => match count {
                Some(percent) => {
                    let lines = last_line(t) + 1;
                    let line = (percent.min(100) * lines).div_ceil(100).max(1);
                    Goal::lines(first_word(t, start_of(t, line - 1)))
                }
                None => Goal::inclusive(matching(t, at)?),
            },
            Motion::High | Motion::Middle | Motion::Low => {
                let last = last_line(t);
                let shown = self.shown.start.min(last)..self.shown.end.min(last + 1).max(1);
                let line = match motion {
                    Motion::High => (shown.start + n - 1).min(shown.end - 1),
                    Motion::Middle => usize::midpoint(shown.start, shown.end - 1),
                    _ => (shown.end).saturating_sub(n).max(shown.start),
                };
                Goal::lines(first_word(t, start_of(t, line)))
            }
            Motion::Search { pattern, back } => {
                if !pattern.is_empty() {
                    self.search = Some((pattern.clone(), *back));
                } else if let Some(search) = &mut self.search {
                    search.1 = *back;
                }
                self.search_again(false, n)
            }
            Motion::SearchAgain { reverse } => self.search_again(*reverse, n),
            Motion::SearchWord { back, whole } => self.search_word(*back, *whole, n),
            Motion::Mark { name, line } => {
                let to = self.mark(*name)?;
                if *line {
                    Goal::lines(first_word(t, to))
                } else {
                    Goal::exclusive(to)
                }
            }
            Motion::HalfPage { back } => self.page(count, *back, true),
            Motion::Page { back } => self.page(count, *back, false),
        }
    }

    /// `*` and `#`.
    fn search_word(&mut self, back: bool, whole: bool, n: usize) -> Option<Goal> {
        let (t, at) = (self.text.clone(), self.cursor);
        let word = word_under(&t, at)?;
        let is_word = class(char_at(&t, word.start), false) == 2;
        self.cursor = word.start;
        let word = &t[word];
        let word = word.replace('\\', "\\\\").replace('/', "\\/");
        let pattern = if whole && is_word {
            format!("\\<{word}\\>")
        } else {
            word.replace(['.', '*', '[', '~', '^', '$'], "\\$0")
        };
        self.search = Some((pattern, back));
        let goal = self.search_again(false, n);
        self.cursor = at;
        goal
    }

    /// Ctrl+D and Ctrl+U, which keep to half of what is shown, Ctrl+F and Ctrl+B.
    fn page(&self, count: Option<usize>, back: bool, is_half: bool) -> Option<Goal> {
        let (t, at) = (self.text.as_str(), self.cursor);
        let shown = self.shown.len().max(2);
        let by = if is_half {
            count.unwrap_or(shown / 2)
        } else {
            shown.saturating_sub(2).max(1) * count.unwrap_or(1)
        };
        let line = line_of(t, at);
        let to = if back {
            line.saturating_sub(by)
        } else {
            (line + by).min(last_line(t))
        };
        (to != line).then(|| Goal::lines(first_word(t, start_of(t, to))))?
    }

    fn word(&self, n: usize, big: bool, op: Option<Op>) -> Option<Goal> {
        let (t, at) = (self.text.as_str(), self.cursor);
        let mut walk = Walk { t, at, big };
        // On a word `cw` is `ce`, except that it stays on the end of one.
        if op == Some(Op::Change) && walk.class() != 0 {
            walk.word_end(n, true, false);
            return Goal::inclusive(on_char(t, walk.at));
        }
        let is_done = walk.word(n, op.is_some());
        if !is_done && op.is_none() && walk.at == at {
            return None;
        }
        if walk.at > at && walk.at == line_end(t, walk.at) && !is_empty_line(t, walk.at) {
            if !is_done && op.is_none() && prev(t, walk.at) == at {
                return None;
            }
            return Goal::inclusive(on_char(t, walk.at));
        }
        Goal::exclusive(walk.at)
    }

    fn find_char(&self, c: char, till: bool, back: bool, n: usize, again: bool) -> Option<Goal> {
        let (t, at) = (self.text.as_str(), self.cursor);
        let mut n = n;
        if back {
            let line = &t[line_start(t, at)..at];
            // `;` after `T` doesn't stay in front of the same one.
            if again && till && line.ends_with(c) && n == 1 {
                n = 2;
            }
            let (i, found) = line.rmatch_indices(c).nth(n - 1)?;
            let i = line_start(t, at) + i;
            return Goal::exclusive(if till { i + found.len() } else { i });
        }
        let from = next(t, at);
        let line = t.get(from..line_end(t, at))?;
        if again && till && line.starts_with(c) && n == 1 {
            n = 2;
        }
        let i = from + line.match_indices(c).nth(n - 1)?.0;
        Goal::inclusive(if till { prev(t, i) } else { i })
    }

    /// The match at the cursor or the next one from there.
    pub(crate) fn next_found(&mut self, back: bool) -> Option<Range<usize>> {
        let pattern = self.pattern(&self.search.as_ref()?.0).ok()?;
        let all: Vec<_> = pattern.find_iter(&self.text).map(|m| m.range()).collect();
        let at = self.cursor;
        if back {
            let before = all.iter().rev().find(|r| r.start <= at);
            return before.or(all.last()).cloned();
        }
        let after = all.iter().find(|r| r.end > at);
        after.or(all.first()).cloned()
    }

    fn search_again(&mut self, reverse: bool, n: usize) -> Option<Goal> {
        let (pattern, back) = self.search.clone()?;
        self.hides_found = false;
        let pattern = match self.pattern(&pattern) {
            Ok(pattern) => pattern,
            Err(why) => {
                self.message = Some(why);
                return None;
            }
        };
        let mut at = self.cursor;
        for _ in 0..n {
            let mut places = pattern.find_iter(&self.text).map(|m| m.start());
            at = if back == reverse {
                let first = places.next();
                std::iter::once(first)
                    .flatten()
                    .chain(places)
                    .find(|i| *i > at)
                    .or(first)
            } else {
                let all: Vec<_> = places.collect();
                let before = all.iter().rev().find(|i| **i < at);
                before.or(all.last()).copied()
            }
            .or_else(|| {
                self.message = Some("Not found".into());
                None
            })?;
        }
        Goal::exclusive(at)
    }
}

/// The line `n - 1` further, or the last one. Not from the last one itself.
pub fn lines_on(t: &str, at: usize, n: usize) -> Option<usize> {
    let (line, last) = (line_of(t, at), last_line(t));
    (n == 1 || line < last).then(|| (line + n - 1).min(last))
}

fn paragraph(t: &str, at: usize, count: usize, back: bool) -> Option<Goal> {
    let last = last_line(t);
    let mut line = line_of(t, at);
    for left in (0..count).rev() {
        let mut was_text = false;
        let mut is_first = true;
        loop {
            let is_empty = is_empty_line(t, start_of(t, line));
            was_text |= !is_empty;
            if !is_first && was_text && is_empty {
                break;
            }
            is_first = false;
            let next = if back {
                line.checked_sub(1)
            } else {
                Some(line + 1).filter(|l| *l <= last)
            };
            match next {
                Some(next) => line = next,
                None if left > 0 => return None,
                None => break,
            }
        }
    }
    let start = start_of(t, line);
    if !back && line == last {
        let end = line_end(t, start);
        if end == at || (start != end && prev(t, end) == at) {
            return None;
        }
        if start != end {
            return Goal::inclusive(prev(t, end));
        }
    }
    (start != at).then(|| Goal::exclusive(start))?
}

/// Where sentences start. An empty line is one of its own.
pub fn sentences(t: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut is_start = true;
    let mut was_empty = false;
    let mut at = 0;
    for line in t.split_inclusive('\n') {
        let text = line.strip_suffix('\n').unwrap_or(line);
        if text.is_empty() {
            if !was_empty {
                out.push(at);
            }
            was_empty = true;
            is_start = true;
            at += line.len();
            continue;
        }
        was_empty = false;
        let mut has_end = false;
        for (i, c) in text.char_indices() {
            match c {
                ' ' | '\t' => {
                    is_start |= has_end;
                    has_end = false;
                }
                _ => {
                    if is_start {
                        // The first one has the indent in it.
                        out.push(if out.is_empty() { 0 } else { at + i });
                        is_start = false;
                    }
                    has_end = matches!(c, '.' | '!' | '?')
                        || (has_end && matches!(c, ')' | ']' | '"' | '\''));
                }
            }
        }
        is_start |= has_end;
        at += line.len();
    }
    if t.ends_with('\n') && !was_empty {
        out.push(t.len());
    }
    out
}

/// The other bracket of the first one from `at` on in its line.
fn matching(t: &str, at: usize) -> Option<usize> {
    let line = &t[at..line_end(t, at)];
    let (i, c) = line
        .char_indices()
        .find(|(_, c)| matches!(c, '(' | ')' | '[' | ']' | '{' | '}'))?;
    let i = at + i;
    match c {
        '(' => closing(t, i + 1, '(', ')', 1),
        '[' => closing(t, i + 1, '[', ']', 1),
        '{' => closing(t, i + 1, '{', '}', 1),
        ')' => opening(t, i, '(', ')', 1),
        ']' => opening(t, i, '[', ']', 1),
        _ => opening(t, i, '{', '}', 1),
    }
}

/// The bracket that closes `depth` open ones, looking from `from` on.
pub fn closing(t: &str, from: usize, open: char, close: char, depth: usize) -> Option<usize> {
    let mut depth = depth;
    for (i, c) in t[from..].char_indices() {
        if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(from + i);
            }
        } else if c == open {
            depth += 1;
        }
    }
    None
}

/// The bracket that `depth` closing ones belong to, looking back from `from`.
pub fn opening(t: &str, from: usize, open: char, close: char, depth: usize) -> Option<usize> {
    let mut depth = depth;
    for (i, c) in t[..from].char_indices().rev() {
        if c == open {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        } else if c == close {
            depth += 1;
        }
    }
    None
}

/// The word `*` looks for: under the cursor, or the next one in the line.
fn word_under(t: &str, at: usize) -> Option<Range<usize>> {
    let end = line_end(t, at);
    let places = || t[at..end].char_indices().map(|(i, c)| (at + i, c));
    let is_word = |c| class(Some(c), false) == 2;
    let (from, c) = places()
        .find(|(_, c)| is_word(*c))
        .or_else(|| places().find(|(_, c)| !c.is_whitespace()))?;
    let same = class(Some(c), false);
    let start = t[line_start(t, at)..from]
        .char_indices()
        .rev()
        .take_while(|(_, c)| class(Some(*c), false) == same)
        .last()
        .map_or(from, |(i, _)| line_start(t, at) + i);
    let len = t[from..end]
        .find(|c| class(Some(c), false) != same)
        .unwrap_or(end - from);
    Some(start..from + len)
}
