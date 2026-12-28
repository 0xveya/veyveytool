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
use veyveytool_inspector::luadec::lua::{Line as Source, Mark};
use veyveytool_labels::Symbol;

mod meaning;
mod syntax;
mod view;
pub(super) use syntax::{Line, highlight};
use syntax::{spans_for_range, tokens};

#[derive(Clone)]
struct CachedRow {
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    symbols: Rc<[Symbol]>,
}

/// The script with the names its parts were given.
struct Renamed {
    text: SharedString,
    /// The bytes of each line, and the names in it by their old name.
    lines: Vec<(Range<usize>, Rc<[Symbol]>)>,
}

#[derive(Clone)]
pub(super) struct Document {
    original: SharedString,
    /// Present only when names were given: most scripts have none.
    renamed: Option<Rc<Renamed>>,
    /// The lines of the original and the code they come from.
    lines: Rc<[Source]>,
    /// The line that decides how far the text scrolls sideways.
    longest: usize,
    /// What parts of the original stand for.
    marks: Rc<[Mark]>,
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
    pub(super) fn text(&self) -> &SharedString {
        let renamed = self.renamed.as_ref().map(|renamed| &renamed.text);
        renamed.unwrap_or(&self.original)
    }

    pub(super) fn original_text(&self) -> &SharedString {
        &self.original
    }

    /// The bytes of a line in the text on screen.
    fn span(&self, index: usize) -> Range<usize> {
        match &self.renamed {
            Some(renamed) => renamed.lines.get(index).map(|(span, _)| span.clone()),
            None => self.lines.get(index).map(|line| line.span.clone()),
        }
        .unwrap_or_default()
    }

    /// A line as the script has it.
    fn original_line(&self, index: usize) -> &str {
        let span = self.lines.get(index).map(|line| line.span.clone());
        self.original.get(span.unwrap_or_default()).unwrap_or("")
    }

    /// What stands at byte `offset` of a line on screen.
    fn mark_at(&self, index: usize, offset: usize, symbols: &[Symbol]) -> Option<&Mark> {
        let line = self.lines.get(index)?;
        let offset = match &self.renamed {
            Some(_) => {
                let scopes = self.scopes.borrow();
                let raw = veyveytool_labels::symbols(
                    scopes.get(&line.function)?,
                    self.original_line(index),
                );
                original_offset(offset, symbols, &raw)
            }
            None => offset,
        };
        let at = line.span.start + offset;
        self.marks.iter().find(|mark| mark.span.contains(&at))
    }

    fn selected_range(&self) -> Option<(usize, usize)> {
        self.selection
            .borrow()
            .map(|(a, b)| if a <= b { (a, b) } else { (b, a) })
    }

    /// The selected lines, or the whole document without a selection.
    fn selected_text(&self) -> String {
        let text = self.text().as_ref();
        let Some((first, last)) = self.selected_range() else {
            return text.to_owned();
        };
        let last = last.min(self.lines.len().saturating_sub(1));
        let part = text.get(self.span(first).start..self.span(last).end);
        part.unwrap_or(text).to_owned()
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
        self.text().get(self.span(index)).unwrap_or("")
    }

    fn cached_row(&self, index: usize, script: ScriptRef<'_>) -> CachedRow {
        if let Some(row) = self.row_cache.borrow().get(&index) {
            return row.clone();
        }
        let fn_index = self.lines.get(index).map_or(0, |line| line.function);
        let slice = self.line_text(index);
        let line_tokens = tokens(slice);
        let highlights = spans_for_range(&line_tokens, &(0..slice.len()));
        let scope = {
            let mut scopes = self.scopes.borrow_mut();
            scopes
                .entry(fn_index)
                .or_insert_with(|| script.scope(Some(fn_index)))
                .clone()
        };
        let symbols = match &self.renamed {
            Some(renamed) => {
                (renamed.lines.get(index)).map_or_else(|| [].into(), |(_, symbols)| symbols.clone())
            }
            None => veyveytool_labels::symbols(&scope, slice).into(),
        };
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

/// Where byte `offset` of a line was before its names were changed: `new` are
/// the names in it now, `old` the same ones before.
fn original_offset(offset: usize, new: &[Symbol], old: &[Symbol]) -> usize {
    let mut end = (0, 0);
    for (new, old) in new.iter().zip(old) {
        if offset < new.span.start {
            break;
        }
        if offset < new.span.end {
            return old.span.start;
        }
        end = (new.span.end, old.span.end);
    }
    offset - end.0 + end.1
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
    let written = src.text(function);
    let mut scopes = HashMap::new();
    let has_names = book.has_script_entries(title.short(), &script_id);
    let renamed = has_names.then(|| {
        let mut text = String::with_capacity(written.text.len());
        let lines = written.lines.iter().map(|line| {
            let scope = scopes
                .entry(line.function)
                .or_insert_with(|| labels::scope(title, data, script, Some(line.function)));
            let original = &written.text[line.span.clone()];
            let new = book.render_lua(scope, original);
            let start = text.len();
            text.push_str(&new.text);
            let span = start..text.len();
            text.push('\n');
            (span, new.symbols.into())
        });
        let lines: Vec<_> = lines.collect();
        Rc::new(Renamed {
            text: text.into(),
            lines,
        })
    });
    let width = |index: &usize| match &renamed {
        Some(renamed) => renamed.lines[*index].0.len(),
        None => written.lines[*index].span.len(),
    };
    let longest = (0..written.lines.len()).max_by_key(width).unwrap_or(0);
    Document {
        longest,
        original: written.text.into(),
        renamed,
        lines: written.lines.into(),
        marks: written.marks.into(),
        scopes: Rc::new(RefCell::new(scopes)),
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
    use super::{click_selection, original_offset};

    #[test]
    fn a_new_name_is_where_the_old_one_was() {
        let scope = veyveytool_labels::Scope {
            game: String::new(),
            script: String::new(),
            function: Some("Act01".into()),
            functions: Default::default(),
            locals: ["v1".to_owned(), "v2".to_owned()].into(),
        };
        let old = veyveytool_labels::symbols(&scope, "f(v1, 3000, v2)");
        let new = |text: &str| {
            let mut new = old.clone();
            for symbol in &mut new {
                let name = match symbol.key.raw.as_str() {
                    "v1" => "distance",
                    "v2" => "b",
                    same => same,
                };
                let start = text.find(name).unwrap();
                symbol.span = start..start + name.len();
            }
            new
        };
        let text = "f(distance, 3000, b)";
        let at = |part: &str| original_offset(text.find(part).unwrap(), &new(text), &old);
        assert_eq!(at("f("), 0);
        assert_eq!(at("distance"), 2);
        assert_eq!(at("stance"), 2);
        assert_eq!(at("3000"), 6);
        assert_eq!(at("b)"), 12);
        assert_eq!(at(")"), 14);
    }

    #[test]
    fn shift_click_extends_from_the_first_row() {
        assert_eq!(click_selection(None, 4, true), (4, 4));
        assert_eq!(click_selection(Some((4, 4)), 2, true), (4, 2));
        assert_eq!(click_selection(Some((4, 2)), 7, true), (4, 7));
        assert_eq!(click_selection(Some((4, 7)), 5, false), (5, 5));
    }
}
