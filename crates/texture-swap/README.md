# veyveytool-texture-swap

Use `open` and `scan` on a worker thread. Each batch contains texture names,
dimensions, format, game paths and entry indices. Keep batches while the scan
continues. Pass the targets chosen from `groups` to `Store::apply`, with any
enabled mod folders in priority order. The store and cache must be private
folders outside the game.

```nu
veyveytool textures replace dsr 'Title_edited.png'
veyveytool textures replace dsr logo.png --as 'menu/english/menu_local.tpf.dcx::Title'
veyveytool textures list dsr --json
veyveytool textures remove dsr Title
```

A matching name with different pictures needs a choice. Use the game path and
name printed by the command to target one file. Changes keep the picture as
supplied and rebuild the affected archives from the selected mod or game.
The folder printed by the command belongs to the app and changes with edits.

`scan` goes from menus over texture packs to models with two threads and keeps
its result beside the archives' sizes and dates. The first look through all of
Dark Souls III takes 2.5 minutes, a menu texture is found in under a second.
Copies count as one texture: equal data under the same name, and Elden Ring's
`menu/hi` and `menu/low`. The command stops at the first match outside the
menus; the app goes on and adds copies it finds later.

Elden Ring's archives keep the packed blocks that didn't change. The changed ones
aren't packed: there's no Kraken packer, and the game crashes with `DFLT` files.

Each change writes a new folder with hard links to what stayed the same, then
replaces `library.json`, so a failure leaves the previous state. A folder in use
by a running game stays until the next start.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
