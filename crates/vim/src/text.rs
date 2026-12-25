//! Places in a text. Lines are what is between the newlines, so a text always
//! has at least one, and a place on a line may be its end (its newline).
use unicode_segmentation::UnicodeSegmentation as _;

pub fn line_start(t: &str, i: usize) -> usize {
    t[..i].rfind('\n').map_or(0, |at| at + 1)
}

pub fn line_end(t: &str, i: usize) -> usize {
    t[i..].find('\n').map_or(t.len(), |at| i + at)
}

/// The number of the line `i` is on, from 0.
pub fn line_of(t: &str, i: usize) -> usize {
    t.as_bytes()[..i].iter().filter(|b| **b == b'\n').count()
}

pub fn last_line(t: &str) -> usize {
    line_of(t, t.len())
}

/// Where a line starts; the last one for numbers after it.
pub fn start_of(t: &str, line: usize) -> usize {
    if line == 0 {
        return 0;
    }
    let mut last = 0;
    for (n, (at, _)) in t.match_indices('\n').enumerate() {
        last = at + 1;
        if n + 1 == line {
            break;
        }
    }
    last
}

pub fn char_at(t: &str, i: usize) -> Option<char> {
    t[i..].chars().next()
}

/// The place after `i`, which may be the next line.
pub fn next(t: &str, i: usize) -> usize {
    if i >= t.len() {
        return t.len();
    }
    if t.as_bytes()[i] == b'\n' {
        return i + 1;
    }
    let line = &t[i..line_end(t, i)];
    i + line.graphemes(true).next().map_or(0, str::len)
}

/// The place before `i`, which may be the end of the line before.
pub fn prev(t: &str, i: usize) -> usize {
    let start = line_start(t, i);
    if i == start {
        return i.saturating_sub(1);
    }
    i - t[start..i].graphemes(true).next_back().map_or(0, str::len)
}

/// The first place of the line that isn't white, or its end.
pub fn first_word(t: &str, i: usize) -> usize {
    let start = line_start(t, i);
    let line = &t[start..line_end(t, i)];
    start + (line.len() - line.trim_start_matches([' ', '\t']).len())
}

pub fn column(t: &str, i: usize) -> usize {
    t[line_start(t, i)..i].graphemes(true).count()
}

/// The place in the column of the line `start` begins, or the line's end.
pub fn at_column(t: &str, start: usize, column: usize) -> usize {
    let end = line_end(t, start);
    let mut places = t[start..end].grapheme_indices(true);
    places.nth(column).map_or(end, |(at, _)| start + at)
}

/// In normal mode the cursor is on a character, not after the last one.
pub fn on_char(t: &str, i: usize) -> usize {
    if i == line_end(t, i) && i > line_start(t, i) {
        prev(t, i)
    } else {
        i
    }
}

pub fn is_empty_line(t: &str, i: usize) -> bool {
    line_start(t, i) == line_end(t, i)
}

pub fn is_blank_line(t: &str, i: usize) -> bool {
    t[line_start(t, i)..line_end(t, i)].trim().is_empty()
}

/// The part that differs: where it is in `a`, and what is there in `b`.
pub fn difference<'b>(a: &str, b: &'b str) -> Option<(std::ops::Range<usize>, &'b str)> {
    if a == b {
        return None;
    }
    let same = |(a, b): &(u8, u8)| a == b;
    let mut from = a.bytes().zip(b.bytes()).take_while(same).count();
    while !a.is_char_boundary(from) || !b.is_char_boundary(from) {
        from -= 1;
    }
    let most = a.len().min(b.len()) - from;
    let ends = a.bytes().rev().zip(b.bytes().rev());
    let mut tail = ends.take(most).take_while(same).count();
    while !a.is_char_boundary(a.len() - tail) || !b.is_char_boundary(b.len() - tail) {
        tail -= 1;
    }
    Some((from..a.len() - tail, &b[from..b.len() - tail]))
}
