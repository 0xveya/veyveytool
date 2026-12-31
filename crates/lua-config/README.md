# veyveytool-lua-config

What `init.lua` sets: every setting the app keeps in a TOML file, under the
same names. The names, types and allowed words come from the schemas of the
settings' own types ([`veyveytool_core::settings`]), so a new setting is there
without anything to add. One that a file from somebody else must not decide is
left out with `#[schemars(extend("x-lua" = false))]`.

```lua
local vt = veyveytool -- `vt` is there as well

vt.appearance.theme = "Nord"
vt.hits.apart_ms = 2000        -- `apart-ms` in hits.toml
vt.hits_look.colors.hit = "#ff5555"
vt.home = { screen = "bosses", loads_save = true }
table.insert(vt.sidebar.hidden, "map")
```

A table that's assigned is laid over the one there is, and lists are replaced.
Names and values that can't be are told with their line, and everything else
still counts. Text that leads into the network is refused, so that a file from
somebody else can't make Windows log in there.

Besides settings there are

| | |
| --- | --- |
| `vt.keymap.set(key, does, { desc = … })`, `del(key)` | keys like `<C-S-e>` or `Ctrl+Shift+E` |
| `vt.hotkey.set(key, command, { games = …, pad = … })`, `del(key)` | global hotkeys, instead of what the key did in these games. Right Shift opens the panel unless the panel gets another key or `del("<RShift>")` is there |
| `vt.palette.add(title, does, { detail = … })` | a row in the palette |
| `vt.on(event, function)` | `attach`, `detach`, `split` and `theme` |
| `vt.cmd("saves next")` | in a function, what a hotkey can do |
| `vt.notify(…)`, `print(…)` | shows a line |

where `does` is a function, a command or another key. A `Script` gives them to
the app, which runs a function with `Script::call` and does what it asks for.
Functions get at a game only through commands.

What's set comes out as a `Layer` that `veyveytool_core::config` puts on top
of the files when it reads them, and leaves out when it writes them.

Lua runs in [`veyveytool-lua`](../lua), without files, programs and endless
loops.
