//! Text objects: what `iw`, `a(` and the like stand for.
use crate::{
    Vim,
    motion::{Took, Walk, class, closing, opening, sentences},
    parse::Object,
    text::*,
};

/// From where to where (without the end), and whether whole lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub start: usize,
    pub end: usize,
    pub lines: bool,
}

impl Vim {
    /// The object at the cursor, or what `count` of them add to a selection.
    pub(crate) fn object(&self, object: Object, around: bool, count: usize) -> Option<Found> {
        let t = self.text.as_str();
        let selection = self.is_visual().then(|| {
            let (a, b) = (self.anchor.min(self.cursor), self.anchor.max(self.cursor));
            (a, b)
        });
        let grown = selection.filter(|(a, b)| a != b);
        match object {
            Object::Word { big } => words(t, self.cursor, around, big, count, grown.map(|g| g.0)),
            Object::Sentence => sentence(t, self.cursor, around, count, grown.map(|g| g.0)),
            Object::Paragraph => paragraphs(t, self.cursor, around, count, grown.map(|g| g.0)),
            Object::Quote(quote) => quoted(t, self.cursor, quote, around, count),
            Object::Block(open, close) => {
                let (from, to) = selection.unwrap_or((self.cursor, self.cursor));
                block(t, from, to, (open, close), around, count, grown.is_some())
            }
            Object::Tag => tag(t, self.cursor, around, count, grown),
        }
    }
}

fn words(
    t: &str,
    at: usize,
    around: bool,
    big: bool,
    count: usize,
    start: Option<usize>,
) -> Option<Found> {
    let mut walk = Walk { t, at, big };
    let mut count = count;
    let mut begin = start.unwrap_or(at);
    // It ended with blanks, so none have to be taken in front of it.
    let mut has_blanks = false;
    if start.is_none() {
        let line = line_start(t, at);
        let same = walk.class();
        while walk.at > line && class(char_at(t, prev(t, walk.at)), big) == same {
            walk.at = prev(t, walk.at);
        }
        begin = walk.at;
        if (walk.class() == 0) == around {
            if !walk.word_end(1, true, true) {
                return None;
            }
        } else {
            walk.word(1, true);
            walk.at = walk.at.min(line_end(t, begin));
            if walk.at > begin {
                walk.at = prev(t, walk.at);
            }
            has_blanks = around;
        }
        count -= 1;
    }
    for _ in 0..count {
        let took = walk.forward();
        if took == Took::Nothing {
            return None;
        }
        if took == Took::Line && !walk.is_on_empty() && walk.at == line_end(t, walk.at) {
            walk.forward();
        }
        let is_blank = walk.class() == 0;
        if around && is_blank {
            if !walk.word_end(1, true, true) {
                return None;
            }
            has_blanks = true;
        } else {
            let from = walk.at;
            if around {
                walk.word(1, true);
                has_blanks = true;
            } else {
                let class = walk.class();
                while walk.class() == class && walk.at < line_end(t, from) {
                    walk.forward();
                }
            }
            if walk.at > from {
                walk.at = prev(t, walk.at);
            }
        }
    }
    let end = if walk.at == line_end(t, walk.at) {
        walk.at
    } else {
        next(t, walk.at)
    };
    if around && start.is_none() && (walk.class() != 0 || !has_blanks) {
        let line = line_start(t, begin);
        let blanks = t[line..begin].trim_end_matches([' ', '\t']).len();
        // Blanks at the start of a line are its indent.
        if blanks > 0 {
            begin = line + blanks;
        }
    }
    Some(Found {
        start: begin,
        end,
        lines: false,
    })
}

fn sentence(t: &str, at: usize, around: bool, count: usize, start: Option<usize>) -> Option<Found> {
    // Sentences and the blanks between them, one after the other.
    let starts = sentences(t);
    let mut parts = Vec::new();
    for (n, from) in starts.iter().enumerate() {
        let to = starts.get(n + 1).copied().unwrap_or(t.len());
        let mut text = from + t[*from..to].trim_end().len();
        // At the end of a line the newline is part of it.
        if t[text..to].starts_with('\n') {
            text += 1;
        }
        parts.push((*from, text, false));
        if text < to {
            parts.push((text, to, true));
        }
    }
    let from = if start.is_some() { next(t, at) } else { at };
    let mut part = parts.iter().rposition(|p| p.0 <= from)?;
    let begin = part;
    let mut has_blanks = parts[part].2;
    for n in 0..count {
        if n > 0 {
            if part + 1 == parts.len() {
                break;
            }
            part += 1;
        }
        if around {
            has_blanks = parts.get(part)?.2 || parts.get(part + 1).is_some_and(|p| p.2);
            if parts.get(part + 1).is_some_and(|p| p.2 != parts[part].2) {
                part += 1;
            }
        }
        parts.get(part)?;
    }
    let mut first = parts[begin].0;
    if around && !has_blanks && begin > 0 && parts[begin - 1].2 {
        first = parts[begin - 1].0;
    }
    Some(Found {
        start: start.unwrap_or(first),
        end: parts[part].1,
        lines: false,
    })
}

fn paragraphs(
    t: &str,
    at: usize,
    around: bool,
    count: usize,
    start: Option<usize>,
) -> Option<Found> {
    let last = last_line(t);
    let is_blank = |line| is_blank_line(t, start_of(t, line));
    let run_end = |line: usize| {
        let blank = is_blank(line);
        (line..=last).take_while(|l| is_blank(*l) == blank).last()
    };
    let mut line = line_of(t, at);
    let mut begin = line;
    if start.is_some() {
        line = Some(line + 1).filter(|l| *l <= last)?;
    } else {
        let blank = is_blank(line);
        while begin > 0 && is_blank(begin - 1) == blank {
            begin -= 1;
        }
    }
    let mut end = line;
    for n in 0..count {
        if n > 0 {
            line = Some(end + 1).filter(|l| *l <= last)?;
        }
        let starts_blank = is_blank(line);
        end = run_end(line)?;
        if around {
            if end < last {
                end = run_end(end + 1)?;
            } else if starts_blank {
                return None;
            } else if n == 0 && start.is_none() {
                while begin > 0 && is_blank(begin - 1) {
                    begin -= 1;
                }
            }
        }
    }
    Some(Found {
        start: start.unwrap_or_else(|| start_of(t, begin)),
        end: line_end(t, start_of(t, end)),
        lines: true,
    })
}

fn quoted(t: &str, at: usize, quote: char, around: bool, count: usize) -> Option<Found> {
    let line = line_start(t, at);
    let mut quotes = Vec::new();
    let mut is_escaped = false;
    for (i, c) in t[line..line_end(t, at)].char_indices() {
        if c == quote && !is_escaped {
            quotes.push(line + i);
        }
        is_escaped = c == '\\' && !is_escaped;
    }
    let (open, close) = if let Some(n) = quotes.iter().position(|q| *q == at) {
        // Which one of a pair it is only the line from its start tells.
        let open = n - n % 2;
        (quotes[open], *quotes.get(open + 1)?)
    } else {
        let after = quotes.iter().position(|q| *q > at)?;
        match after.checked_sub(1) {
            Some(before) => (quotes[before], quotes[after]),
            None => (quotes[after], *quotes.get(after + 1)?),
        }
    };
    let (mut start, mut end) = (open, close + quote.len_utf8());
    if around {
        let white = |c: char| c == ' ' || c == '\t';
        let rest = &t[end..line_end(t, at)];
        let after = rest.len() - rest.trim_start_matches(white).len();
        if after > 0 {
            end += after;
        } else {
            start = line + t[line..start].trim_end_matches(white).len();
        }
    } else if count < 2 {
        start = open + quote.len_utf8();
        end = close;
    }
    Some(Found {
        start,
        end,
        lines: false,
    })
}

fn block(
    t: &str,
    from: usize,
    to: usize,
    (open, close): (char, char),
    around: bool,
    count: usize,
    grows: bool,
) -> Option<Found> {
    let mut start = if char_at(t, from) == Some(open) && !grows {
        from
    } else {
        // Outside of any it's the next one.
        let ahead = || t[to..].find(open).map(|i| to + i);
        opening(t, from, open, close, 1).or_else(ahead)?
    };
    let to = to.max(start);
    let mut left = count - 1;
    loop {
        let end = closing(t, start + 1, open, close, 1)?;
        let is_bigger = !grows
            || (end >= to && {
                let inner = inside(t, start, end);
                around || inner.start < from || inner.end > next(t, to)
            });
        if left == 0 && is_bigger && end >= to {
            if around {
                return Some(Found {
                    start,
                    end: end + 1,
                    lines: false,
                });
            }
            return Some(inside(t, start, end));
        }
        if is_bigger {
            left = left.saturating_sub(1);
        }
        start = opening(t, start, open, close, 1)?;
    }
}

/// What is between two brackets. On lines of their own they leave whole lines.
fn inside(t: &str, open: usize, close: usize) -> Found {
    let mut start = open + 1;
    if start < close && t[start..].starts_with('\n') {
        start += 1;
    }
    let line = line_start(t, close);
    let mut end = close;
    if line > start && t[line..close].trim_matches([' ', '\t']).is_empty() {
        end = line;
    }
    Found {
        start: start.min(end),
        end,
        lines: false,
    }
}

fn tag(
    t: &str,
    at: usize,
    around: bool,
    count: usize,
    grown: Option<(usize, usize)>,
) -> Option<Found> {
    let mut open: Vec<(&str, usize, usize)> = Vec::new();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(i) = t[from..].find('<').map(|i| from + i) {
        from = i + 1;
        let Some(end) = t[i..].find('>').map(|e| i + e + 1) else {
            break;
        };
        let inner = &t[i + 1..end - 1];
        let (name, is_end) = match inner.strip_prefix('/') {
            Some(name) => (name.trim(), true),
            None => (inner.split_whitespace().next().unwrap_or(""), false),
        };
        if !name.starts_with(char::is_alphabetic) || inner.ends_with('/') {
            continue;
        }
        from = end;
        if !is_end {
            open.push((name, i, end));
        } else if let Some(n) = open.iter().rposition(|o| o.0.eq_ignore_ascii_case(name)) {
            let (_, start, inner) = open[n];
            open.truncate(n);
            found.push(if around {
                (start, end, start, end)
            } else {
                (inner, i, start, end)
            });
        }
    }
    let (a, b) = grown.unwrap_or((at, at));
    // Inner ones close first, so they come first.
    let mut fitting = found.into_iter().filter(|(start, end, first, last)| {
        *first <= a && b < *last && grown.is_none_or(|(a, b)| *start < a || *end > next(t, b))
    });
    let (start, end, ..) = fitting.nth(count - 1)?;
    Some(Found {
        start,
        end,
        lines: false,
    })
}
