use std::time::{Duration, Instant};
use veyveytool_vim::{Ask, Key, MapMode, Mode, View, Vim};
use veyveytool_vim_lua::{Config, EXAMPLE};

struct Editor {
    vim: Vim,
    config: Config,
    text: String,
    cursor: usize,
    message: Option<String>,
    asks: Vec<Ask>,
}

fn read(source: &str) -> Config {
    let config = Config::read("notes.lua", source, Vim::default()).unwrap();
    assert_eq!(config.error, None);
    config
}

fn error(source: &str) -> String {
    let result = Config::read("notes.lua", source, Vim::default());
    result.map_or_else(|error| error, |config| config.error.expect("an error"))
}

impl Editor {
    fn view(text: &str, cursor: usize) -> View<'_> {
        View {
            text,
            cursor,
            shown: 0..10,
        }
    }

    fn new(source: &str, text: &str) -> Self {
        let config = read(source);
        let mut vim = Vim::new(config.options);
        vim.keymap = config.keymap.clone();
        vim.open(text);
        Self {
            vim,
            config,
            text: text.into(),
            cursor: 0,
            message: None,
            asks: Vec::new(),
        }
    }

    fn press(&mut self, keys: &str) -> &mut Self {
        for key in Key::parse(keys) {
            let mut outcome = self
                .vim
                .key(key, &Self::view(&self.text, self.cursor), &mut ());
            loop {
                if let Some(edit) = outcome.edit.take() {
                    self.text.replace_range(edit.range, &edit.text);
                }
                self.cursor = outcome.cursor;
                self.message = outcome.message.take();
                let Some(Ask::Call(function)) = outcome.asks.first() else {
                    break;
                };
                let view = Self::view(&self.text, self.cursor);
                outcome = (self.config).call(*function, &mut self.vim, &view, &mut ());
            }
            self.asks = outcome.asks;
            if let (false, Key::Char(c)) = (outcome.is_handled, key) {
                self.text.insert(self.cursor, c);
                self.cursor += c.len_utf8();
            }
        }
        self
    }
}

#[test]
fn the_example_works_as_it_is_and_with_everything_on() {
    let config = read(EXAMPLE);
    assert!(config.problems.is_empty());
    assert_eq!(config.keymap.mappings(), []);
    let on = EXAMPLE.lines().map(|line| {
        let code = line.strip_prefix("-- ").unwrap_or(line);
        let is_code = ["vim.", "  ", "end"].iter().any(|c| code.starts_with(c));
        if is_code { code } else { line }
    });
    let on = on.collect::<Vec<_>>().join("\n");
    let mut editor = Editor::new(&on, "- [ ] parry");
    assert_eq!(editor.press("<Space>x").text, "- [x] parry");
    assert_eq!(editor.press("<Space>x").text, "- [ ] parry");
    assert_eq!(editor.press("u").text, "- [x] parry");
    assert_eq!(editor.press("dL").text, "");
    editor.press("<Space>d");
    assert_eq!((editor.text.len(), editor.cursor), (10, 9));
    editor.press("<Space>fg");
    assert_eq!(editor.asks, vec![Ask::Command("GrepNotes".into())]);
    assert!(editor.config.options.uses_clipboard);
    assert_eq!(editor.config.timeout, Duration::from_secs(1));
}

#[test]
fn options_and_mappings_come_out() {
    let config = read(
        r#"
        vim.o.ignorecase = false
        vim.opt.shiftwidth = 4
        vim.o.clipboard = ""
        vim.o.timeoutlen = 300
        vim.o.number = true
        vim.g.mapleader = ","
        vim.keymap.set({ "n", "v" }, "<leader>a", "x", { desc = "one" })
        vim.keymap.set("n", "b", "y")
        vim.keymap.del("n", "b")
        vim.cmd("nnoremap c d")
        assert(vim.o.shiftwidth == 4 and vim.g.mapleader == ",")
    "#,
    );
    assert!(!config.options.ignore_case && !config.options.uses_clipboard);
    assert_eq!(config.options.shift_width, 4);
    assert_eq!(config.timeout, Duration::from_millis(300));
    assert_eq!(config.problems, ["notes.lua:6: There's no option number"]);
    let mappings = config.keymap.mappings().iter();
    let mappings: Vec<_> = mappings.map(|m| (m.mode, m.from.clone())).collect();
    let expected = [
        (MapMode::Normal, Key::parse(",a")),
        (MapMode::Visual, Key::parse(",a")),
        (MapMode::Normal, Key::parse("c")),
    ];
    assert_eq!(mappings, expected);
}

#[test]
fn functions_change_the_text_in_one_step() {
    let source = r#"
        vim.keymap.set("n", "Q", function()
          local at = vim.api.nvim_win_get_cursor(0)
          vim.api.nvim_buf_set_lines(0, 0, 0, false, { "Title", "" })
          vim.cmd("normal! A!")
          vim.api.nvim_feedkeys("x", "n", false)
          vim.api.nvim_win_set_cursor(0, { 1, at[2] })
          print(vim.fn.line("$"), vim.fn.mode())
        end)
        vim.keymap.set("n", "s", "<Cmd>s/o/0/g<CR>")
        vim.keymap.set("i", ";", function() return "<Esc>" .. "0" end, { expr = true })
    "#;
    let mut editor = Editor::new(source, "one two");
    editor.press("lQ");
    assert_eq!(
        (editor.text.as_str(), editor.cursor),
        ("Title\n\none two", 1)
    );
    assert_eq!(editor.message.as_deref(), Some("3 n"));
    assert_eq!(editor.press("u").text, "one two");
    assert_eq!(editor.press("s").text, "0ne tw0");
    editor.press("A!;");
    assert_eq!((editor.text.as_str(), editor.cursor), ("0ne tw0!", 0));
    assert_eq!(editor.vim.mode(), Mode::Normal);
}

#[test]
fn text_is_put_where_the_cursor_is() {
    let put = |args: &str, keys: &str| {
        let source =
            format!("vim.keymap.set({{'n', 'i'}}, 'Q', function() vim.api.nvim_put({args}) end)");
        let mut editor = Editor::new(&source, "é two\nsix");
        editor.press(keys);
        (editor.text, editor.cursor)
    };
    assert_eq!(
        put("{'ab'}, 'c', true, true", "Q"),
        ("éab two\nsix".into(), 3)
    );
    assert_eq!(
        put("{'ab'}, 'c', false, false", "jQ"),
        ("é two\nabsix".into(), 7)
    );
    assert_eq!(
        put("{'ab', 'c'}, 'c', true, true", "iQ"),
        ("ab\ncé two\nsix".into(), 4)
    );
    assert_eq!(
        put("{'ab'}, 'l', true, false", "Q"),
        ("é two\nab\nsix".into(), 0)
    );
    assert_eq!(
        put("{'ab'}, 'l', true, true", "jQ"),
        ("é two\nsix\nab".into(), 11)
    );
}

#[test]
fn what_comes_before_a_mistake_counts() {
    let source = "vim.keymap.set('i', 'jk', '<Esc>')\nnone()\nvim.keymap.set('n', 'Q', 'x')";
    let config = Config::read("notes.lua", source, Vim::default()).unwrap();
    assert!(config.error.unwrap().starts_with("notes.lua:2: "));
    assert_eq!(config.keymap.mappings().len(), 1);
    // Here nothing was run.
    let source = "vim.keymap.set('i', 'jk', '<Esc>')\nlocal = 3";
    assert!(Config::read("notes.lua", source, Vim::default()).is_err());
}

#[test]
fn errors_say_where() {
    assert_eq!(
        error("\nvim.keymap.set('q', 'a', 'b')"),
        "notes.lua:2: There's no mode q"
    );
    assert_eq!(
        read("vim.keymap.set('n', '<A-j>', 'j')").problems,
        ["notes.lua:1: There's no key <A-j>"]
    );
    assert!(error("vim.x.y = 1").starts_with("notes.lua:1: attempt to index"));
    assert!(error("local = 3").starts_with("notes.lua:1: "));
    let mut editor = Editor::new("vim.keymap.set('n', 'Q', function()\nnone() end)", "one");
    editor.press("Q");
    let message = editor.message.clone().unwrap();
    assert!(
        message.starts_with("notes.lua:2: attempt to call"),
        "{message}"
    );
    assert_eq!(editor.press("x").text, "ne");
}

#[test]
fn nothing_gets_out_or_hangs() {
    for name in [
        "io",
        "require",
        "load",
        "dofile",
        "debug",
        "package",
        "os.execute",
        "os.remove",
    ] {
        read(&format!("assert({name} == nil)"));
    }
    read("local ok, why = pcall(error, 'no') assert(not ok and why == 'no')");
    read("local ok, a, b = pcall(math.max, 1, 2) assert(ok and a == 2 and b == nil)");
    let start = Instant::now();
    assert_eq!(error("while true do end"), "notes.lua:1: It took too long");
    error("while true do pcall(function() while true do end end) end");
    error("local all = {} for i = 1, 1e9 do all[i] = ('x'):rep(1e6) .. i end");
    assert!(start.elapsed() < Duration::from_secs(5));
}
