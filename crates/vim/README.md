# veyveytool-vim

Vim's keys for a text, without a window. The editor passes a key, the text and
the cursor, and gets back an edit, the new cursor and what is selected.

```rust
use veyveytool_vim::{Key, View, Vim};

let mut vim = Vim::default();
let text = "Margit dashes, then grabs";
vim.open(text);
let view = |text, cursor| View { text, cursor, shown: 0..1 };

let outcome = vim.key(Key::Char('d'), &view(text, 0), &mut ());
assert_eq!(vim.pending(), "d");
let outcome = vim.key(Key::Char('w'), &view(text, outcome.cursor), &mut ());
let edit = outcome.edit.unwrap();
assert_eq!((edit.range, edit.text.as_str()), (0..7, ""));
```

- **Insert mode is the editor's.** Keys it should handle come back with
  `is_handled: false`, so input methods, suggestions and lists that go on by
  themselves keep working. What was typed is found by comparing the text when
  the mode is left; `.`, counts, macros and blocks use that.
- **The editor may change the text at any time**, for example when something is
  dropped into it. The next key notices, and `u` takes it back.
- `open` is for another text: undo and marks start over, registers and macros
  stay.

## Mappings

`Vim::keymap` has keys that stand for other keys or for a function of the
editor, in normal, visual and insert mode and after an operator.

- `Outcome::waits` says that the keys so far may become a longer mapping. The
  editor calls `timeout` when nothing was typed for a moment.
- In insert mode the letters of a mapping like `jk` are in the text until it's
  complete.
- `u` takes back what a mapping did in one step, and so it does with several
  things done in `at_once`.
- A function comes back as `Ask::Call`, and a line after `:` with a capital,
  like `:FindNote`, as `Ask::Command`.

## What it knows

Counts, registers (`"a`, `"A`, `"0` to `"9`, `"-`, `"_`, the clipboard as `"+`),
marks, macros, `.`, undo and redo.

| | |
| --- | --- |
| Motions | `h j k l w b e ge W B E gE 0 ^ $ g_ _ + - \| f F t T ; , gg G { } ( ) % H M L n N * # g* g#` `'` `` ` `` Ctrl+D U F B |
| Operators | `d c y > < gu gU g~`, with `v` or `V` in between |
| Objects | `w W s p " ' ( [ { < t` with `i` or `a`, `gn` |
| Changes | `x X D C s S r R ~ J gJ p P gp gP i a I A o O gi gI &` Ctrl+A X |
| Visual | by character, line and block, with `o O I A gv` |
| Lines after `:` | `s g v d y m t j pu norm k > < u red noh set w q x`, with ranges; `map` and `noremap` with `n v x o i`, `unmap` |
| Patterns | Vim's, with `\v`, `\V`, `\c` and `\C`; without `\zs`, `\ze`, `\@` and `\1` |

Not there: folds, windows, `gq`, `=`, `U`, the undo tree beyond a line of steps,
spelling, `\=` in `:s` and Vim's script.

## Tests

`tests/cases.txt` has a text and keys per line, and `tests/expected.txt` what
real Vim made of them. After adding cases:

```sh
cd tests && vim -u NONE -i NONE -N -es -S record.vim cases.txt expected.txt
```

With `VIM_CASES=dir` the tests also compare a `cases.txt` and `expected.txt`
from there, for long random ones.
