# veyveytool-core

Reusable APIs for a replacement desktop UI, CLI, or other frontend. This crate
has no GPUI dependency and does not create windows. The desktop uses the same game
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
- `maps`: embedded map packs (compiled from `data/maps/tables/` via
  `veyveytool-map-macros`), `[[links]]` in notes (partial links need every
  word; map places rank ahead of catalog items), travel warps and progress
  tracking.
- `camera`: photo-mode worker for Elden Ring, DSR, DS2 SotFS and DS3
  (`Worker`, `Session`, `Command`, `Snapshot`, `Controls`) driving
  `veyveytool-camera` on a 180 Hz frame thread (per-game `Capabilities` gate
  HUD, pause, speed, time of day, stealth and model hiding), reading controllers via
  `veyveytool-controller::PadReader`, persisting paths/spots/slots/config in
  `data.sqlite`, and (with feature `overlay`) publishing world-space keyframe
  markers and sampling/blocking in-game keyboard, mouse and gamepad input
  through `veyveytool-overlay-host`.
- `fights`: records boss fights in Elden Ring once per frame while recording is
  on (`Control`, `Action`, `Status`) into `veyveytool-storage`'s `Fights`, and
  sums stored attempts up (`summary`). The format and the rules for how an
  attempt went are in `veyveytool-fights`.
- `game_overlay`, `game_panel` (feature `overlay`): the one link to the
  overlay in each game, shared by layers, and the panel of
  `veyveytool-panel` on a thread of its own.
- `game_hud`: what else stays over each game, like the run or the play time,
  and where its windows and pieces are (`game-panel.toml`).
- `overlay` (feature `overlay`): in-game drawing helpers and test patterns
  behind `veyveytool agent overlay <game> ...`.
- `agent`: the JSON-per-step automation CLI behind `veyveytool agent`
  (including `camera <er|ds1|ds2|ds3> ...` and `overlay <game> ...`).
- `input`: virtual keyboard (uinput on Linux, `SendInput` scancodes on
  Windows) and virtual gamepad (Linux) for `agent key`/`pad` and DSR lock-on.
- `hits`: hits on the player, new games and event flags of the attached game,
  for `veyveytool-hits`; `ready`: runs to start from, with every boss of a game
  or only those the story needs.
- `facts`: what a save made right now is about, such as the boss and the level;
  `save_settings`: switches that come with a save.
- `own`, `saves`: commands of veyveytool itself for hotkeys, such as
  `veyveytool command run --game ds3 saves next`.
- `startup_spawn`: new-game item spawn config (`startup-spawn.toml`).
- `acts`: act names per game and enemy, with share-code import and export.
- `presets`, `custom`: named layout presets and custom workspaces (built on `veyveytool-workspaces`).
- Act names, presets, custom workspaces, saved layouts, map instances, runs,
  tallies, icons, camera data and event log history are stored in
  `data.sqlite` through `veyveytool-storage`; their `load`/`save` calls block on
  the database, so frontends call them off the UI thread.
- `desktop_hotkeys`: cross-game global hotkeys (built on `veyveytool-hotkeys`),
  each with an optional controller gesture (`pad`, recognized by
  `veyveytool-controller`; `pad_bindings` validates them).
- `game`: re-export of [`veyveytool-games`](../games/README.md), the per-game
  commands and camera table.

Features: `inspector` (default; enables the Bosses & AI section), `overlay`
(pulls in `veyveytool-overlay-host`), and `overlay-bundle` (enables `overlay`
and `veyveytool-overlay-host/bundle-dll`).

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

Game attachment is process-global. Run one `service` per process, and use it
for all game operations in that process. The service rejects a second instance.
The lower-level APIs are also public for existing integrations, but their caller
must serialize access and keep a Tokio runtime active during attachment and
asynchronous actions. Catalog reads and settings do not require attachment.

Use `mise run check:core`, `mise run lint:core`, and `mise run test:core` from the
workspace root. A fork can depend on this crate by path with
`package = "veyveytool-core"`; the game crates are in this repository under
`crates/games`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Game bindings,
memory patterns, and practice-tool catalogs build on
[gubtool](https://github.com/scolopendraa/gubtool),
[SilkySouls](https://github.com/borgCode/SilkySouls),
[DSR-Gadget](https://github.com/JKAnderson/DSR-Gadget),
[fromsoftware-rs](https://github.com/vswarte/fromsoftware-rs),
[SoulSplitter](https://github.com/FrankvdStam/SoulSplitter),
[TarnishedTool](https://github.com/borgCode/TarnishedTool),
and [bawa](https://github.com/sarowish/bawa). The 2D maps are made from the
games' files, as [`data/maps`](../../data/maps/README.md) says.
