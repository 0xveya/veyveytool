# Building

You need [mise](https://mise.jdx.dev/) and a C/C++ toolchain. On Linux, `mingw-w64` with POSIX threads builds the Windows overlay DLL.

```sh
mise run run -- open --game elden-ring --feature travel
```

`--mock` (or `VEYVEYTOOL_MOCK=1`) shows the app as if a game were running. `mise run install:desktop` adds the menu entry and icon on Linux.

## Features

| Feature | Default | Distributable | What it adds |
|---|---|---|---|
| `inspector` | ✓ | ✓ | Bosses & AI, `veyveytool inspect`, `veyveytool notes` |
| `unpacker` | ✓ | ✓ | `veyveytool unpack` and direct archive reads for DS2/DS3/ER |
| `viewer3d` | ✓ | ✓ | 3D model and map views, textures, animations, hitboxes, FXR effects |
| `oodle` | ✓ | ✓ | Pure-Rust Oodle Kraken and Zstandard decompression |
| `overlay` | ✓ | ✓ | Builds and embeds `veyveytool-overlay-dll` for in-game drawing |
| `bundled-keys` | ✓ | ✓ | BinderKeys archive keys and dictionaries (~1 MB) |

Published binaries are built with `mise run build:release` (`--no-default-features --features distributable`). `gh attestation verify <file> -R 0xveya/veyveytool` shows which commit and workflow run made a download. Check all feature combinations with `mise run check:features`.

## Crates

The app is in `src/`, and everything it is built from is in [`crates/`](crates/). Each crate has its own README.
