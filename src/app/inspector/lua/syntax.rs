//! A small Lua highlighter for reconstructed source.
use super::super::*;
use std::ops::Range;

/// Highlighted text of one flowchart line.
pub(in crate::app::inspector) struct Line {
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
}

impl Line {
    pub fn element(&self) -> StyledText {
        StyledText::new(self.text.clone()).with_highlights(self.highlights.clone())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Keyword,
    String,
    Number,
    Comment,
    Call,
}

impl Kind {
    fn style(self) -> HighlightStyle {
        HighlightStyle {
            color: Some(
                rgb(match self {
                    Self::Keyword => DECISION.get(),
                    Self::String => GOOD.get(),
                    Self::Number => ATTACK.get(),
                    Self::Comment => MUTED.get(),
                    Self::Call => ink(0x86b9ed),
                })
                .into(),
            ),
            ..Default::default()
        }
    }
}

/// Lua's long strings and comments allow any number of equals signs.
fn long_end(text: &str, start: usize) -> Option<usize> {
    let tail = text.get(start..)?.strip_prefix('[')?;
    let equals = tail.bytes().take_while(|b| *b == b'=').count();
    if tail.as_bytes().get(equals) != Some(&b'[') {
        return None;
    }
    let content = start + equals + 2;
    let close = format!("]{}]", "=".repeat(equals));
    Some(
        text[content..]
            .find(&close)
            .map_or(text.len(), |i| content + i + close.len()),
    )
}

/// The end of the quoted string at `start`, or of the text if it never closes.
fn quoted_end(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = (i + 2).min(bytes.len());
        } else if bytes[i] == quote {
            return i + 1;
        } else {
            i += 1;
        }
    }
    i
}

/// The end of the number at `start`; `..` after it is the concat operator.
fn number_end(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len()
        && (bytes[i].is_ascii_alphanumeric()
            || (bytes[i] == b'.' && bytes.get(i + 1) != Some(&b'.'))
            || (matches!(bytes[i], b'+' | b'-')
                && matches!(bytes[i - 1], b'e' | b'E' | b'p' | b'P')))
    {
        i += 1;
    }
    i
}

pub(super) fn tokens(text: &str) -> Vec<(Range<usize>, Kind)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        let kind = if text[i..].starts_with("--") {
            i = long_end(text, i + 2)
                .unwrap_or_else(|| text[i..].find('\n').map_or(text.len(), |n| i + n));
            Some(Kind::Comment)
        } else if let Some(end) = long_end(text, i) {
            i = end;
            Some(Kind::String)
        } else if matches!(bytes[i], b'\'' | b'"') {
            i = quoted_end(bytes, i);
            Some(Kind::String)
        } else if bytes[i].is_ascii_digit()
            || (bytes[i] == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            i = number_end(bytes, i);
            Some(Kind::Number)
        } else if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            match &text[start..i] {
                "and" | "break" | "do" | "else" | "elseif" | "end" | "false" | "for"
                | "function" | "if" | "in" | "local" | "nil" | "not" | "or" | "repeat"
                | "return" | "then" | "true" | "until" | "while" | "goto" => Some(Kind::Keyword),
                _ if text[i..].trim_start().starts_with('(') => Some(Kind::Call),
                _ => None,
            }
        } else {
            i += text[i..].chars().next().expect("character").len_utf8();
            None
        };
        if let Some(kind) = kind {
            out.push((start..i, kind));
        }
    }
    out
}

pub(super) fn spans_for_range(
    tokens: &[(Range<usize>, Kind)],
    range: &Range<usize>,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut out = Vec::new();
    let mut end = range.start;
    let first = tokens.partition_point(|(r, _)| r.end <= range.start);
    for (r, kind) in tokens[first..]
        .iter()
        .take_while(|(r, _)| r.start < range.end)
    {
        let start = r.start.max(range.start);
        if start > end {
            out.push((end..start, HighlightStyle::default()));
        }
        end = r.end.min(range.end);
        out.push((start..end, kind.style()));
    }
    if end < range.end {
        out.push((end..range.end, HighlightStyle::default()));
    }
    out
}

/// Tokenize a function's node text once, retaining spans for each rendered line.
pub(in crate::app::inspector) fn highlight(lines: &[String]) -> Vec<Line> {
    let source = lines.join("\n");
    let toks = tokens(&source);
    let mut offset = 0;
    lines
        .iter()
        .map(|text| {
            let highlights = spans_for_range(&toks, &(offset..offset + text.len()))
                .into_iter()
                .map(|(r, style)| (r.start - offset..r.end - offset, style))
                .collect();
            offset += text.len() + 1;
            Line {
                text: text.clone().into(),
                highlights,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Kind, spans_for_range, tokens};

    #[test]
    fn lua_spans_preserve_strings_comments_and_byte_boundaries() {
        let source = "local n = 0x20\n--[=[ comment\nreturn 5 ]=]\nai:Attack(1e-2, 'é\\\'') -- end\nreturn [==[text]==]";
        let spans = tokens(source);
        assert_eq!(
            spans
                .iter()
                .map(|(r, k)| (&source[r.clone()], *k))
                .collect::<Vec<_>>(),
            vec![
                ("local", Kind::Keyword),
                ("0x20", Kind::Number),
                ("--[=[ comment\nreturn 5 ]=]", Kind::Comment),
                ("Attack", Kind::Call),
                ("1e-2", Kind::Number),
                ("'é\\\''", Kind::String),
                ("-- end", Kind::Comment),
                ("return", Kind::Keyword),
                ("[==[text]==]", Kind::String),
            ]
        );
        let styles = spans_for_range(&spans, &(0..source.len()));
        assert_eq!(styles.first().unwrap().0.start, 0);
        assert_eq!(styles.last().unwrap().0.end, source.len());
        assert!(styles.windows(2).all(|s| s[0].0.end == s[1].0.start));
    }

    #[test]
    fn unfinished_strings_and_concats_stay_in_bounds() {
        let kinds = |source: &str| -> Vec<(String, Kind)> {
            tokens(source)
                .into_iter()
                .map(|(range, kind)| (source[range].to_owned(), kind))
                .collect()
        };
        assert_eq!(kinds("'open\\"), [("'open\\".to_owned(), Kind::String)]);
        assert_eq!(
            kinds("1..'a'"),
            [
                ("1".to_owned(), Kind::Number),
                ("'a'".to_owned(), Kind::String)
            ]
        );
        assert_eq!(
            kinds("--[[ open"),
            [("--[[ open".to_owned(), Kind::Comment)]
        );
    }
}
