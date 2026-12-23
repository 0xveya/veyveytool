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
                let mut score = 0;
                for atom in &pattern.atoms {
                    let mut find = |text: &Utf32String| atom.score(text.slice(..), matcher);
                    let (in_title, in_detail) = (find(title), find(detail));
                    if atom.negative {
                        in_title.and(in_detail)?;
                    } else {
                        // A match in the title counts double.
                        let title = in_title.map(|score| u32::from(score) * 2);
                        score += title.max(in_detail.map(u32::from))?;
                    }
                }
                Some((score, title.len(), row))
            })
            .collect();
        if !pattern.atoms.is_empty() {
            found.sort_unstable_by_key(|&(score, len, row)| (u32::MAX - score, len, row));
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
}
