# veyveytool

A GPUI desktop workspace for offline Souls practice, save management, map exploration, and boss AI inspection. Game logic, parsers, and UI-independent APIs live in reusable workspace crates under [`crates/`](crates/).

> **AI-written codebase:** veyveytool was written with AI agents directed by the author. See **[Methodology](#methodology)** and **[Credits](#credits)** for how it is built, verified, and attributed.

## Supported games

| Game | Practice & travel | Saves | 3D map | Bosses & AI | Free camera |
|---|---|---|---|---|---|
| Dark Souls Remastered | ✓ | ✓ | ✓ | ✓ | ✓ |
| Dark Souls II: SotFS | ✓ | ✓ | ✓ | ✓ | ✓ |
| Dark Souls III | ✓ | ✓ | ✓ | ✓ | ✓ |
| Elden Ring | ✓ | ✓ | ✓ | ✓ | ✓ |
| Bloodborne (shadPS4) | partial | — | — | — | — |

Keep games **offline** while attached. veyveytool ships no game files and reads installed copies on disk.

## Quick start

Setup installs veyveytool for your user, with its icon and an entry in your menu, and offers to bring your saves over from other save organizers. Run it again to update or uninstall.

### Windows

**[⬇ Download setup for Windows](https://github.com/0xveya/veyveytool/releases/latest/download/veyveytool-setup-windows-x86_64.exe)** and open it. It isn't signed, so Windows may ask first: **More info → Run anyway**. Or in PowerShell:

```powershell
curl.exe -fLO https://github.com/0xveya/veyveytool/releases/latest/download/veyveytool-setup-windows-x86_64.exe; .\veyveytool-setup-windows-x86_64.exe
```

### Linux

**[⬇ Download setup for Linux](https://github.com/0xveya/veyveytool/releases/latest/download/veyveytool-setup-linux-x86_64)**, or:

```sh
curl -fLO https://github.com/0xveya/veyveytool/releases/latest/download/veyveytool-setup-linux-x86_64 && chmod +x veyveytool-setup-linux-x86_64 && ./veyveytool-setup-linux-x86_64
```

### Arch Linux

```sh
mkdir -p veyveytool && cd veyveytool && curl -fLO https://github.com/0xveya/veyveytool/releases/latest/download/PKGBUILD && makepkg -si
```

[All releases](https://github.com/0xveya/veyveytool/releases) also have the app as one file that runs without installing. Installed copies update in **Settings → Updates**, except packages, which pacman updates.

### From source

Requires [mise](https://mise.jdx.dev/) and a C/C++ toolchain (`mingw-w64` POSIX threads on Linux to bundle the Windows overlay DLL).

```sh
mise run run -- open --game elden-ring --feature travel
```

Add `--mock` (or `VEYVEYTOOL_MOCK=1`) to explore the attached UI without a running game. Run `mise run install:desktop` on Linux to install the desktop entry and icon.

## Essential shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+K` | Command palette (`>` commands, `@` games, `#` library, Settings sections) |
| `Ctrl+P` | Switch workspace (or pick a map in the 3D map view) |
| `/` or `Ctrl+F` | Focus the current page's search |
| `Ctrl+1`–`9` | Open pinned sidebar items |
| `Alt+Shift+1`–`0`, `C` | Switch Practice tabs (`C` for Camera) |
| `Ctrl+B` / `Ctrl+Space` | Collapse sidebar / maximize focused pane |
| `Ctrl+Shift+O` | Pop out or dock the focused pane (or drag its header out) |
| `Ctrl+O` / `Ctrl+I` | Jump back / forward in navigation history |
| `Ctrl+` `+` / `-` / `0` | Larger, smaller or normal size |
| `Ctrl+,` | Open Settings (`Esc` returns) |

## What's included

- **Practice** ([`crates/games`](crates/games/README.md)): live player stats, no-death/noclip/speed toggles, target HP/poise/act repetition, boss and bonfire/grace warps, item/weapon/Ash of War spawning, startup spawns, Elden Ring loadouts and grace presets (TarnishedTool JSON compatible), event log history, and DSR skin color tools.
- **Saves** ([`crates/saves`](crates/saves/README.md), [`crates/runs`](crates/runs/README.md)): save organizer built on [bawa](https://github.com/sarowish/bawa)'s core library, sharing its folder, locks, and keys. Supports auto-detected game metadata on import, tags, Markdown notes, filters (`boss:sif -#wip level:<40`), hitless run splits (LiveSplit `.lss`, HitCounterManager `.xml`), and one-click import from SoulsSpeedruns / SpeedSouls and Sekiro Save Organizers.
- **Map (2D & 3D)** ([`crates/inspector`](crates/inspector/README.md), [`crates/gpu`](crates/gpu/README.md)): interactive game maps with live progress tracking, run-scoped marks/notes, and a 3D map viewer that loads native level geometry, enemy spawns, and MSB trigger volumes straight from installed games.
- **Bosses & AI** ([`crates/inspector`](crates/inspector/README.md), [`crates/fight`](crates/fight/README.md), [`crates/luadec`](crates/luadec/README.md), [`crates/esd`](crates/esd/README.md)): reads installed games without unpacking. Shows position-aware act odds, full behavior trees with attack thumbnails, decompiled Lua 5.0 / Dark Souls II ESD flowcharts, a 3D animated model viewer with hitboxes, bullets, and Elden Ring FXR effects, frame-by-frame TAE timelines, and Markdown strategy notes with shareable media bundles.
- **Camera & in-game overlay** ([`crates/camera`](crates/camera/README.md), [`crates/overlay-dll`](crates/overlay-dll/README.md)): free camera, freeze/step, HUD/stealth/model toggles, player-to-camera and noclip, saved spots, spline keyframe paths (`vvcam1:…` share codes), and a Windows DX11/DX12 overlay DLL for in-world markers and input blocking.
- **Workspaces & layouts** ([`crates/workspaces`](crates/workspaces/README.md)): tiled or free-form whiteboard canvas workspaces mixing panes from any game alongside Markdown notes (`[[Name]]` links), shareable as compact `vey1:` codes. Stored in `data.sqlite` (`~/.local/share/veyveytool` on Linux, `%APPDATA%\veyveytool` on Windows).
- **Global & controller hotkeys** ([`crates/hotkeys`](crates/hotkeys/README.md), [`crates/controller`](crates/controller/README.md)): desktop-native shortcuts on niri, Hyprland, GNOME, KDE Plasma, and Windows (low-level hook over fullscreen games), plus controller chords and sequences.
- **CLI, unpacker & scripting** ([`crates/core`](crates/core/README.md), [`crates/unpacker`](crates/unpacker/README.md)):
  - `veyveytool command run --game dsr,er no-death toggle` — one-shot control from hotkeys or scripts.
  - `veyveytool agent status|state|warp|flag|item|key|pad|camera|overlay` — JSON-per-step automation for scripts and agents.
  - `veyveytool inspect <game> [boss] [--tree|--source|--animation|--render|--gif|--check]` — headless boss inspection and rendering.
  - `veyveytool unpack inspect|list|extract|unpack <game dir>` — cross-platform BHD5/BDT archive unpacker (port of Nuxe).
  - `veyveytool saves list|import|load|organizers|migrate` — terminal save management.
- **Updates** ([`crates/update`](crates/update/README.md)): self-updates from GitHub Releases (default for downloaded binaries, verified against `SHA256SUMS`), a git checkout (default for source builds), or a local binary/URL, with backup rollback (`veyveytool.old`).

Full release history is in [`CHANGELOG.md`](CHANGELOG.md).

## Build features

| Feature | Default | Distributable | What it adds |
|---|---|---|---|
| `inspector` | ✓ | ✓ | Bosses & AI, `veyveytool inspect`, `veyveytool notes` |
| `unpacker` | ✓ | ✓ | `veyveytool unpack` and direct archive reads for DS2/DS3/ER |
| `viewer3d` | ✓ | ✓ | 3D model and map views, textures, animations, hitboxes, FXR effects |
| `oodle` | ✓ | ✓ | Pure-Rust Oodle Kraken and Zstandard decompression |
| `overlay` | ✓ | ✓ | Builds and embeds `veyveytool-overlay-dll` for in-game drawing |
| `bundled-keys` | ✓ | ✓ | BinderKeys archive keys and dictionaries (~1 MB) |

Published binaries are built with `mise run build:release` (`--no-default-features --features distributable`). `gh attestation verify <file> -R 0xveya/veyveytool` shows which commit and workflow run made a download. Check all feature combinations with `mise run check:features`.

## Workspace crates

- **App & core:** [`core`](crates/core/), [`workspaces`](crates/workspaces/), [`storage`](crates/storage/), [`fuzzy`](crates/fuzzy/), [`share-code`](crates/share-code/), [`notices`](crates/notices/), [`ipc`](crates/ipc/), [`update`](crates/update/), [`installer`](crates/installer/)
- **Live games & input:** [`games`](crates/games/) ([`ds1`](crates/games/ds1/), [`ds2`](crates/games/ds2/), [`ds3`](crates/games/ds3/), [`er`](crates/games/er/), [`bb`](crates/games/bb/), [`game`](crates/games/game/), [`memory`](crates/games/memory/), [`macros`](crates/games/macros/)), [`camera`](crates/camera/), [`hotkeys`](crates/hotkeys/), [`controller`](crates/controller/), [`overlay`](crates/overlay/), [`overlay-dll`](crates/overlay-dll/), [`overlay-host`](crates/overlay-host/)
- **Saves & runs:** [`saves`](crates/saves/), [`runs`](crates/runs/)
- **Inspection & formats:** [`inspector`](crates/inspector/), [`formats`](crates/formats/), [`unpacker`](crates/unpacker/), [`luadec`](crates/luadec/), [`esd`](crates/esd/), [`fight`](crates/fight/), [`tae`](crates/tae/), [`params`](crates/params/), [`flver`](crates/flver/), [`havok`](crates/havok/), [`morpheme`](crates/morpheme/), [`textures`](crates/textures/), [`fxr`](crates/fxr/), [`sfx`](crates/sfx/), [`viewport`](crates/viewport/), [`gpu`](crates/gpu/), [`thumbnails`](crates/thumbnails/), [`notes`](crates/notes/), [`labels`](crates/labels/), [`names`](crates/names/), [`map-macros`](crates/map-macros/)
- **Performance:** [`arena`](crates/arena/)

## Methodology

> *Draft written from repository history and [`AGENTS.md`](AGENTS.md) for the author to review and edit.*

veyveytool is developed by steering AI coding agents against explicit architecture, UI, and verification rules documented in [`AGENTS.md`](AGENTS.md):

- **Reference-first porting:** game offsets, hooks, and file-format parsers are grounded in established open-source FromSoftware tools and research listed in [Credits](#credits), rather than guesswork.
- **Crate boundaries and checks:** each subsystem lives in its own library crate so it can be tested independently; CI runs `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings` (enforcing `too_many_lines` ≤ 200 and `undocumented_unsafe_blocks`), workspace tests on Linux and Windows, feature-matrix checks, and the MinGW overlay DLL build.
- **Layered verification:** changes are checked with unit tests, `veyveytool inspect <game> --check` against real installed game archives, screenshots on a headless Wayland desktop (`--mock` with sandboxed config), and live checks against running games via `veyveytool agent`.
- **Attribution:** AI-assisted commits keep the configured author and record agent co-authorship and `AI-Model` trailers.

## License

veyveytool is free software under the GNU General Public License, version 3 or (at your option) any later version; see [`LICENSE`](LICENSE).

`veyveytool licenses` prints the licenses of all crates in a published binary. Bundled code and data retain theirs:
- [SilkySouls](https://github.com/borgCode/SilkySouls) (MIT): [`crates/games/ds1/src/resources/LICENSE.SilkySouls`](crates/games/ds1/src/resources/LICENSE.SilkySouls)
- [TarnishedTool](https://github.com/borgCode/TarnishedTool) (MIT): [`crates/games/er/src/resources/LICENSE.TarnishedTool`](crates/games/er/src/resources/LICENSE.TarnishedTool)
- [BinderKeys](https://github.com/JKAnderson/BinderKeys) (Apache-2.0): [`crates/unpacker/data/binder-keys/LICENSE`](crates/unpacker/data/binder-keys/LICENSE)
- [Material Symbols](https://fonts.google.com/icons) icons (Apache-2.0): [`assets/icons/LICENSE`](assets/icons/LICENSE)
- [Smithbox](https://github.com/vawser/Smithbox) name aliases (GPL-3.0): [`crates/names/data/SOURCE`](crates/names/data/SOURCE)
- Enemy name tables in `crates/inspector/data/` (DS1–DS3, ER) and original map pin icons in `assets/map-icons/` are GPL-3.0.
- The 2D maps in [`data/maps/tables`](data/maps/README.md) are made by `mise run maps:build` from installed games and the travel catalogs.

## Credits

Code ported or adapted (GPL-3.0 unless noted):

| Project | Used for |
|---|---|
| [gubtool](https://github.com/scolopendraa/gubtool) (GPL-3.0) | Reference for game crates, practice commands and travel catalogs; DS2/ER enemy names |
| [TarnishedTool](https://github.com/borgCode/TarnishedTool) (MIT, Shilkey/borgCode) | Elden Ring practice controls, signatures, offsets, hooks (`crates/games/er`) |
| [SilkySouls](https://github.com/borgCode/SilkySouls) (MIT, Shilkey/borgCode) | DSR practice tools, act repetition hooks, 23 global hotkey actions (`crates/games/ds1`) |
| [DSR-Gadget](https://github.com/JKAnderson/DSR-Gadget) | DSR memory layout references (`crates/games/ds1`) |
| [DSSkinColorRandomizer](https://github.com/goofball564/DSSkinColorRandomizer) (no license declared, goofball564) | DSR skin color offset, hue ranges, and AndrovT's affine color model (`crates/games/ds1/src/skin.rs`, `crates/core/src/ds1_skin.rs`) |
| [fromsoftware-rs](https://github.com/vswarte/fromsoftware-rs) (non-AI variants of MIT and Apache-2.0; no code copied) | Game class layout references |
| [Nuxe](https://github.com/JKAnderson/Nuxe) | `crates/unpacker` Rust port |
| [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) | BND/DCX, FLVER2, TPF, PARAM, MATBIN layouts and regulation keys |
| [SoulsAssetPipeline](https://github.com/Meowmaritus/SoulsAssetPipeline) | Havok (`crates/havok`), morpheme (`crates/morpheme`), ESD (`crates/esd`) |
| [@cccode/fxr](https://github.com/EvenTorset/fxr) (Unlicense, EvenTorset) | FXR layout, action schema, property semantics (`crates/fxr`) |
| [DSAnimStudio](https://github.com/Meowmaritus/DSAnimStudio) | TAE event meanings, skinning, dummy polys, hitbox pipeline, param offsets |
| [SoulSplitter](https://github.com/FrankvdStam/SoulSplitter) | DSR boss death flags (cross-checked) |

References, libraries, and data:

| Project | Used for |
|---|---|
| [BinderKeys](https://github.com/JKAnderson/BinderKeys) (Apache-2.0) | Archive keys and filename dictionaries |
| [DSLuaDecompiler](https://github.com/ElaDiDu/DSLuaDecompiler) (MIT) | Lua 5.0 decompiler reference (no code copied) |
| [bawa](https://github.com/sarowish/bawa) (MIT) | `bawa-core` save library and keybindings |
| [SoulsSpeedruns Save Organizer](https://github.com/Kahmul/SoulsSpeedruns-Save-Organizer), [Sekiro Save Organizer](https://github.com/Asiern/Sekiro-Save-Organizer) | Save/settings locations for importing (no code copied) |
| [LiveSplit](https://github.com/LiveSplit/LiveSplit), [HitCounterManager](https://github.com/topeterk/HitCounterManager) | Split file formats for importing (no code copied) |
| [nucleo](https://github.com/helix-editor/nucleo) (MPL-2.0) | Fuzzy matching (`crates/fuzzy`) |
| [Smithbox](https://github.com/vawser/Smithbox) (GPL-3.0) | Character, map, object, part, and event flag names (`crates/names`) |
| [ESDLang](https://github.com/thefifthmatt/ESDLang) | ESD bytecode opcode reference (`crates/esd`) |
| [hudhook](https://github.com/veeenu/hudhook), [Dear ImGui](https://github.com/ocornut/imgui) / [imgui-rs](https://github.com/imgui-rs/imgui-rs) (MIT) | In-game DX11/DX12 overlay (`crates/overlay-dll`) |
| [texture2ddecoder](https://crates.io/crates/texture2ddecoder), [oozextract](https://crates.io/crates/oozextract), [ruzstd](https://crates.io/crates/ruzstd), [zlib-rs](https://crates.io/crates/zlib-rs), [allocator-api2](https://crates.io/crates/allocator-api2), [hashbrown](https://crates.io/crates/hashbrown), [memchr](https://crates.io/crates/memchr), [rayon](https://crates.io/crates/rayon), [glam](https://crates.io/crates/glam) | Format decoding, compression, arena allocator, SIMD, and parallelism (MIT/Apache-2.0) |

FromSoftware owns the games and their data; veyveytool reads installed copies and ships no game files.
