#![doc = include_str!("../README.md")]
use nucleo_matcher::{
    Config, Matcher, Utf32String,
    pattern::{CaseMatching, Normalization, Pattern},
};
use std::ops::Range;

pub struct Finder {
    matcher: Matcher,
    pattern: Pattern,
    rows: Vec<(Utf32String, Utf32String)>,
}

impl Default for Finder {
    fn default() -> Self {
        Self {
            matcher: Matcher::new(Config::DEFAULT.match_paths()),
            pattern: Pattern::default(),
            rows: Vec::new(),
        }
    }
}

impl Finder {
    pub fn set_rows<T: AsRef<str>, D: AsRef<str>>(
        &mut self,
        rows: impl IntoIterator<Item = (T, D)>,
    ) {
        self.rows = rows
            .into_iter()
            .map(|(title, detail)| (text(title.as_ref()), text(detail.as_ref())))
            .collect();
    }

    /// The rows matching `query`, best first; all of them, in order, if it's
    /// empty.
    pub fn search(&mut self, query: &str) -> Vec<usize> {
        self.search_ranked(query, |_| 0)
    }

    /// Like [`search`](Self::search), with the rows of a lower `rank` before
    /// others that match as well.
    pub fn search_ranked(&mut self, query: &str, rank: impl Fn(usize) -> u8) -> Vec<usize> {
        self.pattern
            .reparse(query, CaseMatching::Smart, Normalization::Smart);
        let Self {
            matcher,
            pattern,
            rows,
        } = self;
        let mut found: Vec<_> = rows
            .iter()
            .enumerate()
            .filter_map(|(row, (title, detail))| {
                let score = score_atoms(matcher, pattern, title, detail)?;
                Some((score, rank(row), title.len(), row))
            })
            .collect();
        if !pattern.atoms.is_empty() {
            found.sort_unstable_by_key(|&(score, rank, len, row)| {
                (u32::MAX - score, rank, len, row)
            });
        }
        found.into_iter().map(|(.., row)| row).collect()
    }

    /// The parts of a row's title and detail the last query matched, as byte
    /// ranges. A word found in the title isn't marked in the detail too.
    pub fn marks(&mut self, title: &str, detail: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
        let texts = [text(title), text(detail)];
        let mut marked = [Vec::new(), Vec::new()];
        for atom in self.pattern.atoms.iter().filter(|atom| !atom.negative) {
            for (text, marked) in texts.iter().zip(&mut marked) {
                if atom
                    .indices(text.slice(..), &mut self.matcher, marked)
                    .is_some()
                {
                    break;
                }
            }
        }
        let [in_title, in_detail] = marked;
        (ranges(title, in_title), ranges(detail, in_detail))
    }
}

/// Score a single `(title, detail)` pair against `pattern`; titles count double.
fn score_atoms(
    matcher: &mut Matcher,
    pattern: &Pattern,
    title: &Utf32String,
    detail: &Utf32String,
) -> Option<u32> {
    let mut score = 0u32;
    for atom in &pattern.atoms {
        let in_title = atom.score(title.slice(..), matcher);
        let in_detail = atom.score(detail.slice(..), matcher);
        if atom.negative {
            in_title.and(in_detail)?;
        } else {
            let title_score = in_title.map(|s| u32::from(s) * 2);
            score += title_score.max(in_detail.map(u32::from))?;
        }
    }
    Some(score)
}

/// Tells which texts match every whitespace-separated atom of `query`
/// (case-insensitive, using the same `nucleo` matcher as [`Finder`]). Reading
/// the query costs more than a match, so make one for a whole list.
pub fn filter(query: &str) -> impl FnMut(&str) -> bool + use<> {
    let pattern = Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart);
    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    let empty = Utf32String::default();
    move |haystack| score_atoms(&mut matcher, &pattern, &text(haystack), &empty).is_some()
}

/// Score `(id, title, detail)` rows against `query` (case-insensitive),
/// returning `(score, id)` for every matching row in input order.
pub fn score_rows<'a>(
    rows: impl IntoIterator<Item = (usize, &'a str, &'a str)>,
    query: &str,
) -> Vec<(u32, usize)> {
    let pattern = Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart);
    if pattern.atoms.is_empty() {
        return rows.into_iter().map(|(id, _, _)| (0, id)).collect();
    }
    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    rows.into_iter()
        .filter_map(|(id, title, detail)| {
            let score = score_atoms(&mut matcher, &pattern, &text(title), &text(detail))?;
            Some((score, id))
        })
        .collect()
}

/// How far `name` is from what was typed, or nothing if it's something else.
/// Smaller is closer. Case, spaces and signs don't count, and up to one letter
/// in three may be wrong, missing, too many or swapped with the next one, so a
/// name is found by a part of it and with typos.
pub fn distance(typed: &str, name: &str) -> Option<u32> {
    let letters = |text: &str| -> Vec<char> {
        (text.chars().filter(|c| c.is_alphanumeric()))
            .flat_map(char::to_lowercase)
            .collect()
    };
    let (mut typed, name) = (letters(typed), letters(name));
    // More than any name has.
    typed.truncate(64);
    if typed.is_empty() || name.is_empty() {
        return None;
    }
    let typos = typos(&typed, &name);
    if typos * 3 > typed.len() * SLIP {
        return None;
    }
    // A typo is worse than any number of letters around it.
    let around = name.len().abs_diff(typed.len()).min(98) as u32;
    let is_start = name.starts_with(&typed);
    Some(typos as u32 * 100 + around * 2 + u32::from(!is_start))
}

/// What a letter that's missing, too many or swapped with the next one costs.
const SLIP: usize = 2;
/// A wrong letter is more often another name.
const WRONG: usize = 3;

/// The cheapest changes that make `typed` a part of `name`.
fn typos(typed: &[char], name: &[char]) -> usize {
    // One row per letter typed, one column per letter of the name. The part
    // may begin and end anywhere, so the first row costs nothing.
    let mut before = vec![0; name.len() + 1];
    let mut last = before.clone();
    for (row, letter) in typed.iter().enumerate() {
        let mut now = vec![(row + 1) * SLIP; name.len() + 1];
        for column in 1..=name.len() {
            let other = name[column - 1];
            let changed = last[column - 1] + if other == *letter { 0 } else { WRONG };
            now[column] = changed.min(last[column] + SLIP).min(now[column - 1] + SLIP);
            let is_swapped =
                row > 0 && column > 1 && typed[row - 1] == other && name[column - 2] == *letter;
            if is_swapped {
                now[column] = now[column].min(before[column - 2] + SLIP);
            }
        }
        before = std::mem::replace(&mut last, now);
    }
    last.into_iter().min().unwrap_or(typed.len() * SLIP)
}

/// One element per `char`; nucleo's own conversion has one per grapheme, which
/// would make its indices hard to find in the text again.
fn text(text: &str) -> Utf32String {
    if text.is_ascii() {
        text.into()
    } else {
        Utf32String::Unicode(text.chars().collect())
    }
}

fn ranges(text: &str, mut marked: Vec<u32>) -> Vec<Range<usize>> {
    marked.sort_unstable();
    marked.dedup();
    let mut marked = marked.into_iter().peekable();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (index, (start, c)) in text.char_indices().enumerate() {
        if marked.next_if(|mark| *mark as usize == index).is_none() {
            continue;
        }
        let end = start + c.len_utf8();
        match ranges.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => ranges.push(start..end),
        }
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finder(rows: &[(&str, &str)]) -> Finder {
        let mut finder = Finder::default();
        finder.set_rows(rows.iter().copied());
        finder
    }

    #[test]
    fn finds_what_bawas_finder_does() {
        let mut finder = finder(&[
            ("Altus Plateau/Godskin Apostle.sl2", ""),
            ("Mt. Gelmir/Godskin Noble.sl2", ""),
            ("Altus Plateau/Leyndell/Goldfrey.sl2", ""),
        ]);
        assert_eq!(finder.search("godnob"), [1]);
        assert_eq!(finder.search("Godnob"), [1]);
        assert_eq!(finder.search("GODNOB"), [0; 0]);
        assert_eq!(finder.search("altus !god"), [2]);
        assert_eq!(finder.search("^mt"), [1]);
        assert_eq!(finder.search(""), [0, 1, 2]);
    }

    #[test]
    fn titles_beat_details_and_short_titles_long_ones() {
        let mut finder = finder(&[
            ("Kindled bonfire", "Quelaag"),
            ("Quelaag's Domain", "bonfire"),
            ("Quelaag", "boss"),
        ]);
        assert_eq!(finder.search("quelaag"), [2, 1, 0]);
        assert_eq!(finder.search("quel bon"), [1, 0]);
        assert_eq!(finder.search("quelaag !boss"), [1, 0]);
        let last = |row| u8::from(row == 2);
        assert_eq!(finder.search_ranked("quelaag", last), [1, 2, 0]);
    }

    #[test]
    fn marks_are_byte_ranges() {
        let mut finder = finder(&[("türkçe bölüm", "Ana profil")]);
        assert_eq!(finder.search("ürk ana"), [0]);
        let (title, detail) = finder.marks("türkçe bölüm", "Ana profil");
        assert_eq!(&"türkçe bölüm"[title[0].clone()], "ürk");
        assert_eq!(title.len(), 1);
        assert_eq!(detail.len(), 1);
        assert_eq!(detail[0], 0..3);
        // Combining characters don't shift what comes after them.
        finder.search("boss");
        let name = "e\u{301}e\u{301} boss";
        assert_eq!(&name[finder.marks(name, "").0[0].clone()], "boss");
    }

    #[test]
    fn a_filter_and_score_rows_use_the_same_matcher() {
        assert!(filter("elden hlth")("Health · Elden Ring"));
        assert!(filter("FIRELINK")("Firelink Shrine"));
        assert!(!filter("health")("Travel · Elden Ring"));
        let scored = score_rows(
            [(0, "Kindled bonfire", "Quelaag"), (1, "Quelaag", "boss")],
            "quelaag",
        );
        assert_eq!(scored.len(), 2);
        assert!(scored[1].0 > scored[0].0);
    }

    #[test]
    fn a_name_is_found_by_parts_and_with_typos() {
        for (typed, name) in [
            ("catjma", "catJAM"),
            ("cat jam", "catJAM"),
            ("ctjam", "catJAM"),
            ("caatjam", "catJAM"),
            ("hapy", "peepoHappy"),
            ("JAM", "catJAM"),
            ("ayaya", "AYAYA"),
        ] {
            assert!(distance(typed, name).is_some(), "{typed} {name}");
        }
        for (typed, name) in [("catjam", "Sadge"), ("", "Sadge"), ("ab", "Sadge")] {
            assert_eq!(distance(typed, name), None, "{typed} {name}");
        }
        let mut names = ["catJAMMER", "RatJAM", "catJAM", "blackcatJAM", "Sadge"];
        names.sort_by_key(|name| distance("catjam", name).unwrap_or(u32::MAX));
        assert_eq!(
            names,
            ["catJAM", "catJAMMER", "blackcatJAM", "RatJAM", "Sadge"]
        );
        assert!(distance("peepo hapy", "peepoHappy") < distance("peepo hapy", "peepoCapy"));
    }
}
