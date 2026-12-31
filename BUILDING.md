# Building

You need [mise](https://mise.jdx.dev/) and a C/C++ toolchain. On Linux, `mingw-w64` with POSIX threads builds the Windows overlay DLL.

```sh
mise run run -- open --game elden-ring --feature travel
```

## Your settings, without risk

```sh
mise run dev
```

The first start copies your settings, notes, runs and saves to `.dev/` in this checkout; from then on only the copy is used. Edit what's in it as you like: `.dev/config/veyveytool` has the settings, `.dev/data/veyveytool` the databases. Each worktree has its own, and git ignores them. Saves of more than 500 MB are only copied where copies take no space, such as on btrfs.

| | |
|---|---|
| `mise run dev --mock` | without a game |
| `mise run dev --fresh` | throws the copy away and copies yours again |
| `mise run dev --fresh --empty` | starts like a new installation |
| `mise run dev --home FOLDER` | keeps the copy somewhere else |
| `mise run dev saves list` | any other command, on the copy |

It's `veyveytool dev` with the same options, which an installed veyveytool has too. Outside a checkout its copy is `veyveytool-dev` beside your data (`~/.local/share` on Linux).

The games stay the real ones: loading a save puts it into the game, as always. Hotkeys of your desktop are left alone. Don't attach your own veyveytool and this one to the same game.

## Running

`--mock` (or `VEYVEYTOOL_MOCK=1`) shows the app as if a game were running. `mise run install:desktop` adds the menu entry and icon on Linux.

## Nix

On x86_64 Linux, `nix develop` opens a shell with everything the tasks here need, including the Rust version from `mise.toml`. With [direnv](https://direnv.net/), run `direnv allow` once and it opens by itself. In the shell, `veyveytool` runs this checkout, so `veyveytool dev` works there without installing anything.

Every task here is also an app, without opening the shell first:

```sh
nix run .#dev -- --mock
nix run .#test
nix run '.#build:release'
```

If the shell doesn't open after the Rust version in `mise.toml` changed, run `nix flake update rust-overlay`. A new Rust release can take up to a day to appear there.

## Features

| Feature | Default | Distributable | What it adds |
|---|---|---|---|
| `inspector` | ✓ | ✓ | Bosses & AI, `veyveytool inspect`, `veyveytool notes` |
| `unpacker` | ✓ | ✓ | `veyveytool unpack` and direct archive reads for DS2/DS3/ER |
| `viewer3d` | ✓ | ✓ | 3D model and map views, textures, animations, hitboxes, FXR effects |
| `oodle` | ✓ | ✓ | Pure-Rust Oodle Kraken and Zstandard decompression |
| `overlay` | ✓ | ✓ | Builds and embeds `veyveytool-overlay-dll` for in-game drawing |
| `bundled-keys` | ✓ | ✓ | BinderKeys archive keys and dictionaries (~1 MB) |
| `emotes` | ✓ | ✓ | 7TV emotes and AVIF files as icons |
| `lua` | ✓ | ✓ | Settings, keys and more in `init.lua`, and your own keys for notes in `notes.lua`; builds Lua 5.4, so it needs a C compiler |

Published binaries are built with `mise run build:release` (`--no-default-features --features distributable`). `gh attestation verify <file> -R 0xveya/veyveytool` shows which commit and workflow run made a download. Check all feature combinations with `mise run check:features`.

## Crates

The app is in `src/`, and everything it is built from is in [`crates/`](crates/). Each crate has its own README.
