# veyveytool-lua-config

What `init.lua` sets: every setting the app keeps in a TOML file, under the
same names. The names, types and allowed words come from the schemas of the
settings' own types ([`veyveytool_core::settings`]), so a new setting is there
without anything to add.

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

What's set comes out as a `Layer` that `veyveytool_core::config` puts on top
of the files when it reads them, and leaves out when it writes them.

Lua runs in [`veyveytool-lua`](../lua), without files, programs and endless
loops.
