//! Which way each letter of a line is read, after the rules of Unicode for text
//! in both directions: <https://www.unicode.org/reports/tr9/>. Without marks
//! that set a direction, which names of saves don't have.

/// What the rules want to know about a letter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    /// Read from left to right.
    Left,
    Hebrew,
    Arabic,
    Digit,
    ArabicDigit,
    /// Plus and minus.
    Sign,
    /// Next to a number it belongs to it, like a percent sign.
    Unit,
    /// Between two digits, like a point.
    Separator,
    /// Drawn on the letter before.
    Mark,
    Space,
    Other,
}

fn kind(letter: char) -> Kind {
    match letter as u32 {
        0x30..=0x39 | 0xb2 | 0xb3 | 0xb9 | 0x6f0..=0x6f9 | 0x2070..=0x2079 | 0x2080..=0x2089 => {
            Kind::Digit
        }
        0x2b | 0x2d | 0x207a | 0x207b | 0x208a | 0x208b | 0x2212 => Kind::Sign,
        0x23..=0x25 | 0xa2..=0xa5 | 0xb0 | 0xb1 | 0x66a | 0x2030..=0x2034 | 0x20a0..=0x20cf => {
            Kind::Unit
        }
        0x2c | 0x2e | 0x2f | 0x3a | 0xa0 | 0x60c | 0x202f | 0x2044 => Kind::Separator,
        0x9..=0xd | 0x20 | 0x1680 | 0x2000..=0x200a | 0x2028 | 0x205f | 0x3000 => Kind::Space,
        0x300..=0x36f
        | 0x483..=0x489
        | 0x591..=0x5bd
        | 0x5bf
        | 0x5c1
        | 0x5c2
        | 0x5c4
        | 0x5c5
        | 0x5c7
        | 0x610..=0x61a
        | 0x64b..=0x65f
        | 0x670
        | 0x6d6..=0x6dc
        | 0x6df..=0x6e4
        | 0x6e7
        | 0x6e8
        | 0x6ea..=0x6ed
        | 0x711
        | 0x730..=0x74a
        | 0x7a6..=0x7b0
        | 0x8d3..=0x8e1
        | 0x8e3..=0x902
        | 0x200b..=0x200d
        | 0x20d0..=0x20f0
        | 0xfb1e
        | 0xfe00..=0xfe0f
        | 0xfe20..=0xfe2f => Kind::Mark,
        0x600..=0x605 | 0x660..=0x669 | 0x66b | 0x66c | 0x6dd | 0x8e2 => Kind::ArabicDigit,
        0x606 | 0x607 | 0x60e | 0x60f | 0x6de | 0x6e9 | 0xfb29 | 0xfd3e | 0xfd3f => Kind::Other,
        0x590..=0x5ff | 0x7c0..=0x85f | 0x200f | 0xfb1d..=0xfb4f | 0x10800..=0x10fff => {
            Kind::Hebrew
        }
        0x600..=0x7bf | 0x860..=0x8ff | 0xfb50..=0xfdff | 0xfe70..=0xfefe | 0x1ec70..=0x1eeff => {
            Kind::Arabic
        }
        0x1e800..=0x1efff => Kind::Hebrew,
        0x200e => Kind::Left,
        // Letters of all other scripts, and signs between them that count as one.
        _ if letter.is_alphanumeric() || (0x900..0x2000).contains(&(letter as u32)) => Kind::Left,
        _ => Kind::Other,
    }
}

/// The level of a line and of each byte of it: odd ones are read from right to
/// left. `None` if all of it is read from left to right.
pub fn levels(text: &str) -> Option<(u8, Vec<u8>)> {
    let kinds: Vec<Kind> = text.chars().map(kind).collect();
    let is_backwards = |kind: &Kind| matches!(kind, Kind::Hebrew | Kind::Arabic);
    let turns = |kind: &Kind| is_backwards(kind) || *kind == Kind::ArabicDigit;
    if !kinds.iter().any(turns) {
        return None;
    }
    let first = kinds
        .iter()
        .find(|kind| **kind == Kind::Left || is_backwards(kind));
    let line = u8::from(first.is_some_and(is_backwards));
    let resolved = resolve(&kinds, text, line);
    let mut levels: Vec<u8> = (resolved.iter())
        .map(|kind| match kind {
            Kind::Left => line.next_multiple_of(2),
            Kind::Hebrew => 1,
            _ => 2,
        })
        .collect();
    // Spaces at the end stay there.
    let end = kinds.iter().rposition(|kind| *kind != Kind::Space);
    levels[end.map_or(0, |end| end + 1)..].fill(line);
    let letters = text.chars().zip(levels);
    let levels = letters.flat_map(|(letter, level)| std::iter::repeat_n(level, letter.len_utf8()));
    Some((line, levels.collect()))
}

/// Leaves only `Left`, `Hebrew` for all that is read from right to left, and
/// the digits. The names of the rules are those of Unicode.
fn resolve(kinds: &[Kind], text: &str, line: u8) -> Vec<Kind> {
    use Kind::{Arabic, ArabicDigit, Digit, Hebrew, Left, Mark, Other, Separator, Sign, Unit};
    let mut kinds = kinds.to_vec();
    let own = if line == 1 { Hebrew } else { Left };
    // W1 to W3
    let (mut before, mut strong) = (own, own);
    for kind in &mut kinds {
        if *kind == Mark {
            *kind = before;
        }
        before = *kind;
        match *kind {
            Left | Hebrew | Arabic => strong = *kind,
            Digit if strong == Arabic => *kind = ArabicDigit,
            _ => {}
        }
        if *kind == Arabic {
            *kind = Hebrew;
        }
    }
    // W4
    for at in 1..kinds.len().max(1) - 1 {
        let (before, after) = (kinds[at - 1], kinds[at + 1]);
        let joins = match kinds[at] {
            Sign => before == Digit,
            Separator => before == Digit || before == ArabicDigit,
            _ => false,
        };
        if joins && before == after {
            kinds[at] = before;
        }
    }
    // W5 and W6
    let mut at = 0;
    while at < kinds.len() {
        let units = kinds[at..].iter().take_while(|kind| **kind == Unit).count();
        let is_beside = at
            .checked_sub(1)
            .is_some_and(|before| kinds[before] == Digit)
            || kinds.get(at + units) == Some(&Digit);
        kinds[at..at + units].fill(if is_beside { Digit } else { Other });
        at += units.max(1);
    }
    // W7
    strong = own;
    for kind in &mut kinds {
        match *kind {
            Left | Hebrew => strong = *kind,
            Digit if strong == Left => *kind = Left,
            Digit | ArabicDigit => {}
            _ => *kind = Other,
        }
    }
    brackets(&mut kinds, text, own);
    // N1 and N2
    let side = |kind: Option<&Kind>| match kind {
        None => own,
        Some(Left) => Left,
        Some(_) => Hebrew,
    };
    let mut at = 0;
    while at < kinds.len() {
        let others = kinds[at..]
            .iter()
            .take_while(|kind| **kind == Other)
            .count();
        let before = side(at.checked_sub(1).map(|before| &kinds[before]));
        let after = side(kinds.get(at + others));
        kinds[at..at + others].fill(if before == after { before } else { own });
        at += others.max(1);
    }
    kinds
}

/// N0: a pair of brackets goes with what is in it, if that is all one way.
fn brackets(kinds: &mut [Kind], text: &str, own: Kind) {
    const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
    let mut open: Vec<(char, usize)> = Vec::new();
    let mut pairs = Vec::new();
    for (at, letter) in text.chars().enumerate() {
        if kinds[at] != Kind::Other {
            continue;
        }
        if let Some((_, end)) = PAIRS.iter().find(|(start, _)| *start == letter) {
            open.push((*end, at));
        } else if let Some(place) = open.iter().rposition(|(end, _)| *end == letter) {
            pairs.push((open[place].1, at));
            open.truncate(place);
        }
    }
    pairs.sort_unstable();
    let way = |kind: &Kind| match kind {
        Kind::Other => None,
        Kind::Left => Some(Kind::Left),
        _ => Some(Kind::Hebrew),
    };
    for (start, end) in pairs {
        let mut inside = kinds[start + 1..end].iter().filter_map(way).peekable();
        if inside.peek().is_none() {
            continue;
        }
        let to = if inside.any(|kind| kind == own) {
            own
        } else {
            // All of it goes the other way, which only counts if the text
            // before does too.
            kinds[..start].iter().rev().find_map(way).unwrap_or(own)
        };
        (kinds[start], kinds[end]) = (to, to);
    }
}

/// The order in which parts of a line with these levels stand on the display.
pub fn visual_order(levels: &[u8]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let highest = levels.iter().copied().max().unwrap_or(0);
    for level in (1..=highest).rev() {
        let mut at = 0;
        while at < order.len() {
            let is_in = |place: &&usize| levels[**place] >= level;
            let length = order[at..].iter().take_while(is_in).count();
            order[at..at + length].reverse();
            at += length + 1;
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::{levels, visual_order};
    use unicode_bidi::BidiInfo;

    /// Every line of these, two of them beside each other, and three.
    const PARTS: [&str; 24] = [
        "Save",
        " ",
        "طارق",
        "123",
        "(",
        ")",
        "ניסיון",
        "·",
        "/",
        "12.5%",
        "-",
        "٣٤",
        ",",
        "Алина",
        "剣士",
        "+",
        "$",
        "\u{5b8}",
        "é",
        "e\u{301}",
        "?",
        "1,234",
        "🏆",
        "[",
    ];

    fn check(text: &str) {
        let theirs = BidiInfo::new(text, None);
        let Some(line) = theirs.paragraphs.first() else {
            return;
        };
        let (own, all) = levels(text).unwrap_or_else(|| (0, vec![0; text.len()]));
        let end = text.trim_end().len();
        let known: Vec<u8> = theirs.levels.iter().map(|level| level.number()).collect();
        assert_eq!(own, line.level.number(), "{text:?}");
        assert_eq!(all[..end], known[..end], "{text:?}");
        assert!(all[end..].iter().all(|level| *level == own));
    }

    #[test]
    fn letters_have_the_same_levels_as_with_a_crate_for_it() {
        for a in PARTS {
            for b in PARTS {
                for c in PARTS {
                    check(&format!("{a}{b}{c}"));
                    check(&format!("Save {a} {b}{c} (DS3)"));
                    check(&format!("طارق{a}{b} {c}"));
                }
            }
        }
        assert!(levels("Save 2 · Алина").is_none());
    }

    #[test]
    fn numbers_in_text_from_the_right_stay_readable() {
        assert_eq!(visual_order(&[0, 1, 2, 1, 0]), [0, 3, 2, 1, 4]);
        assert_eq!(visual_order(&[2, 1]), [1, 0]);
        assert_eq!(visual_order(&[]), [0_usize; 0]);
    }
}
