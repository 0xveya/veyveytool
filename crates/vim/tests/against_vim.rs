//! Compares with what real Vim made of the same keys, see `record.vim`.
use std::fmt::Write as _;
use veyveytool_vim::{Key, Mode, Options, View, Vim};

/// What an editor does with a key in insert mode.
fn type_key(key: Key, text: &mut String, cursor: &mut usize) {
    let line = text[..*cursor].rfind('\n').map_or(0, |i| i + 1);
    let new = match key {
        Key::Char(c) => c.to_string(),
        Key::Enter => {
            while text[*cursor..].starts_with(' ') {
                text.remove(*cursor);
            }
            let line = &text[line..*cursor];
            let words = line.trim_start_matches(' ');
            format!("\n{}", &line[..line.len() - words.len()])
        }
        Key::Backspace => {
            *cursor -= text[..*cursor]
                .chars()
                .next_back()
                .map_or(0, char::len_utf8);
            text.remove(*cursor);
            return;
        }
        key => panic!("{key:?} isn't typed in the cases"),
    };
    text.insert_str(*cursor, &new);
    *cursor += new.len();
}

fn run(text: &str, keys: &str) -> String {
    let mut vim = Vim::new(Options {
        ignore_case: false,
        smart_case: false,
        shift_width: 2,
        auto_indent: true,
        uses_clipboard: false,
    });
    let mut now = text.to_owned();
    let mut cursor = 0;
    vim.open(text);
    let keys = Key::parse(&keys.replace("<Space>", " "));
    for key in keys.into_iter().chain([Key::Esc]) {
        let view = View {
            text: &now,
            cursor,
            shown: 0..24,
        };
        let outcome = vim.key(key, &view, &mut ());
        if let Some(edit) = outcome.edit {
            now.replace_range(edit.range, &edit.text);
        }
        cursor = outcome.cursor;
        if !outcome.is_handled {
            type_key(key, &mut now, &mut cursor);
        }
    }
    assert_eq!(vim.mode(), Mode::Normal);
    let start = now[..cursor].rfind('\n').map_or(0, |i| i + 1);
    let line = now[..cursor].matches('\n').count() + 1;
    let register = vim.register('"').unwrap_or_default();
    let shown = |t: &str| t.replace('\\', "\\\\").replace('\n', "\\n");
    format!(
        "{}\t{line}\t{}\t{}",
        shown(&now),
        cursor - start + 1,
        shown(&register)
    )
}

fn compare(cases: &str, expected: &str) {
    let cases = cases
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    let mut wrong = String::new();
    let mut count = 0;
    let mut expected = expected.lines();
    for case in cases {
        let (text, keys) = case.split_once('\t').expect("a text and keys");
        let expected = expected.next().expect("one line per case");
        let got = run(&text.replace("\\n", "\n"), keys);
        count += 1;
        if got != expected {
            let _ = writeln!(
                wrong,
                "{keys}  on  {text}\n   vim: {expected}\n  ours: {got}"
            );
        }
    }
    let bad = wrong.lines().count() / 3;
    assert!(wrong.is_empty(), "{bad} of {count} differ:\n{wrong}");
}

#[test]
fn does_what_vim_does() {
    compare(include_str!("cases.txt"), include_str!("expected.txt"));
}

/// `VIM_CASES=dir` with a `cases.txt` and what `record.vim` made of it.
#[test]
fn does_what_vim_does_with_more_cases() {
    let Ok(dir) = std::env::var("VIM_CASES") else {
        return;
    };
    let read = |name| std::fs::read_to_string(format!("{dir}/{name}")).expect("both files");
    compare(&read("cases.txt"), &read("expected.txt"));
}
