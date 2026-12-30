# veyveytool-overlay-host

Loads the overlay DLL into the attached game and connects to its
buffer (Linux/Proton and Windows). Depended on by `veyveytool-core` (behind the
`overlay` / `overlay-bundle` features) and depends on
[`veyveytool-overlay`](../overlay/README.md) (re-exported as `overlay`).

- `connect(game)`: writes the DLL to `<cache>/veyveytool/overlay/` under a
  content-hashed name (a new build never collides with a copy still loaded in
  a running game), asks older overlay builds in the game to unload, loads the
  DLL, waits for its header and returns an `Overlay<GameMemory>`.
- Each game loads the overlay directly through its practice module. Bloodborne has no overlay.
- Handshake: module base of the DLL in the game (`/proc/<pid>/maps` — Wine
  maps each PE header page from its file — or a Toolhelp snapshot on Windows)
  plus the RVA of the `VEYVEYTOOL_OVERLAY` export read from the same file.
- `GameMemory` implements `RemoteMemory` with the memory crate’s `sys::read_bytes` /
  `sys::write_bytes`.
- `bundle-dll` feature: `build.rs` builds `veyveytool-overlay-dll` for
  64-bit Windows in a nested cargo (`<target>/overlay-dll`) and embeds it;
  `VEYVEYTOOL_OVERLAY_DLL=<path>` embeds (build time) or loads (runtime) a
  prebuilt DLL instead. Failures only warn, and the app reports at runtime that
  the overlay is missing. Release builds require the DLL. The finished one is
  checked in the build and with `veyveytool agent overlay bundled`: older
  MinGW linkers, like Ubuntu 22.04's, relocate thread-local offsets, and such a
  DLL crashes while a game loads it. The build takes those relocations out.
- `veyveytool agent overlay er check` (or `ds1`, `ds2`, `ds3`) loads the
  overlay into the running game. It prints the graphics API, the picture's
  size, the frames seen and whether the game is in front, or what is wrong.

## Testing

```sh
mise run test:overlay
```

Or `cargo test --locked -p veyveytool-overlay-host` (unit tests for PE export
parsing, module-list parsing and path conversion).

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Game access
through the [local game crates](../games).
