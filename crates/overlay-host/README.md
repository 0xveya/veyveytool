# veyveytool-overlay-host

Loads the overlay DLL into the game gubtool is attached to and connects to its
buffer (Linux/Proton and Windows).

- `connect(game)`: writes the DLL to `<cache>/veyveytool/overlay/` under a
  content-hashed name (a new build never collides with a copy still loaded in
  a running game), asks older overlay builds in the game to unload, loads the
  DLL, waits for its header and returns an `Overlay<GameMemory>`.
- Loading goes through gubtool's worker DLL: its `LoadLibrary` request with the
  path written into the game's gubtool code cave (`Z:\…` under Wine). The
  per-game cave addresses mirror gubtool's `offsets/code_cave.rs`; DSR's cave
  is found through its bootstrap marker. The worker must already be running
  (DSR wakes it with an event-flag read; other games need one practice
  command first) until gubtool exposes a `load_dll` call.
- Handshake: module base of the DLL in the game (`/proc/<pid>/maps` — Wine
  maps each PE header page from its file — or a Toolhelp snapshot on Windows)
  plus the RVA of the `VEYVEYTOOL_OVERLAY` export read from the same file.
- `GameMemory` implements `RemoteMemory` with gubtool's `sys::read` /
  `sys::write_bytes`.
- `bundle-dll` feature: `build.rs` builds `veyveytool-overlay-dll` for
  64-bit Windows in a nested cargo (`<target>/overlay-dll`) and embeds it;
  `VEYVEYTOOL_OVERLAY_DLL=<path>` embeds (build time) or loads (runtime) a
  prebuilt DLL instead. Failures only warn, and the app reports at runtime that
  the overlay is missing.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Game access
through [gubtool-fork](https://github.com/0xveya/gubtool-fork).
