//! What the editor sees, and what Vim can't be asked about.
use veyveytool_vim::{Ask, Clipboard, Edit, Key, Mode, Options, Outcome, View, Vim};

struct Editor {
    vim: Vim,
    text: String,
    cursor: usize,
    clipboard: Copied,
    last: Outcome,
}

#[derive(Default)]
struct Copied(Option<String>);

impl Clipboard for Copied {
    fn get(&mut self) -> Option<String> {
        self.0.clone()
    }

    fn set(&mut self, text: &str) {
        self.0 = Some(text.to_owned());
    }
}

impl Editor {
    fn new(text: &str) -> Self {
        let mut vim = Vim::new(Options::default());
        vim.open(text);
        Self {
            vim,
            text: text.to_owned(),
            cursor: 0,
            clipboard: Copied::default(),
            last: Outcome::default(),
        }
    }

    fn press(&mut self, keys: &str) -> &mut Self {
        for key in Key::parse(keys) {
            let view = View {
                text: &self.text,
                cursor: self.cursor,
                shown: 0..10,
            };
            let outcome = self.vim.key(key, &view, &mut self.clipboard);
            if let Some(Edit { range, text }) = &outcome.edit {
                self.text.replace_range(range.clone(), text);
            }
            self.cursor = outcome.cursor;
            if let (false, Key::Char(c)) = (outcome.is_handled, key) {
                self.text.insert(self.cursor, c);
                self.cursor += c.len_utf8();
            }
            self.last = outcome;
        }
        self
    }
}

#[test]
fn letters_in_insert_mode_are_for_the_editor() {
    let mut editor = Editor::new("one");
    editor.press("i");
    assert_eq!(editor.vim.mode(), Mode::Insert);
    editor.press("a");
    assert!(!editor.last.is_handled);
    assert_eq!(editor.last.edit, None);
    editor.press("<Esc>");
    assert!(editor.last.is_handled);
    assert_eq!((editor.text.as_str(), editor.cursor), ("aone", 0));
}

#[test]
fn undo_takes_back_what_the_editor_did() {
    let mut editor = Editor::new("one\ntwo");
    editor.press("l");
    // A picture is dropped into the text.
    editor.text.insert_str(3, "![](a.png)");
    editor.press("j");
    assert_eq!(editor.press("u").text, "one\ntwo");
    assert_eq!(editor.press("<C-r>").text, "one![](a.png)\ntwo");
}

#[test]
fn undo_stops_at_the_text_that_was_opened() {
    let mut editor = Editor::new("one");
    editor.press("xuuu");
    assert_eq!(editor.text, "one");
    editor.vim.open("two");
    editor.text = "two".into();
    editor.cursor = 0;
    assert_eq!(editor.press("u").text, "two");
}

#[test]
fn a_macro_ends_where_something_fails() {
    let mut editor = Editor::new("a,b,c");
    assert_eq!(editor.press("qaf,xq5@a").text, "abc");
    let mut editor = Editor::new("one\ntwo\nthree");
    assert_eq!(editor.press("qaA!<Esc>jq9@a").text, "one!\ntwo!\nthree!");
    // One that calls itself comes to an end too.
    let mut editor = Editor::new("one two three four");
    assert_eq!(editor.press("qqqqqdw@qq@q").text, "");
}

#[test]
fn yanks_and_deletes_go_to_the_clipboard() {
    let mut editor = Editor::new("one two");
    editor.press("yw");
    assert_eq!(editor.clipboard.0.as_deref(), Some("one "));
    // Copied somewhere else since then.
    editor.clipboard.0 = Some("three\n".into());
    assert_eq!(editor.press("p").text, "one two\nthree");
}

#[test]
fn shows_what_is_selected() {
    let mut editor = Editor::new("one two\nthree\nfour");
    assert_eq!(editor.press("wve").last.selected, vec![4..7]);
    assert_eq!(editor.press("V").last.selected, vec![0..7]);
    assert_eq!(
        editor.press("<Esc>gg<C-v>jl").last.selected,
        vec![0..2, 8..10]
    );
    assert!(editor.press("<Esc>").last.selected.is_empty());
}

#[test]
fn shows_what_is_typed_and_found() {
    let mut editor = Editor::new("one two one");
    assert_eq!(editor.press("2d").vim.pending(), "2d");
    editor.press("<Esc>/on");
    assert_eq!(editor.vim.pending(), "/on");
    assert_eq!(editor.vim.found(&editor.text), vec![0..2, 8..10]);
    editor.press("<CR>");
    assert_eq!(editor.cursor, 8);
    editor.press(":noh<CR>");
    assert!(editor.vim.found(&editor.text).is_empty());
    editor.press("/nothing<CR>");
    assert_eq!(editor.last.message.as_deref(), Some("Not found"));
}

#[test]
fn asks_to_save_and_close() {
    let mut editor = Editor::new("one");
    assert_eq!(editor.press(":w<CR>").last.asks, vec![Ask::Save]);
    assert_eq!(
        editor.press(":wq<CR>").last.asks,
        vec![Ask::Save, Ask::Close]
    );
    assert_eq!(editor.press("ZQ").last.asks, vec![Ask::Close]);
    editor.press(":nonsense<CR>");
    assert_eq!(
        editor.last.message.as_deref(),
        Some("There's no command :nonsense")
    );
}

#[test]
fn stays_on_whole_characters() {
    let mut editor = Editor::new("ñ 🏴‍☠️é x");
    assert_eq!(editor.press("wx").text, "ñ é x");
    assert_eq!(editor.press("0rü").text, "ü é x");
    assert_eq!(editor.press("$i🗡<Esc>x").text, "ü é x");
}

/// The keys so far, shown when something goes wrong.
struct Pressed(Vec<Key>);

impl Drop for Pressed {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let last = self.0.len().saturating_sub(30);
            eprintln!("after {:?}", &self.0[last..]);
        }
    }
}

/// No keys, however senseless, make it panic or leave the text.
#[test]
fn survives_any_keys() {
    let keys = Key::parse("hjklwbeWBEG{}()%fFtT;,ggdcyx<lt>>ujpPrRsSoOaiIAvV~J.@q\"'`mnN*#0$^_123/:?&\\[]<Esc><CR><BS><C-v><C-r><C-a><C-x><C-w><C-u><C-d><C-f> ")
        .into_iter()
        .chain([Key::Esc; 6])
        .collect::<Vec<_>>();
    let mut random = 0x2545_f491_4f6c_dd1d_u64;
    for round in 0..300 {
        let mut editor = Editor::new("é one (two)\n\n  \"three\" <b>four</b>.\n🏴‍☠️ - 41\n");
        let mut pressed = Pressed(Vec::new());
        for _ in 0..200 {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            let key = keys[usize::try_from(random >> 33).unwrap() % keys.len()];
            pressed.0.push(key);
            let view = View {
                text: &editor.text,
                cursor: editor.cursor,
                shown: 0..3,
            };
            let outcome = editor.vim.key(key, &view, &mut editor.clipboard);
            if let Some(edit) = &outcome.edit {
                editor.text.replace_range(edit.range.clone(), &edit.text);
            }
            editor.cursor = outcome.cursor;
            assert!(editor.text.is_char_boundary(editor.cursor), "round {round}");
            if editor.text.len() > 20_000 {
                break;
            }
        }
    }
}

#[test]
fn the_mouse_selects_too() {
    let mut editor = Editor::new("one two three");
    let view = View {
        text: &editor.text,
        cursor: 4,
        shown: 0..1,
    };
    editor.vim.select(&view, 4..7);
    assert_eq!(editor.vim.mode(), Mode::Visual);
    editor.cursor = editor.vim.cursor();
    assert_eq!(editor.cursor, 6);
    editor.press("c2<Esc>");
    assert_eq!(editor.text, "one 2 three");
}
