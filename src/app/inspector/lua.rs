//! Cached Lua source and syntax spans shared by the code views.
//!
//! Raw Lua renders through a virtualized `uniform_list` that tokenizes and
//! resolves renameable symbols lazily for only the visible viewport rows, so
//! opening and scrolling large boss scripts (700 KB+) stays instant and at full
//! frame rate without full-document editor/accessibility work.
use super::*;
use gpui::component::ActiveTheme as _;
use gpui::component::menu::ContextMenuExt as _;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

/// Fixed visual height of one source line inside the virtualized list.
const CODE_LINE_HEIGHT: f32 = 20.;

#[derive(Clone)]
struct CachedRow {
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    symbols: Rc<[veyveytool_labels::Symbol]>,
}

#[derive(Clone)]
pub(super) struct Document {
    pub text: SharedString,
    /// Present only when custom labels rewrote `text`; otherwise `original_text()`
    /// shares `text` with zero second allocation.
    original: Option<SharedString>,
    /// `(byte range in text, function index)` for every display line.
    lines: Rc<[(Range<usize>, usize)]>,
    /// Per-function scopes computed lazily on demand when a line is painted.
    scopes: Rc<RefCell<HashMap<usize, veyveytool_labels::Scope>>>,
    /// Per-row syntax highlight + symbol cache (populated only for visible rows).
    row_cache: Rc<RefCell<HashMap<usize, CachedRow>>>,
    /// Selected line range `(anchor, active)` (inclusive).
    selection: Rc<RefCell<Option<(usize, usize)>>>,
    /// Symbol currently under the cursor or last clicked for Rename / Reset.
    hovered_symbol: Rc<RefCell<Option<veyveytool_labels::Key>>>,
    active_symbol: Rc<RefCell<Option<veyveytool_labels::Key>>>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

impl Document {
    pub(super) fn original_text(&self) -> &SharedString {
        self.original.as_ref().unwrap_or(&self.text)
    }

    fn selected_range(&self) -> Option<(usize, usize)> {
        self.selection
            .borrow()
            .map(|(a, b)| if a <= b { (a, b) } else { (b, a) })
    }

    fn selected_text(&self) -> String {
        let Some((lo, hi)) = self.selected_range() else {
            return self.text.to_string();
        };
        let end = hi.min(self.lines.len().saturating_sub(1));
        if lo > end {
            return self.text.to_string();
        }
        let byte_start = self.lines[lo].0.start;
        let byte_end = self.lines[end].0.end;
        self.text
            .as_ref()
            .get(byte_start..byte_end)
            .unwrap_or(self.text.as_ref())
            .to_owned()
    }

    fn line_text(&self, index: usize) -> &str {
        self.lines
            .get(index)
            .and_then(|(r, _)| self.text.as_ref().get(r.clone()))
            .unwrap_or("")
    }

    fn cached_row(&self, index: usize, title: Title, data: &EnemyData, script: usize) -> CachedRow {
        if let Some(row) = self.row_cache.borrow().get(&index) {
            return row.clone();
        }
        let (range, fn_index) = self.lines.get(index).cloned().unwrap_or((0..0, 0));
        let slice = self.text.as_ref().get(range).unwrap_or("");
        let line_tokens = tokens(slice);
        let highlights = spans_for_range(&line_tokens, &(0..slice.len()));
        let scope = {
            let mut scopes = self.scopes.borrow_mut();
            scopes
                .entry(fn_index)
                .or_insert_with(|| labels::scope(title, data, script, Some(fn_index)))
                .clone()
        };
        let symbols: Rc<[veyveytool_labels::Symbol]> =
            veyveytool_labels::symbols(&scope, slice).into();
        let row = CachedRow {
            text: SharedString::from(slice.to_owned()),
            highlights,
            symbols,
        };
        let mut cache = self.row_cache.borrow_mut();
        if cache.len() > 2048 {
            cache.clear();
        }
        cache.insert(index, row.clone());
        row
    }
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

fn spans_for_range(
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

/// Record line byte ranges inside `text[from..text.len()]` tagged with `fn_index`.
fn push_line_ranges(
    text: &str,
    from: usize,
    fn_index: usize,
    out: &mut Vec<(Range<usize>, usize)>,
) {
    let bytes = text.as_bytes();
    let mut start = from;
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            let line_end = if i > start && bytes[i - 1] == b'\r' {
                i - 1
            } else {
                i
            };
            out.push((start..line_end, fn_index));
            start = i + 1;
        }
        i += 1;
    }
    if start < bytes.len() {
        out.push((start..bytes.len(), fn_index));
    }
}

/// Tokenize a function's node text once, retaining spans for each rendered line.
pub(super) fn highlight(lines: &[String], _: &App) -> Vec<Line> {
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

fn build_document(
    title: Title,
    data: &EnemyData,
    script: usize,
    function: Option<usize>,
    book: &veyveytool_labels::Book,
    cx: &mut Context<Desktop>,
) -> Document {
    let src = &data.scripts[script];
    let script_id = format!("{}:{}", src.battle_id, src.file);
    let has_renames = book.has_script_entries(title.short(), &script_id);

    let est_blocks: usize = match function {
        Some(idx) => src.functions.get(idx).map_or(1, |f| f.graph.blocks.len()),
        None => src.functions.iter().map(|f| f.graph.blocks.len()).sum(),
    };
    let mut text = String::with_capacity(est_blocks * 64 + 128);
    let mut lines: Vec<(Range<usize>, usize)> = Vec::with_capacity(est_blocks * 3 + 16);
    let mut scopes_map: HashMap<usize, veyveytool_labels::Scope> = HashMap::new();
    let original: Option<SharedString>;

    if !has_renames {
        // Fast path (99% of scripts): write directly into one contiguous buffer
        // with zero symbol-rewriting pass and zero second copy.
        for (index, source) in src.functions.iter().enumerate() {
            if function.is_some_and(|f| f != index) {
                continue;
            }
            let from = text.len();
            source.write_source_into(&mut text);
            text.push('\n');
            push_line_ranges(&text, from, index, &mut lines);
        }
        original = None;
    } else {
        // Custom renames exist for this script: compute each function's source
        // once, build scopes from that text, and rewrite symbols.
        let mut raw_sources: Vec<Option<String>> = vec![None; src.functions.len()];
        let mut scopes: Vec<veyveytool_labels::Scope> = Vec::with_capacity(src.functions.len());
        for index in 0..src.functions.len() {
            let need_text = function.is_none_or(|f| f == index);
            if need_text {
                let s = src.functions[index].source();
                let scope = labels::scope_with_source(title, data, script, Some(index), Some(&s));
                scopes.push(scope);
                raw_sources[index] = Some(s);
            } else {
                scopes.push(labels::scope_with_source(
                    title,
                    data,
                    script,
                    Some(index),
                    None,
                ));
            }
        }
        let mut raw = String::with_capacity(est_blocks * 64 + 128);
        for index in 0..src.functions.len() {
            let Some(source) = raw_sources[index].as_deref() else {
                continue;
            };
            let rendered = book.render_lua_scoped(&scopes[index], source, &scopes);
            raw.push_str(source);
            raw.push('\n');
            let from = text.len();
            text.push_str(&rendered.text);
            text.push('\n');
            push_line_ranges(&text, from, index, &mut lines);
        }
        for (index, scope) in scopes.into_iter().enumerate() {
            scopes_map.insert(index, scope);
        }
        original = Some(raw.into());
    }

    Document {
        text: text.into(),
        original,
        lines: lines.into(),
        scopes: Rc::new(RefCell::new(scopes_map)),
        row_cache: Rc::new(RefCell::new(HashMap::new())),
        selection: Rc::new(RefCell::new(None)),
        hovered_symbol: Rc::new(RefCell::new(None)),
        active_symbol: Rc::new(RefCell::new(None)),
        scroll: UniformListScrollHandle::new(),
        focus: cx.focus_handle(),
    }
}

impl Desktop {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn lua_view(
        &mut self,
        title: Title,
        data: &EnemyData,
        script: usize,
        function: Option<usize>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = format!(
            "{}/{function:?}",
            self.inspector.source_key(title, data, script)
        );
        let book = self.inspector.labels.book.clone();
        let document = self
            .inspector
            .lua
            .entry(key.clone())
            .or_insert_with(|| build_document(title, data, script, function, &book, cx))
            .clone();

        let line_count = document.lines.len();
        let gutter_digits = line_count.max(1).ilog10() as usize + 1;
        let gutter_width = px((gutter_digits.max(3) as f32) * 8.5 + 16.);
        let mono_font = cx.theme().mono_font_family.clone();
        let mono_size = cx.theme().mono_font_size;
        let accent = self.appearance.accent();
        let data_for_rows = data.clone();
        let doc_for_rows = document.clone();
        let doc_for_keys = document.clone();
        let rename_doc = document.clone();
        let reset_doc = document.clone();
        let scroll = document.scroll.clone();
        let focus = document.focus.clone();
        let desktop = cx.entity();

        let list = uniform_list(
            SharedString::from(format!("lua-lines-{key}")),
            line_count,
            cx.processor(
                move |_, range: Range<usize>, _window: &mut Window, _cx: &mut Context<Self>| {
                    let selected = doc_for_rows.selected_range();
                    range
                        .map(|row_idx| {
                            let cached =
                                doc_for_rows.cached_row(row_idx, title, &data_for_rows, script);
                            let is_selected =
                                selected.is_some_and(|(lo, hi)| row_idx >= lo && row_idx <= hi);
                            let symbols_tooltip = cached.symbols.clone();
                            let symbols_hover = cached.symbols.clone();
                            let hovered_slot = doc_for_rows.hovered_symbol.clone();
                            let hover_doc = doc_for_rows.clone();
                            let click_doc = doc_for_rows.clone();
                            let ctx_doc = doc_for_rows.clone();
                            let row_desktop = desktop.clone();
                            let click_desktop = desktop.clone();
                            let left_focus = focus.clone();
                            let right_focus = focus.clone();

                            let code_el: AnyElement = if cached.text.is_empty() {
                                div().into_any_element()
                            } else {
                                let styled = StyledText::new(cached.text.clone())
                                    .with_highlights(cached.highlights.clone());
                                InteractiveText::new(("lua-code", row_idx), styled)
                                    .on_hover(move |ix, _, _, _| {
                                        let sym = ix.and_then(|offset| {
                                            symbols_hover
                                                .iter()
                                                .find(|s| s.span.contains(&offset))
                                                .map(|s| s.key.clone())
                                        });
                                        *hovered_slot.borrow_mut() = sym;
                                    })
                                    .tooltip(move |ix, window, cx| {
                                        let symbol = symbols_tooltip
                                            .iter()
                                            .find(|s| s.span.contains(&ix))?;
                                        Some(
                                            gpui::component::tooltip::Tooltip::new(format!(
                                                "{:?} · {}",
                                                symbol.key.kind, symbol.key.raw
                                            ))
                                            .build(window, cx),
                                        )
                                    })
                                    .into_any_element()
                            };

                            div()
                                .id(("lua-row", row_idx))
                                .flex()
                                .flex_row()
                                .items_center()
                                .w_full()
                                .h(px(CODE_LINE_HEIGHT))
                                .font_family(mono_font.clone())
                                .text_size(mono_size)
                                .line_height(px(CODE_LINE_HEIGHT))
                                .when(is_selected, |d| d.bg(rgba((accent << 8) | 0x2a)))
                                .hover(|d| d.bg(rgb(HOVER)))
                                .on_mouse_down(MouseButton::Left, move |e, window, cx| {
                                    window.focus(&left_focus, cx);
                                    let mut sel = click_doc.selection.borrow_mut();
                                    if e.modifiers.shift {
                                        let anchor = sel.map_or(row_idx, |(a, _)| a);
                                        *sel = Some((anchor, row_idx));
                                    } else {
                                        *sel = Some((row_idx, row_idx));
                                    }
                                    *click_doc.active_symbol.borrow_mut() =
                                        click_doc.hovered_symbol.borrow().clone();
                                    cx.notify(click_desktop.entity_id());
                                })
                                .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                                    window.focus(&right_focus, cx);
                                    *hover_doc.active_symbol.borrow_mut() =
                                        hover_doc.hovered_symbol.borrow().clone();
                                })
                                .context_menu(move |mut menu, _, _| {
                                    let sym = ctx_doc
                                        .hovered_symbol
                                        .borrow()
                                        .clone()
                                        .or_else(|| ctx_doc.active_symbol.borrow().clone());
                                    let copy_doc = ctx_doc.clone();
                                    let line_doc = ctx_doc.clone();
                                    let all_doc = ctx_doc.clone();
                                    let d1 = row_desktop.clone();
                                    let d2 = row_desktop.clone();
                                    let d3 = row_desktop.clone();
                                    menu = menu
                                        .item(
                                            gpui::component::menu::PopupMenuItem::new("Copy")
                                                .on_click(move |_, _, cx| {
                                                    let text = copy_doc.selected_text();
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(text),
                                                    );
                                                    d1.update(cx, |this, cx| {
                                                        this.set_status("Copied Lua".into(), false);
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                        .item(
                                            gpui::component::menu::PopupMenuItem::new("Copy line")
                                                .on_click(move |_, _, cx| {
                                                    let text =
                                                        line_doc.line_text(row_idx).to_owned();
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(text),
                                                    );
                                                    d2.update(cx, |this, cx| {
                                                        this.set_status(
                                                            "Copied line".into(),
                                                            false,
                                                        );
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                        .item(
                                            gpui::component::menu::PopupMenuItem::new("Select all")
                                                .on_click(move |_, _, cx| {
                                                    if !all_doc.lines.is_empty() {
                                                        *all_doc.selection.borrow_mut() =
                                                            Some((0, all_doc.lines.len() - 1));
                                                        d3.update(cx, |_, cx| cx.notify());
                                                    }
                                                }),
                                        )
                                        .separator();
                                    if let Some(key) = sym {
                                        menu = menu
                                            .item(Self::menu_action(
                                                &row_desktop,
                                                "Rename…",
                                                Action::Inspector(InspectorAction::Label(
                                                    labels::Edit::Rename(key.clone()),
                                                )),
                                            ))
                                            .item(Self::menu_action(
                                                &row_desktop,
                                                "Reset name",
                                                Action::Inspector(InspectorAction::Label(
                                                    labels::Edit::Reset(key),
                                                )),
                                            ));
                                    } else {
                                        menu = menu
                                            .item(
                                                gpui::component::menu::PopupMenuItem::new(
                                                    "Rename…",
                                                )
                                                .disabled(true),
                                            )
                                            .item(
                                                gpui::component::menu::PopupMenuItem::new(
                                                    "Reset name",
                                                )
                                                .disabled(true),
                                            );
                                    }
                                    menu
                                })
                                .child(
                                    div()
                                        .w(gutter_width)
                                        .flex_shrink_0()
                                        .pr_3()
                                        .text_right()
                                        .text_color(rgb(MUTED))
                                        .child(format!("{}", row_idx + 1)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .whitespace_nowrap()
                                        .overflow_x_hidden()
                                        .text_color(rgb(TEXT))
                                        .child(code_el),
                                )
                                .into_any_element()
                        })
                        .collect()
                },
            ),
        )
        .track_scroll(&scroll)
        .size_full();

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
                                InspectorAction::CopyLua(key.clone(), false),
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
                                    false,
                                ),
                                false,
                                cx,
                            )
                            .xsmall()
                            .tooltip("Save the reconstructed script to Downloads"),
                        )
                        .child({
                            let desktop = cx.entity();
                            let key = key.clone();
                            let battle = data.scripts[script].battle_id;
                            Button::new("lua-original")
                                .ghost()
                                .xsmall()
                                .label("Original")
                                .dropdown_caret(true)
                                .dropdown_menu(move |menu, _, _| {
                                    menu.item(Self::menu_action(
                                        &desktop,
                                        "Copy original",
                                        Action::Inspector(InspectorAction::CopyLua(
                                            key.clone(),
                                            true,
                                        )),
                                    ))
                                    .item(Self::menu_action(
                                        &desktop,
                                        "Save original .lua",
                                        Action::Inspector(InspectorAction::SaveLua(
                                            key.clone(),
                                            battle,
                                            true,
                                        )),
                                    ))
                                })
                        }),
                )
            })
            .child(
                div()
                    .id("lua-document")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .track_focus(&document.focus)
                    .on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| {
                        let cmd = e.keystroke.modifiers.control || e.keystroke.modifiers.platform;
                        if cmd && e.keystroke.key.eq_ignore_ascii_case("c") {
                            let text = doc_for_keys.selected_text();
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            this.set_status("Copied Lua".into(), false);
                            cx.stop_propagation();
                        } else if cmd && e.keystroke.key.eq_ignore_ascii_case("a") {
                            if !doc_for_keys.lines.is_empty() {
                                *doc_for_keys.selection.borrow_mut() =
                                    Some((0, doc_for_keys.lines.len() - 1));
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }
                    }))
                    .on_action(
                        cx.listener(move |this, _: &labels::RenameSelected, window, cx| {
                            let sym = rename_doc
                                .active_symbol
                                .borrow()
                                .clone()
                                .or_else(|| rename_doc.hovered_symbol.borrow().clone());
                            if let Some(key) = sym {
                                this.label_edit(labels::Edit::Rename(key), window, cx);
                            }
                        }),
                    )
                    .on_action(
                        cx.listener(move |this, _: &labels::ResetSelected, window, cx| {
                            let sym = reset_doc
                                .active_symbol
                                .borrow()
                                .clone()
                                .or_else(|| reset_doc.hovered_symbol.borrow().clone());
                            if let Some(key) = sym {
                                this.label_edit(labels::Edit::Reset(key), window, cx);
                            }
                        }),
                    )
                    .child(list)
                    .vertical_scrollbar(&scroll),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, push_line_ranges, spans_for_range, tokens};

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
    fn line_ranges_split_multiple_functions_without_allocating_lines() {
        let mut text = String::new();
        let mut ranges = Vec::new();
        text.push_str("local a = 1\nreturn a\n");
        push_line_ranges(&text, 0, 0, &mut ranges);
        let from = text.len();
        text.push_str("function foo()\n    return 2\nend\n");
        push_line_ranges(&text, from, 1, &mut ranges);
        let lines: Vec<(&str, usize)> =
            ranges.iter().map(|(r, f)| (&text[r.clone()], *f)).collect();
        assert_eq!(
            lines,
            vec![
                ("local a = 1", 0),
                ("return a", 0),
                ("function foo()", 1),
                ("    return 2", 1),
                ("end", 1),
            ]
        );
    }
}
