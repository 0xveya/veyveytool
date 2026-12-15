# veyveytool-workspaces

Toolkit-independent building blocks for pane workspaces.

- `layout::Layout<T>`: a serializable split tree with `split`, `without`,
  `values`, `normalize` and narrow-window fitting.
- `share`: `vey1:<kind>:<payload>` codes (JSON, deflate, base64url) that
  survive chat formatting, plus `size_note` for Discord's 2000-character limit.
  Decoding refuses codes over `MAX_CODE` characters and payloads that unpack
  past 1 MB.
- `Layout::validate` rejects a pane listed twice, split ratios outside (0, 1)
  and nesting deeper than `MAX_DEPTH`; `same_panes` is a strict same-set check.
  Imports validate before anything is stored.
- `Workspaces<S>`: user-built workspaces over any `Copy` slot type, with a
  name, icon, notes, an optional game and run for grouping, slot add/remove
  and share-code export/import (imported names are de-duplicated).
- `Canvas<S>` and `Frame<S>`: a workspace's free-form canvas, with each
  pane's position and size in canvas units and the zoom. `frames_for` lays
  out panes that have no frame yet after the framed ones (so canvases from
  the earlier column strip keep their order), `set_frame` clamps sizes and
  `retain` drops frames of removed panes.
- `layout::Saved<T>`: the last layout per key, matched against the panes a
  view expects.

The crate stores nothing itself; serialize `Workspaces<S>` wherever the
application keeps its settings.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Uses
[serde](https://serde.rs/) and [flate2](https://github.com/rust-lang/flate2-rs)
for compact share codes.
