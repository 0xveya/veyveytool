# veyveytool-memory

Low-level access to a running game, shared by every game crate.

- **Attaching (`attached`)**: finds the game process (native Windows or
  Proton/Wine on Linux), opens it once per process and keeps the handle in a
  global so every crate reads the same game.
- **Reading and writing (`sys`, `address`)**: typed reads and writes of game
  memory (`/proc/<pid>/mem` on Linux, `ReadProcessMemory` on Windows), plus
  pointer chains and module-relative addresses.
- **Signature scanning (`aob_scanner`)**: IDA-style patterns (`48 8b 0d ? ? ? ?`)
  scanned in memory only, with RIP-relative resolution and `cached_scan` so each
  signature is searched once per attach.
- **PE parsing (`pe`)**: section and module layout from the loaded image, used to
  bound scans and to tell game versions apart (`game_version`).
- **Assembled code (`asm`)**: templates built by `asm_folder!` (see
  [`veyveytool-game-macros`](../macros/README.md)) with `patch` helpers that
  fill in absolute addresses and `rel32` jumps before the code is written into a
  code cave.
- **Camera layout (`camera`)**: the render camera shape every FromSoftware game
  since Dark Souls shares (rows R, U, F and position C as four `f32x4`, then
  vertical FoV, aspect, near and far) and helpers to NOP the game's own camera
  stores so a free camera sticks.
- `appdata`, `slice_ops`: game save-folder lookup and small byte helpers.

## Credits

Written with AI as part of [veyveytool](../../../README.md#credits), rebuilt from
the [gubtool](https://github.com/scolopendraa/gubtool) fork's memory layer.
