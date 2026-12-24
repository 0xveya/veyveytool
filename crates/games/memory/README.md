# veyveytool-memory

Low-level access to a running game, shared by every game crate.

- **Attaching (`attached`)**: finds the game process (native Windows or
  Proton/Wine on Linux) and holds the one attached process. Readers get a
  per-thread copy checked against an attachment `generation`, so the hot path
  takes no lock. `PerAttachment<T>` caches anything resolved against one
  attachment (scanned sites, camera managers) and drops it when the game
  changes.
- **Reading and writing (`sys`, `address`)**: typed reads and writes of game
  memory (`process_vm_readv`/`writev` on Linux, `Read`/`WriteProcessMemory` on
  Windows), plus pointer chains and module-relative addresses. Reads require
  `bytemuck::AnyBitPattern` and writes `NoUninit`, so any bytes the game holds
  are a valid value and nothing undefined is written back.
- **Per-tick snapshots (`frame`)**: inside `frame::scope`, reads are served
  from up to 64 whole 4 KiB pages for at most 2 ms. Linux prefetches the last
  tick's pages in a vectored read. Windows fetches them on demand. Writes and
  remote calls invalidate the pages. Buffers use the `veyveytool-arena` frame pool.
- **Signature scanning (`aob_scanner`)**: IDA-style patterns (`48 8b 0d ? ? ? ?`)
  scanned in memory only, with RIP-relative resolution and `cached_scan` so each
  signature is searched once per attachment.
- **PE parsing (`pe`)**: section and module layout from the loaded image, used to
  bound scans and to tell game versions apart (`game_version`).
- **Assembled code (`asm`)**: templates built by `asm_folder!` (see
  [`veyveytool-game-macros`](../macros/README.md)) with `patch` helpers that
  fill in absolute addresses and `rel32` jumps before the code is written into a
  code cave. `link` fills in every name a routine uses at once, and
  `sys::allocate` gets memory for routines that need more room than a cave has.
- **Camera layout (`camera`)**: the render camera shape every FromSoftware game
  since Dark Souls shares (rows R, U, F and position C as four `f32x4`, then
  vertical FoV, aspect, near and far) and helpers to NOP the game's own camera
  stores so a free camera sticks.
- **Test double (`testing`, feature `testing`)**: `FakeGame` attaches a made-up
  process on the current thread and serves every read and write from in-memory
  pages, so game code runs in unit tests without a game.
- `appdata`, `slice_ops`: the state folder (`$XDG_STATE_HOME/veyveytool` or
  `%APPDATA%\veyveytool`: attach options, event logs, `errors.log`) and small
  byte helpers.

## Testing

```sh
cargo test --locked -p veyveytool-memory --features testing
```

## Credits

Written with AI as part of [veyveytool](../../../README.md#credits), using [gubtool](https://github.com/scolopendraa/gubtool) as a reference.
