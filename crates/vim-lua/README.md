# veyveytool-vim-lua

Vim's keys from [veyveytool-vim](../vim) set up with a Lua file, in the words
Neovim has for it, so that lines from an `init.lua` work.

```rust
use veyveytool_vim::{Key, Vim};
use veyveytool_vim_lua::Config;

let source = r#"
    vim.g.mapleader = " "
    vim.keymap.set("i", "jk", "<Esc>")
    vim.keymap.set("n", "<leader>d", function()
      vim.api.nvim_put({ os.date("%Y-%m-%d") }, "c", true, true)
    end)
"#;
let config = Config::read("notes.lua", source, Vim::default()).unwrap();
assert_eq!(config.keymap.mappings().len(), 2);

let mut vim = Vim::default();
vim.keymap = config.keymap.clone();
```

When a key gives `Ask::Call`, pass its number to `Config::call`.

## What there is

| | |
| --- | --- |
| Keys | `vim.keymap.set` and `del` with `n v x i o`, a string or a function, `remap` and `expr`; `<leader>`, `<Cmd>…<CR>`; `vim.g.mapleader` |
| Options | `vim.o` and `vim.opt` with `ignorecase smartcase shiftwidth autoindent clipboard timeoutlen` |
| `vim.api` | `nvim_set_keymap nvim_feedkeys nvim_replace_termcodes nvim_put nvim_command nvim_get_mode`, `nvim_get`/`set_current_line`, `nvim_win_get`/`set_cursor`, `nvim_buf_get`/`set_lines`, `nvim_buf_line_count` |
| `vim.fn` | `line col getline mode strftime` |
| Others | `vim.cmd`, `vim.notify`, `print`, Lua's `string table math utf8` and `os.date time clock difftime` |

With `Config::new` a runtime that also has other things gets `vim`. After a file
ran in it, `Config::take` gives what it set.

What keeps a file from doing harm is in [veyveytool-lua](../lua).
