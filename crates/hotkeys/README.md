# veyveytool-hotkeys

Detect the desktop and register global hotkeys with it, without knowing what
the hotkeys run.

```rust
use veyveytool_hotkeys::{Binding, Desktop, apply};

let bindings = vec![Binding {
    combo: "Ctrl+Alt+F1".into(),
    label: "No Death".into(),
    program: "/usr/bin/veyveytool".into(),
    args: vec!["command".into(), "run".into(), "--game".into(), "elden-ring".into(), "no-death".into(), "toggle".into()],
}];
let message = apply(Desktop::detect(), &bindings, false, state_dir)?;
```

| Desktop | What `apply` does |
| --- | --- |
| niri | writes a managed bindings file and prepends a validated `include` |
| Hyprland | writes `~/.config/hypr/veyveytool.conf` and sources it |
| GNOME | adds custom keybindings with `gsettings` |
| Windows | nothing to write: call `listen` for an in-process low-level keyboard hook |
| KDE Plasma | creates launchers and opens the Shortcuts settings |

Edited configs get a one-time backup in `state_dir`; `apply(.., true, ..)`
removes everything again. `combination` validates and normalizes
combinations, and `render_combo` converts them to each desktop's syntax.

`taken` tells which combinations already do something else on niri, Hyprland and
GNOME, or belong to another program on Windows. niri then never runs ours.

On Windows, `listen(&combos, rules)` installs one process-wide `WH_KEYBOARD_LL` hook
(it keeps working over fullscreen games) and returns a channel of fired
binding indices; calling it again swaps the table, and dropping the returned
`Listener` disables it. `Rules` can leave the keys to the game too, or run them only
while the game from `set_game` has the focus. `from_keystroke` turns a toolkit key event into a
combination for shortcut capture fields.

Right Shift and Right Ctrl can be a hotkey alone (`is_alone`). They run only while
the game from `set_game` has the focus, and the game still gets them. No desktop
binds those, so on Linux `listen_alone(&combos)` asks the X server that Proton's
games run in; a game with its own Wayland window isn't heard. When that server
goes away, `Listener::is_over` says so, and a new one has to be made.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Global hotkey
UX and preset conventions were inspired by
[SilkySouls](https://github.com/borgCode/SilkySouls) alongside upstream
compositor/OS docs for niri, Hyprland, GNOME, KDE Plasma, and Win32.
