//! Cached Lua source and syntax spans shared by the code views.
use super::*;
use gpui::base::input::{FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter};
use gpui::component::input::{Editor, EditorState, Rope};
use std::ops::Range;

#[derive(Clone)]
pub(super) struct Document {
    pub text: SharedString,
    editor: Entity<EditorState>,
}

pub(super) struct Line {
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
}

impl Line {
    pub fn element(&self) -> StyledText {
        StyledText::new(self.text.clone()).with_highlights(self.highlights.clone())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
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
                    Self::Keyword => DECISION,
                    Self::String => YES,
                    Self::Number => ATTACK,
                    Self::Comment => MUTED,
                    Self::Call => 0x86b9ed,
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

fn tokens(text: &str) -> Vec<(Range<usize>, Kind)> {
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
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            Some(Kind::String)
        } else if bytes[i].is_ascii_digit()
            || (bytes[i] == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            i += 1;
            while i < bytes.len() {
                if bytes[i].is_ascii_alphanumeric()
                    || (bytes[i] == b'.' && bytes.get(i + 1) != Some(&b'.'))
                    || (matches!(bytes[i], b'+' | b'-')
                        && matches!(bytes[i - 1], b'e' | b'E' | b'p' | b'P'))
                {
                    i += 1;
                } else {
                    break;
                }
            }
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

#[derive(Default)]
struct Highlighter {
    text: String,
    tokens: Vec<(Range<usize>, Kind)>,
}

impl Highlighter {
    fn spans(&self, range: &Range<usize>) -> Vec<(Range<usize>, HighlightStyle)> {
        let mut out = Vec::new();
        let mut end = range.start;
        let first = self.tokens.partition_point(|(r, _)| r.end <= range.start);
        for (r, kind) in self.tokens[first..]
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
}

impl InputHighlighter for Highlighter {
    fn language(&self) -> SharedString {
        "lua".into()
    }
    fn update(
        &mut self,
        _: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        let text = text.to_string();
        if self.text != text {
            self.tokens = tokens(&text);
            self.text = text;
        }
    }
    fn styles(
        &self,
        range: &Range<usize>,
        _: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        self.spans(range)
    }
    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

/// Tokenize a function's node text once, retaining spans for each rendered line.
pub(super) fn highlight(lines: &[String], _: &App) -> Vec<Line> {
    let source = lines.join("\n");
    let highlighter = Highlighter {
        tokens: tokens(&source),
        text: source,
    };
    let mut offset = 0;
    lines
        .iter()
        .map(|text| {
            let highlights = highlighter
                .spans(&(offset..offset + text.len()))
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

impl Desktop {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn lua_view(
        &mut self,
        title: Title,
        data: &EnemyData,
        script: usize,
        function: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = format!(
            "{}/{function:?}",
            self.inspector.source_key(title, data, script)
        );
        let document = self
            .inspector
            .lua
            .entry(key.clone())
            .or_insert_with(|| {
                let script = &data.scripts[script];
                let text: SharedString = match function {
                    Some(index) => script.functions[index].source(),
                    None => script
                        .functions
                        .iter()
                        .map(FunctionView::source)
                        .collect::<Vec<_>>()
                        .join("\n"),
                }
                .into();
                let editor = cx.new(|cx| {
                    let mut state = EditorState::new(window, cx)
                        .language("lua")
                        .default_value(text.clone());
                    state.set_highlighter_factory(
                        std::rc::Rc::new(|_| Some(Box::<Highlighter>::default())),
                        cx,
                    );
                    state
                });
                Document { text, editor }
            })
            .clone();
        column()
            .size_full()
            .when(function.is_none(), |c| {
                c.child(
                    row()
                        .gap_1()
                        .px_2()
                        .py_1()
                        .child(
                            self.chip(
                                "raw-lua-copy",
                                "Copy",
                                InspectorAction::CopyLua(key.clone()),
                                false,
                                cx,
                            )
                            .xsmall(),
                        )
                        .child(
                            self.chip(
                                "raw-lua-save",
                                "Save .lua",
                                InspectorAction::SaveLua(
                                    key.clone(),
                                    data.scripts[script].battle_id,
                                ),
                                false,
                                cx,
                            )
                            .xsmall()
                            .tooltip("Save the reconstructed script to Downloads"),
                        ),
                )
            })
            .child(
                div().flex_1().min_h_0().child(
                    Editor::new(&document.editor)
                        .readonly(true)
                        .appearance(false)
                        .bordered(false)
                        .h_full(),
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Highlighter, Kind, tokens};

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
        let highlighter = Highlighter {
            text: source.into(),
            tokens: spans,
        };
        let styles = highlighter.spans(&(0..source.len()));
        assert_eq!(styles.first().unwrap().0.start, 0);
        assert_eq!(styles.last().unwrap().0.end, source.len());
        assert!(styles.windows(2).all(|s| s[0].0.end == s[1].0.start));
    }
}
