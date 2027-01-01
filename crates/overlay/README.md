# veyveytool-overlay

Drawing inside games: the protocol between veyveytool and its overlay DLL
(`veyveytool-overlay-dll`), with no dependencies and no OS code, so the app,
the DLL and the tests share it. Depended on by `veyveytool-overlay-dll` and
`veyveytool-overlay-host` (which re-exports it as `veyveytool_overlay_host::overlay`).

- **Buffer** (`protocol`): a fixed, versioned, little-endian layout that lives
  in the game (the DLL exports it as `VEYVEYTOOL_OVERLAY`): a 256-byte header
  (magic, version, slot size, active slot, app control flags, DLL status:
  presents, backend, back-buffer size, state, primitives drawn), a 256-byte
  input block, then two frame slots of 128 KiB.
- **Frames** (`Frame`): screen-space lines, polylines, filled convex polygons,
  circles, rects and text; world-space lines, polylines, wire spheres, rings,
  boxes/frustums (8-corner hexahedra), points and text. Each slot carries how to
  project world space: none, a view-projection matrix from the app, or a
  **remote camera** the DLL reads from game memory every frame through a pointer
  chain (FromSoftware layout: rows right, up, forward, position + FoV), so world
  drawings never lag the camera.
- **Publishing** (`Overlay<M: RemoteMemory>`): double-buffered with a sequence
  lock. The app writes the inactive slot (sequence odd while writing, even when
  done) and then flips the active index; the DLL copies a slot only when its
  sequence was even and unchanged across the copy, so it never draws a torn
  frame. A per-frame TTL hides drawings when the app stops updating.
- **Rendering** (`render`, `Reader`): full validation first (sizes, counts,
  kinds, UTF-8; a malformed frame draws nothing), then drawing through a
  `Painter` trait, with world→screen projection and near-plane clipping in
  homogeneous clip space (`math`).
- **Input** (`InputState`): the DLL writes, once per present, a sequence-locked
  sample: frame counter, QPC time, foreground flag, cursor, mouse delta (raw
  input counts when the game window receives `WM_INPUT`, otherwise cursor
  pixels), wheel, and — when the app sets `CONTROL_SAMPLE_INPUT` — all 256
  virtual keys (`GetAsyncKeyState`), mouse buttons and the first XInput pad.
  Control flags `CONTROL_BLOCK_KEYBOARD` / `CONTROL_BLOCK_MOUSE` /
  `CONTROL_BLOCK_GAMEPAD` keep a device from the game: its window messages,
  raw input, DirectInput, XInput and the key states Windows tells. That lasts
  only while the app calls `beat`, so a crashed app never leaves a game
  without input. `CONTROL_POINTER` shows the desktop's own pointer as long.
- **Keys** (`WATCH`, `PRESSES`, `TYPED`): the DLL counts how often one key went
  down in the game, which needs no hotkey of the desktop, and keeps the last
  characters typed while the keyboard is blocked.

Conventions: matrices are row-major and multiply column vectors; clip space is
Direct3D's (`0 ≤ z ≤ w`); screen space is pixels from the window's top left.
`Camera` takes an explicit forward vector, so left- and right-handed games
both work (`from_fromsoft`, `from_rotation_rh`).

## Testing

```sh
mise run test:overlay
```

Or run `cargo test --locked -p veyveytool-overlay` directly.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
