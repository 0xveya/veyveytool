#![doc = include_str!("../README.md")]
use regex::{Regex, RegexBuilder};
use std::ops::Range;

/// A line that has what was looked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// Which of the texts it's in.
    pub text: usize,
    /// The number of the line, from 1.
    pub number: usize,
    /// Where the line is in its text.
    pub range: Range<usize>,
    /// What matched, as parts of the line.
    pub marks: Vec<Range<usize>>,
}

/// `query` as a regular expression, or as plain text if it isn't one. Capital
/// letters only matter if it has some.
fn pattern(query: &str) -> Option<Regex> {
    let build = |text: &str| {
        RegexBuilder::new(text)
            .case_insensitive(!query.chars().any(char::is_uppercase))
            .size_limit(1 << 20)
            .build()
    };
    build(query).or_else(|_| build(&regex::escape(query))).ok()
}

/// The first `most` lines with `query`, in the order of the texts.
pub fn find<'a>(texts: impl IntoIterator<Item = &'a str>, query: &str, most: usize) -> Vec<Line> {
    let query = query.trim();
    let mut found = Vec::new();
    if query.is_empty() {
        return found;
    }
    let Some(pattern) = pattern(query) else {
        return found;
    };
    for (index, text) in texts.into_iter().enumerate() {
        let mut at = 0;
        for (row, line) in text.split('\n').enumerate() {
            let range = at..at + line.len();
            at = range.end + 1;
            let marks: Vec<_> = (pattern.find_iter(line))
                .map(|found| found.range())
                .filter(|range| !range.is_empty())
                .collect();
            if marks.is_empty() {
                continue;
            }
            found.push(Line {
                text: index,
                number: row + 1,
                range,
                marks,
            });
            if found.len() == most {
                return found;
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::find;

    const NOTES: [&str; 3] = [
        "# Margit\nroll left\n\nRoll again",
        "",
        "über den Roll(back)",
    ];

    fn lines(query: &str) -> Vec<(usize, usize, &'static str)> {
        let found = find(NOTES, query, 100).into_iter();
        let marked =
            |line: &super::Line| &NOTES[line.text][line.range.clone()][line.marks[0].clone()];
        found
            .map(|line| (line.text, line.number, marked(&line)))
            .collect()
    }

    #[test]
    fn finds_every_line_of_every_text() {
        assert_eq!(
            lines("roll"),
            [(0, 2, "roll"), (0, 4, "Roll"), (2, 1, "Roll")]
        );
        // A capital letter is meant.
        assert_eq!(lines("Roll"), [(0, 4, "Roll"), (2, 1, "Roll")]);
        assert_eq!(lines("ÜBER"), []);
        assert_eq!(lines("über"), [(2, 1, "über")]);
    }

    #[test]
    fn takes_patterns_and_what_only_looks_like_one() {
        assert_eq!(lines("^roll .*t$"), [(0, 2, "roll left")]);
        assert_eq!(lines("l(b"), [(2, 1, "l(b")]);
        // Matches nothing anywhere, so it finds nothing.
        assert_eq!(lines("x*"), []);
        assert_eq!(lines("  "), []);
    }

    #[test]
    fn stops_after_enough() {
        assert_eq!(find(NOTES, "roll", 2).len(), 2);
    }
}
