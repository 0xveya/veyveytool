# veyveytool-desktop-entry

`exec` writes a program and its arguments as the value of `Exec` in a
[desktop entry](https://specifications.freedesktop.org/desktop-entry-spec/latest/exec-variables.html).
Its quoting is not a shell's: single quotes mean nothing there, `%` starts a
field code, and a backslash is escaped once for the argument and once more for
the value. What an entry can't hold, such as a line break, is an error.

Setup uses it for the menu entry on Linux and `veyveytool-hotkeys` for its
launchers in KDE.

```sh
cargo test --locked -p veyveytool-desktop-entry
```

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
