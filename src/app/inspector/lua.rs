//! Cached Lua source and syntax spans shared by the code views.
//!
//! Raw Lua renders through a virtualized `uniform_list` that tokenizes and
//! resolves renameable symbols lazily for only the visible viewport rows, so
//! opening and scrolling large boss scripts (700 KB+) stays instant and at full
//! frame rate without full-document editor/accessibility work.
use super::*;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

mod meaning;
mod syntax;
mod view;
pub(super) use syntax::{Line, highlight};
use syntax::{spans_for_range, tokens};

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

    /// The selected lines, or the whole document without a selection.
    fn selected_text(&self) -> String {
        lines_text(&self.text, &self.lines, self.selected_range()).to_owned()
    }

    fn select(&self, row: usize, extend: bool) {
        let mut selection = self.selection.borrow_mut();
        *selection = Some(click_selection(*selection, row, extend));
    }

    /// False when there is nothing to select.
    fn select_all(&self) -> bool {
        let Some(last) = self.lines.len().checked_sub(1) else {
            return false;
        };
        *self.selection.borrow_mut() = Some((0, last));
        true
    }

    /// Make the symbol under the pointer the one Rename and Reset act on.
    fn activate_hovered_symbol(&self) {
        *self.active_symbol.borrow_mut() = self.hovered_symbol.borrow().clone();
    }

    /// The symbol a menu opened under the pointer acts on.
    fn pointed_symbol(&self) -> Option<veyveytool_labels::Key> {
        let hovered = self.hovered_symbol.borrow().clone();
        hovered.or_else(|| self.active_symbol.borrow().clone())
    }

    /// The symbol a keyboard shortcut acts on.
    fn chosen_symbol(&self) -> Option<veyveytool_labels::Key> {
        let active = self.active_symbol.borrow().clone();
        active.or_else(|| self.hovered_symbol.borrow().clone())
    }

    fn line_text(&self, index: usize) -> &str {
        self.lines
            .get(index)
            .and_then(|(r, _)| self.text.as_ref().get(r.clone()))
            .unwrap_or("")
    }

    fn cached_row(&self, index: usize, script: ScriptRef<'_>) -> CachedRow {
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
                .or_insert_with(|| script.scope(Some(fn_index)))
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

/// The selection after clicking `row`: Shift extends it from its anchor.
fn click_selection(selection: Option<(usize, usize)>, row: usize, extend: bool) -> (usize, usize) {
    let anchor = selection.map(|(anchor, _)| anchor).filter(|_| extend);
    (anchor.unwrap_or(row), row)
}

/// `text` from the first to the last selected line, all of it without a
/// selection or when the selection lies past the end.
fn lines_text<'a>(
    text: &'a str,
    lines: &[(Range<usize>, usize)],
    selected: Option<(usize, usize)>,
) -> &'a str {
    let Some((first, last)) = selected else {
        return text;
    };
    let last = last.min(lines.len().saturating_sub(1));
    if first > last || lines.is_empty() {
        return text;
    }
    text.get(lines[first].0.start..lines[last].0.end)
        .unwrap_or(text)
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

fn build_document(
    source: ScriptRef<'_>,
    function: Option<usize>,
    book: &veyveytool_labels::Book,
    cx: &mut Context<Desktop>,
) -> Document {
    let ScriptRef {
        title,
        data,
        index: script,
    } = source;
    let src = source.get();
    let script_id = format!("{}:{}", src.battle_id, src.file);
    let has_renames = book.has_script_entries(title.short(), &script_id);

    let est_blocks: usize = match function {
        Some(idx) => src.functions.get(idx).map_or(1, |f| f.graph.blocks.len()),
        None => src.functions.iter().map(|f| f.graph.blocks.len()).sum(),
    };
    let mut text = String::with_capacity(est_blocks * 64 + 128);
    let mut lines: Vec<(Range<usize>, usize)> = Vec::with_capacity(est_blocks * 3 + 16);
    let mut scopes_map: HashMap<usize, veyveytool_labels::Scope> = HashMap::new();
    let original: Option<SharedString> = if !has_renames {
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
        None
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
        Some(raw.into())
    };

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

#[cfg(test)]
mod tests {
    use super::{click_selection, lines_text, push_line_ranges};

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

    #[test]
    fn copying_takes_whole_lines_or_everything() {
        let text = "one\ntwo\nthree\n";
        let mut lines = Vec::new();
        push_line_ranges(text, 0, 0, &mut lines);
        assert_eq!(lines_text(text, &lines, None), text);
        assert_eq!(lines_text(text, &lines, Some((1, 1))), "two");
        assert_eq!(lines_text(text, &lines, Some((1, 9))), "two\nthree");
        assert_eq!(lines_text(text, &lines, Some((5, 9))), text);
        assert_eq!(lines_text("", &[], Some((0, 0))), "");
    }

    #[test]
    fn shift_click_extends_from_the_first_row() {
        assert_eq!(click_selection(None, 4, true), (4, 4));
        assert_eq!(click_selection(Some((4, 4)), 2, true), (4, 2));
        assert_eq!(click_selection(Some((4, 2)), 7, true), (4, 7));
        assert_eq!(click_selection(Some((4, 7)), 5, false), (5, 5));
    }
}
