# veyveytool-core

Reusable APIs for a replacement desktop UI, CLI, or other frontend. This crate
has no Iced or GPUI dependency and does not create windows. The desktop uses the same game
bindings and command catalog exposed here.

- `catalog`, `action`: feature controls, argument validation, command templates.
- `library`: real per-game boss, checkpoint, item, and category catalogs; travel,
  revive, unlock, spawn, infusion, Ash of War, and affinity actions.
- `connection`, `target`, `events`, `utility`: process discovery, attachment,
  target inspection, event logging with a durable per-game history (stored
  through `veyveytool-storage`, exported as text), menus, shops, and trades.
- `appearance`, `sidebar`, `keybind`, `layout`, `config`: portable settings,
  pin editing, shortcut validation, serializable split layouts (re-exported from `veyveytool-workspaces`), atomic saves.
- `search`, `workspace`: fuzzy command search, navigation history, drafts, library selection, pane movement, detached pane records, and `SavedLayouts` (every feature's last pane layout).
- `service`: bounded commands executed serially on a dedicated thread, with
  Tokio watch snapshots. Frontends can queue actions without blocking rendering.
- `ipc`: the resident protocol: CLI and hotkey commands reach a running
  workspace over `veyveytool-ipc` (Unix-domain sockets / named pipes) with a
  per-workspace token. Forwarding reports `NoResident` / `NoMatch` / `Done`;
  any other error means the outcome is unknown, and nothing is retried.
- `maps`: embedded map packs, `[[links]]` in notes (partial links need every
  word; map places rank ahead of catalog items), travel warps and progress
  tracking.
- `agent`: the JSON-per-step automation CLI behind `veyveytool agent`.
- `acts`: act names per game and enemy, with share-code import and export.
- `presets`, `custom`: named layout presets and custom workspaces (built on `veyveytool-workspaces`).
- Act names, presets, custom workspaces, saved layouts and map instances are
  stored in `data.sqlite` through `veyveytool-storage`; their `load`/`save`
  calls block on the database, so frontends call them off the UI thread.
- `desktop_hotkeys`: cross-game global hotkeys (built on `veyveytool-hotkeys`),
  each with an optional controller gesture (`pad`, recognized by
  `veyveytool-controller`; `pad_bindings` validates them).
- `game`: the full upstream Gubtool API.

```rust,no_run
use veyveytool_core::{game::Game, service::{self, Request}};

fn main() -> anyhow::Result<()> {
    let (client, snapshots) = service::start(Game::EldenRing)?;
    client.send(Request::Scan)?;
    // Observe snapshots.changed().await on the frontend's asynchronous executor.
    // Render snapshots.borrow().clone(); queue attachment only after selection.
    Ok(())
}
```

Gubtool attachment is process-global. Run one `service` per process, and use it
for all game operations in that process. The service rejects a second instance.
The lower-level APIs are also public for existing integrations, but their caller
must serialize access and keep a Tokio runtime active during attachment and
asynchronous actions. Catalog reads and settings do not require attachment.

Use `mise run check:core`, `mise run lint:core`, and `mise run test:core` from the
workspace root. A fork can depend on this crate by path with
`package = "veyveytool-core"`. Cargo fetches the pinned Gubtool dependencies
over SSH; no sibling checkout is required.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Game bindings,
memory patterns, and practice-tool catalogs build on
[gubtool](https://github.com/0xveya/gubtool-fork),
[SilkySouls](https://github.com/306bobby/SilkySouls),
[DSR-Gadget](https://github.com/JKAnderson/DSR-Gadget),
[fromsoftware-rs](https://github.com/vswarte/fromsoftware-rs),
[SoulSplitter](https://github.com/FrankvdStam/SoulSplitter),
[TarnishedTool](https://github.com/0xveya/TarnishedTool),
[bawa](https://github.com/0xveya/bawa), and map datasets derived from
[Smithbox](https://github.com/vawser/Smithbox) and
[noclip.website](https://noclip.website/).
