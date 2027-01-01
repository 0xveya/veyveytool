# veyveytool-overlay-dll

The DLL veyveytool loads into a game to draw in it. It hooks the swap
chain's `Present` with [hudhook](https://github.com/veeenu/hudhook) — picking
DX11 or DX12 from the game executable's PE imports first (because Proton loads
`d3d12.dll` into DX11 games too), falling back to loaded modules — and every
frame redraws the newest valid frame from its exported buffer
(`VEYVEYTOOL_OVERLAY`, see [`veyveytool-overlay`](../overlay/README.md)) on
Dear ImGui's background draw list. Text is in the app's font, Inter
(`fonts/Inter-Medium.ttf`, only the letters it needs), drawn anew for every size
it's shown in (`fonts`), so it stays sharp at any resolution.

- Passive: no ImGui windows, no `.ini` file, and the cursor is the game's
  unless the app asks for it.
  Input reaches the game untouched unless the app sets a block flag. Then the
  game's window messages, DirectInput, XInput and key states say that nothing is
  pressed (`block`), and a low-level hook sees the mouse move (`mouse`).
- Defensive: frames are fully validated before drawing; game memory for the
  remote camera is read with `ReadProcessMemory` on its own process, so a bad
  pointer draws nothing instead of crashing; the render callback is wrapped in
  `catch_unwind`.
- Writes an input sample each present (keys, mouse, XInput pad, foreground).
- `CONTROL_POINTER` shows the desktop's own pointer over the game and lets it go
  anywhere (`pointer`). What the game wants with it in the meantime happens once
  it has it back.
- Counts presses of one key the app chose, and passes on what's typed while the
  keyboard is blocked, in the player's own layout (`typing`).
- `CONTROL_EJECT` unhooks and unloads it at the next present.

## Building

Windows-only; on other hosts the crate compiles to an empty library so
`cargo build --workspace` keeps working. The app embeds it through
`veyveytool-overlay-host`'s `bundle-dll` feature (default `overlay` feature of
the app), or build it alone:

```sh
mise run build:overlay-dll    # → target/overlay-dll/x86_64-pc-windows-gnu/release/veyveytool_overlay_dll.dll
```

From Linux this needs `rustup target add x86_64-pc-windows-gnu` and mingw-w64.
The GNU build links libstdc++/winpthread statically, so the DLL only depends
on system DLLs (and `d3dcompiler_47.dll`, present on Windows 10+ and in
Proton). On a Windows MSVC toolchain it builds for the host target.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Hooks and
renderers by [hudhook](https://github.com/veeenu/hudhook) (MIT), drawing by
[Dear ImGui](https://github.com/ocornut/imgui) through
[imgui-rs](https://github.com/imgui-rs/imgui-rs); the approach follows
veeenu's open-source FromSoftware practice tools.
