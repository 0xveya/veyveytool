//! The text box of every note, with Vim's keys if they're on.
pub(super) mod files;
mod finder;
pub(super) mod keys;
mod links;
mod pictures;
mod render;
#[cfg(feature = "inspector")]
pub(super) use render::Card;
mod suggest;

use super::*;
pub(super) use finder::NoteSearch;
use gpui::base::input::{InlineToken, InputContent};
use gpui::component::input::{Textarea, TextareaState};
pub(super) use links::{About, NoteKey};
use std::ops::Range;
#[cfg(feature = "inspector")]
pub(super) use suggest::{Picture, Suggestion};
use veyveytool_core::note_settings::NoteSettings;
use veyveytool_vim::{Ask, Clipboard, Key, Mode, Outcome, Scroll, View, Vim};

/// How a note's text box looks where it is.
#[derive(Clone, Copy)]
pub(super) enum EditorSize {
    /// As a box of this height, or up to three times that for a long text.
    Height(f32),
    /// Without a frame, over everything there is.
    Fill,
}

/// About how high a line of a note is.
const LINE: f32 = 21.;

type Token = (Range<usize>, InlineToken);

/// A text box of a note that was shown.
struct Editor {
    state: WeakEntity<TextareaState>,
    about: About,
    /// The text as it was when its links were read.
    text: SharedString,
    document: Option<render::Document>,
    vim: Vim,
    cursor: usize,
    /// What the text box said was selected after the last key: when that's
    /// something else, the mouse was used.
    left: Range<usize>,
    selected: Vec<Range<usize>>,
    message: Option<String>,
    /// Until it's clear that no longer mapping comes.
    wait: Option<Task<()>>,
    tokens: Vec<Token>,
    /// The line that shows its links as they're written.
    raw: Option<Range<usize>>,
    /// What there was to link to when they were read.
    linkable: [usize; 5],
    /// Where the cursor was after the last change.
    written: Option<usize>,
    /// Where the list of suggestions was closed, so that it stays closed.
    closed: Option<usize>,
}

impl Editor {
    fn new(state: &Entity<TextareaState>, about: About, mut vim: Vim, cx: &App) -> Self {
        let text = state.read(cx).value();
        vim.open(&text);
        Self {
            state: state.downgrade(),
            about,
            text,
            document: None,
            vim,
            cursor: 0,
            left: 0..0,
            selected: Vec::new(),
            message: None,
            wait: None,
            tokens: Vec::new(),
            raw: None,
            linkable: [0; 5],
            written: None,
            closed: None,
        }
    }

    /// Where Vim's cursor is, unless the mouse has put it elsewhere.
    fn cursor(&self, state: &TextareaState) -> usize {
        if state.selected_range() == self.left && self.cursor <= state.text().len() {
            self.cursor
        } else {
            state.cursor()
        }
    }

    /// Shows the links outside of the raw line by their names.
    fn show_tokens(&self, state: &Entity<TextareaState>, cx: &mut App) {
        let raw = self.raw.clone();
        let is_shown = |range: &Range<usize>| {
            (raw.as_ref()).is_none_or(|raw| range.end <= raw.start || raw.end < range.start)
        };
        let shown = self.tokens.iter().filter(|(range, _)| is_shown(range));
        state.update(cx, |state, cx| {
            let mut content = InputContent::new(state.value());
            for (range, token) in shown {
                if let Ok(next) = content.clone().with_token(range.clone(), token.clone()) {
                    content = next;
                }
            }
            // One may not cut through the selection; the next change tries again.
            let _ = state.set_tokens(content, cx);
        });
    }
}

pub(super) struct NoteEditors {
    pub(super) settings: NoteSettings,
    pub(super) keys: keys::NoteKeys,
    editors: HashMap<EntityId, Editor>,
    suggest: Option<suggest::Suggest>,
    jump: Option<finder::Jump>,
    pictures: pictures::Pictures,
    files: files::Dialog,
}

impl NoteEditors {
    pub(super) fn new(settings: NoteSettings, keys: keys::NoteKeys) -> Self {
        Self {
            settings,
            keys,
            editors: HashMap::new(),
            suggest: None,
            jump: None,
            pictures: Default::default(),
            files: Default::default(),
        }
    }

    fn about(&self, editor: EntityId) -> Option<About> {
        Some(self.editors.get(&editor)?.about.clone())
    }
}

struct SystemClipboard<'a>(&'a mut App);

impl Clipboard for SystemClipboard<'_> {
    fn get(&mut self) -> Option<String> {
        self.0.read_from_clipboard()?.text()
    }

    fn set(&mut self, text: &str) {
        (self.0).write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
    }
}

/// The key as Vim knows it. `None` for those that are the app's: with Ctrl
/// only the ones Vim needs, and `mapped` ones.
fn vim_key(keystroke: &gpui::Keystroke, mode: Mode, mapped: impl Fn(Key) -> bool) -> Option<Key> {
    let held = keystroke.modifiers;
    if held.platform {
        return None;
    }
    let name = keystroke.key.as_str();
    if held.control && !held.alt {
        let is_typing = matches!(mode, Mode::Insert | Mode::Replace);
        let known = if is_typing { "[wu" } else { "[rvduefbyax" };
        let mut chars = name.chars();
        let c = chars.next().filter(|_| chars.next().is_none())?;
        let is_taken = known.contains(c) || mapped(Key::Ctrl(c));
        return (!held.shift && is_taken).then_some(Key::Ctrl(c));
    }
    // AltGr writes characters; Alt alone is for the app.
    if held.alt && !held.control {
        return None;
    }
    Some(match name {
        "escape" => Key::Esc,
        "enter" => Key::Enter,
        "tab" if !held.shift => Key::Tab,
        "backspace" => Key::Backspace,
        "delete" => Key::Delete,
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        "home" => Key::Home,
        "end" => Key::End,
        "space" => Key::Char(' '),
        _ => {
            let mut chars = keystroke.key_char.as_deref()?.chars();
            let c = chars.next().filter(|_| chars.next().is_none())?;
            Key::Char(c)
        }
    })
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Normal => "NORMAL",
        Mode::Insert => "INSERT",
        Mode::Replace => "REPLACE",
        Mode::Visual => "VISUAL",
        Mode::VisualLine => "V-LINE",
        Mode::VisualBlock => "V-BLOCK",
    }
}

fn line_of(text: &str, at: usize) -> Range<usize> {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    start..end
}

/// The parts of `range` that are each in one line, with a bit of the empty
/// ones.
fn lines_of(text: &str, range: &Range<usize>) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut at = range.start;
    while at < range.end {
        let end = line_of(text, at).end.min(range.end);
        lines.push(at..end);
        at = end + 1;
    }
    lines
}

impl Desktop {
    /// Hears every key before anything else does.
    pub(super) fn listen_for_notes(cx: &mut Context<Self>) {
        let desktop = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            let taken = desktop.update(cx, |this, cx| {
                this.suggest_key(&event.keystroke, window, cx)
                    || this.vim_key(&event.keystroke, window, cx)
            });
            if taken.unwrap_or(false) {
                cx.stop_propagation();
            }
        })
        .detach();
    }

    pub(super) fn set_vim(&mut self, is_on: bool, cx: &mut Context<Self>) {
        self.notes.settings.vim = is_on;
        self.save_now(saver::SaveTarget::NoteSettings, cx);
        self.vim_changed(cx);
    }

    /// Starts Vim anew in every text box, or takes it away.
    pub(super) fn vim_changed(&mut self, cx: &mut Context<Self>) {
        let NoteEditors { keys, editors, .. } = &mut self.notes;
        for editor in editors.values_mut() {
            if let Some(state) = editor.state.upgrade() {
                editor.vim = keys.vim();
                editor.vim.open(&state.read(cx).value());
            }
            editor.selected.clear();
            editor.message = None;
        }
        cx.notify();
    }

    /// Whether the key was one for the note that has the focus.
    fn vim_key(
        &mut self,
        keystroke: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use gpui::component::WindowExt as _;
        if !self.notes.settings.vim {
            return false;
        }
        let Some(focused) = window.focused_input(cx) else {
            return false;
        };
        let Some(state) = focused.as_textarea() else {
            return false;
        };
        let Some(editor) = self.notes.editors.get_mut(&state.entity_id()) else {
            return false;
        };
        let was = editor.vim.mode();
        let Some(key) = vim_key(keystroke, was, |key| editor.vim.keymap.uses(key)) else {
            return false;
        };
        let (text, cursor, selection, shown) = {
            let state = state.read(cx);
            (
                state.value(),
                editor.cursor(state),
                state.selected_range(),
                state.visible_row_range().unwrap_or(0..1),
            )
        };
        let view = |cursor| View {
            text: &text,
            cursor,
            shown: shown.clone(),
        };
        // Escape with nothing to leave goes on to the app.
        if key == Key::Esc && was == Mode::Normal && editor.vim.pending().is_empty() {
            return false;
        }
        let is_typing = matches!(was, Mode::Insert | Mode::Replace);
        if selection != editor.left && !selection.is_empty() && !is_typing {
            editor.vim.select(&view(cursor), selection);
        }
        let cursor = if editor.vim.mode() == was {
            cursor
        } else {
            editor.vim.cursor()
        };
        let outcome = editor.vim.key(key, &view(cursor), &mut SystemClipboard(cx));
        editor.wait = None;
        let state = state.clone();
        self.show_outcome(&state, outcome, window, cx)
    }

    /// Puts what a key did in the text box. False if it's for the text box.
    fn show_outcome(
        &mut self,
        state: &Entity<TextareaState>,
        outcome: Outcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if outcome.waits {
            self.wait_for_keys(state, window, cx);
        }
        let Some(editor) = self.notes.editors.get_mut(&state.entity_id()) else {
            return false;
        };
        editor.message = outcome.message;
        if !outcome.is_handled {
            editor.selected.clear();
            return false;
        }
        editor.cursor = outcome.cursor;
        editor.selected = outcome.selected;
        let is_block = editor.vim.mode() == Mode::VisualBlock;
        let selected = editor.selected.first().filter(|_| !is_block).cloned();
        editor.left = state.update(cx, |state, cx| {
            if let Some(edit) = outcome.edit {
                // A link would be taken as a whole.
                let _ = state.set_tokens(InputContent::new(state.value()), cx);
                state.set_selected_range(edit.range, cx);
                state.replace(edit.text, window, cx);
            }
            match selected {
                Some(range) => {
                    let is_reversed = outcome.cursor == range.start;
                    state.set_selected_range_with_direction(range, is_reversed, cx);
                }
                None => state.set_selected_range(outcome.cursor..outcome.cursor, cx),
            }
            state.selected_range()
        });
        for ask in outcome.asks {
            match ask {
                // Notes save themselves.
                Ask::Save => {}
                Ask::Close => window.focus(&self.ui.focus, cx),
                Ask::Scroll(to) => scroll(state, to, cx),
                Ask::Command(line) => self.note_command(&line, window, cx),
                #[cfg(feature = "lua")]
                Ask::Call(function) => {
                    if let Some(outcome) = self.call_note_key(state, function, cx) {
                        self.show_outcome(state, outcome, window, cx);
                    }
                }
                #[cfg(not(feature = "lua"))]
                Ask::Call(_) => {}
            }
        }
        self.show_raw_line(state, true, cx);
        cx.notify();
        true
    }

    /// The line with the cursor has its links as they're written, so that
    /// Vim's keys can go through them.
    fn show_raw_line(
        &mut self,
        state: &Entity<TextareaState>,
        is_focused: bool,
        cx: &mut Context<Self>,
    ) {
        let is_vim = self.notes.settings.vim;
        let Some(editor) = self.notes.editors.get_mut(&state.entity_id()) else {
            return;
        };
        let raw = (is_vim && is_focused).then(|| {
            let state = state.read(cx);
            line_of(&state.value(), editor.cursor(state))
        });
        if raw != editor.raw {
            editor.raw = raw;
            editor.show_tokens(state, cx);
        }
    }

    /// Shows these parts of a note as links.
    fn set_note_tokens(
        &mut self,
        state: &Entity<TextareaState>,
        about: About,
        tokens: Vec<Token>,
        cx: &mut Context<Self>,
    ) {
        let linkable = self.linkable();
        let NoteEditors { keys, editors, .. } = &mut self.notes;
        editors.retain(|_, editor| editor.state.upgrade().is_some());
        let editor = (editors.entry(state.entity_id()))
            .or_insert_with(|| Editor::new(state, about.clone(), keys.vim(), cx));
        let text = state.read(cx).value();
        let is_edited = editor.about == about && editor.text != text;
        editor.text = text;
        editor.about = about;
        editor.linkable = linkable;
        editor.tokens = tokens;
        editor.written = Some(state.read(cx).cursor());
        if editor.raw.is_some() {
            let state = state.read(cx);
            editor.raw = Some(line_of(&state.value(), editor.cursor(state)));
        }
        editor.show_tokens(state, cx);
        if is_edited {
            let note = editor.about.key.clone();
            self.note_used(&note, cx);
        }
    }

    /// Finds the links to what wasn't there yet when the note was read.
    fn read_new_links(&mut self, state: &Entity<TextareaState>, cx: &mut Context<Self>) {
        let id = state.entity_id();
        let linkable = self.linkable();
        let editor = self.notes.editors.get(&id);
        let Some(editor) = editor.filter(|editor| editor.linkable != linkable) else {
            return;
        };
        let (about, written) = (editor.about.clone(), editor.written);
        self.refresh_note(state, about, cx);
        if let Some(editor) = self.notes.editors.get_mut(&id) {
            editor.written = written;
        }
    }

    /// The text box of a note. `text_box` says what its links do.
    fn note_box(
        &mut self,
        state: &Entity<TextareaState>,
        text_box: Textarea,
        size: EditorSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_focused = state.read(cx).focus_handle(cx).is_focused(window);
        self.arrive(state, window, cx);
        self.read_new_links(state, cx);
        self.show_raw_line(state, is_focused, cx);
        self.update_suggest(state, is_focused, cx);
        let suggestions = self.suggest_list(state, cx);
        let text_box = match size {
            EditorSize::Height(_) => text_box.h_full(),
            EditorSize::Fill => text_box.h_full().appearance(false),
        };
        let editor =
            (self.notes.editors.get(&state.entity_id())).filter(|_| self.notes.settings.vim);
        let accent = ACCENT.get();
        let key = self.notes.about(state.entity_id()).map(|a| a.key);
        column()
            .id(SharedString::from(format!(
                "note-files-{:?}",
                state.entity_id()
            )))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                #[cfg(feature = "inspector")]
                if let Some(NoteKey::Strategy(_, id)) = key {
                    this.drop_on_note(id, paths.paths(), cx);
                    return;
                }
                let _ = &key;
                this.read_note_drop(paths.paths(), false, cx);
            }))
            .w_full()
            .map(|column| match size {
                EditorSize::Height(least) => {
                    let lines = state.read(cx).value().split('\n').count() as f32;
                    column.h(dp((lines * LINE + 24.).clamp(least, least * 3.)))
                }
                EditorSize::Fill => column.h_full(),
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(text_box)
                    .children(
                        editor
                            .filter(|_| is_focused)
                            .map(|editor| vim_marks(state, editor, accent, cx)),
                    ),
            )
            .children(editor.map(|editor| vim_line(editor, accent)))
            .children(suggestions)
            .into_any_element()
    }
}

fn scroll(state: &Entity<TextareaState>, to: Scroll, cx: &mut App) {
    state.update(cx, |state, cx| {
        let Some(height) = state.line_height() else {
            return;
        };
        let height = f64::from(f32::from(height));
        let by = match to {
            Scroll::LineDown => -height,
            Scroll::LineUp => height,
            Scroll::Top | Scroll::Center | Scroll::Bottom => {
                let at = state.cursor();
                let bounds = state.input_bounds();
                let Some(line) = state.range_to_bounds(&(at..at)) else {
                    return;
                };
                let room = bounds.size.height - line.size.height;
                let goal = match to {
                    Scroll::Top => px(0.),
                    Scroll::Center => room / 2.,
                    _ => room,
                };
                f64::from(f32::from(bounds.top() + goal - line.top()))
            }
        };
        state.scroll_by_y_f64(by, cx);
    });
}

/// Draws what the text box can't: the cursor on a character, blocks, and what
/// a search finds.
fn vim_marks(state: &Entity<TextareaState>, editor: &Editor, accent: u32, cx: &App) -> AnyElement {
    let state = state.clone();
    let mode = editor.vim.mode();
    let is_block = mode == Mode::VisualBlock;
    let selected = if is_block {
        editor.selected.clone()
    } else {
        Vec::new()
    };
    let text = state.clone();
    let (cursor, left) = (editor.cursor, editor.left.clone());
    let has_cursor = !matches!(mode, Mode::Insert | Mode::Replace);
    let found = editor.vim.found(&state.read(cx).value());
    canvas(
        |_, _, _| (),
        move |_, (), window, cx| {
            let state = text.read(cx);
            let value = state.value();
            let bounds = state.input_bounds();
            let cursor = if state.selected_range() == left && cursor <= value.len() {
                cursor
            } else {
                state.cursor()
            };
            let mut quads = Vec::new();
            let place = |range: &Range<usize>, color: Rgba| {
                let mut bounds = state.range_to_bounds(range)?;
                bounds.size.width = bounds.size.width.max(bounds.size.height * 0.4);
                Some(gpui::fill(bounds, color))
            };
            for found in &found {
                let lines = lines_of(&value, found);
                quads.extend(lines.iter().filter_map(|l| place(l, WARNING.alpha(0x40))));
            }
            for range in &selected {
                let lines = lines_of(&value, range);
                quads.extend(
                    lines
                        .iter()
                        .filter_map(|l| place(l, rgba(accent << 8 | 0x40))),
                );
            }
            if has_cursor {
                let next = value[cursor..].chars().next().filter(|c| *c != '\n');
                let end = cursor + next.map_or(0, char::len_utf8);
                quads.extend(place(&(cursor..end), rgba(accent << 8 | 0x90)));
            }
            window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                for quad in quads {
                    window.paint_quad(quad);
                }
            });
        },
    )
    .absolute()
    .size_full()
    .into_any_element()
}

/// The mode, and what was typed of a command so far.
fn vim_line(editor: &Editor, accent: u32) -> Div {
    let pending = editor.vim.pending();
    let is_line = pending.starts_with([':', '/', '?']);
    let recording = editor.vim.recording().map(|name| format!("@{name}"));
    row()
        .h(dp(18.))
        .px_1()
        .gap_2()
        .flex_shrink_0()
        .border_t_1()
        .border_color(DIVIDER.rgb())
        .text_size(dp(11.))
        .font_family("monospace")
        .child(
            div()
                .text_color(rgb(accent))
                .child(mode_name(editor.vim.mode())),
        )
        .children(recording.map(|name| div().text_color(BAD.rgb()).child(name)))
        .when(is_line, |line| line.child(label(pending.clone())))
        .children((editor.message.clone()).map(|message| muted(message).truncate()))
        .child(div().flex_1())
        .when(!is_line, |line| line.child(label(pending)))
}

#[cfg(test)]
mod tests {
    use super::{Key, Mode, gpui, line_of, lines_of, vim_key};

    fn pressed(keys: &'static str, typed: Option<&'static str>) -> gpui::Keystroke {
        gpui::Keystroke {
            key_char: typed.map(Into::into),
            ..gpui::Keystroke::parse(keys).unwrap()
        }
    }

    #[test]
    fn vim_takes_its_keys_and_leaves_those_of_the_app() {
        let normal = |keys, typed| {
            vim_key(&pressed(keys, typed), Mode::Normal, |key| {
                key == Key::Ctrl('n')
            })
        };
        assert_eq!(normal("shift-4", Some("$")), Some(Key::Char('$')));
        assert_eq!(normal("space", Some(" ")), Some(Key::Char(' ')));
        assert_eq!(normal("escape", None), Some(Key::Esc));
        assert_eq!(normal("ctrl-d", None), Some(Key::Ctrl('d')));
        // AltGr writes brackets on some keyboards.
        assert_eq!(normal("ctrl-alt-8", None), None);
        for keys in ["ctrl-k", "ctrl-s", "alt-1", "ctrl-shift-v", "super-d", "f5"] {
            assert_eq!(normal(keys, None), None, "{keys}");
        }
    }

    #[test]
    fn while_typing_pasting_stays_as_it_is() {
        let typing = |keys| vim_key(&pressed(keys, None), Mode::Insert, |_| false);
        assert_eq!(typing("ctrl-v"), None);
        assert_eq!(typing("ctrl-a"), None);
        assert_eq!(typing("ctrl-w"), Some(Key::Ctrl('w')));
        assert_eq!(typing("escape"), Some(Key::Esc));
    }

    #[test]
    fn selections_are_drawn_line_by_line() {
        let text = "one\n\nthree";
        assert_eq!(lines_of(text, &(1..8)), [1..3, 4..4, 5..8]);
        assert_eq!(lines_of(text, &(0..5)), [0..3, 4..4]);
        assert_eq!(line_of(text, 4), 4..4);
        assert_eq!(line_of(text, 10), 5..10);
    }
}
