# Credits

Code ported or adapted (GPL-3.0 unless noted):

| Project | Used for |
|---|---|
| [gubtool](https://github.com/scolopendraa/gubtool) (GPL-3.0) | Reference for game crates, practice commands and travel catalogs; DS2/ER enemy names |
| [TarnishedTool](https://github.com/borgCode/TarnishedTool) (MIT, Shilkey/borgCode) | Elden Ring practice controls, signatures, offsets, hooks, how bosses get into their phases (`crates/games/er`) |
| [SilkySouls](https://github.com/borgCode/SilkySouls) (MIT, Shilkey/borgCode) | DSR practice tools, act repetition hooks, 23 global hotkey actions (`crates/games/ds1`) |
| [SilkySouls2](https://github.com/borgCode/SilkySouls2) (MIT, borgCode) | DS2 addresses per version, player, target and enemy switches (`crates/games/ds2`) |
| [SilkySouls3](https://github.com/borgCode/SilkySouls3) (MIT, borgCode) | DS3 addresses per version, player, target and enemy switches, the forms of the Soul of Cinder and finding a character by its ID (`crates/games/ds3`) |
| FunnyFxrFix by [Recycle](https://www.youtube.com/@1recyclebin1) (free to use) | Why big effects cost frames in Elden Ring, and the fix (`crates/games/er/src/effects.rs`) |
| [AutoHitCounter](https://github.com/borgCode/AutoHitCounter) (MIT, Shilkey/borgCode) | Counting hits in DSR, DS2, DS3 and Elden Ring: hooks and where they go (`hits` in `crates/games/{ds1,ds2,ds3,er}`); the switches No Baby Jumps, No Double Click, Stutter Fix in Dark Souls III and No Achievements; the overlay's look (`crates/stream/web/list.html`) |
| [HitCounterManager](https://github.com/topeterk/HitCounterManager) (MIT, Peter Kirmeier) | The looks of its pink and classic designs (`crates/stream/web/list.html`), what its pages ask for (`crates/stream/src/feed/hcm.rs`) |
| [peepoRun](https://github.com/cometpuppy/peeporun) (MIT, Comet) | The look of its overlay (`crates/stream/web/list.html`) |
| [DSR-Gadget](https://github.com/JKAnderson/DSR-Gadget) | DSR memory layout references (`crates/games/ds1`) |
| [fromsoftware-rs](https://github.com/vswarte/fromsoftware-rs) (non-AI variants of MIT and Apache-2.0; no code copied) | Game class layout references |
| [Nuxe](https://github.com/JKAnderson/Nuxe) | `crates/unpacker` Rust port |
| [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) | BND/DCX, FLVER2, TPF, PARAM, MATBIN layouts and regulation keys |
| [SoulsAssetPipeline](https://github.com/Meowmaritus/SoulsAssetPipeline) | Havok (`crates/havok`), morpheme (`crates/morpheme`), ESD (`crates/esd`) |
| [@cccode/fxr](https://github.com/EvenTorset/fxr) (Unlicense, EvenTorset) | FXR layout, action schema, property semantics (`crates/fxr`) |
| [DSAnimStudio](https://github.com/Meowmaritus/DSAnimStudio) | TAE event meanings, skinning, dummy polys, hitbox pipeline, param offsets |
| [SoulSplitter](https://github.com/FrankvdStam/SoulSplitter) | DSR boss death flags (cross-checked) |
| [rav1d](https://github.com/memorysafety/rav1d) / [dav1d](https://code.videolan.org/videolan/dav1d) (BSD-2-Clause) | Single-threaded 8-bit AV1 decoder (`crates/av1`) |

References, libraries, and data:

| Project | Used for |
|---|---|
| [BinderKeys](https://github.com/JKAnderson/BinderKeys) (Apache-2.0) | Archive keys and filename dictionaries |
| [DSLuaDecompiler](https://github.com/ElaDiDu/DSLuaDecompiler) (MIT) | Lua 5.0 decompiler reference (no code copied) |
| [bawa](https://github.com/sarowish/bawa) (MIT) | `bawa-core` save library and keybindings |
| [SoulsSpeedruns Save Organizer](https://github.com/Kahmul/SoulsSpeedruns-Save-Organizer), [Sekiro Save Organizer](https://github.com/Asiern/Sekiro-Save-Organizer) | Save/settings locations for importing (no code copied) |
| [DSSkinColorRandomizer](https://github.com/goofball564/DSSkinColorRandomizer) | The idea, and where Dark Souls Remastered keeps the skin color (no code or data copied) |
| [LiveSplit](https://github.com/LiveSplit/LiveSplit), [HitCounterManager](https://github.com/topeterk/HitCounterManager), [AutoHitCounter](https://github.com/borgCode/AutoHitCounter), [peepoRun](https://github.com/cometpuppy/peeporun) | File formats for importing (no code copied) |
| [TarnishedTool](https://github.com/borgCode/TarnishedTool), [SilkySouls](https://github.com/borgCode/SilkySouls), [SilkySouls2](https://github.com/borgCode/SilkySouls2), [SilkySouls3](https://github.com/borgCode/SilkySouls3), [EldenRingTool](https://github.com/kh0nsu/EldenRingTool), [DS3Tool](https://github.com/LankSSBM/DS3Tool), johndisandonato's practice tools for [Elden Ring](https://github.com/veeenu/eldenring-practice-tool) and [Dark Souls III](https://github.com/veeenu/darksoulsiii-practice-tool), [DS2S META](https://github.com/pseudostripy/DS2S-META), [DSR-Gadget](https://github.com/JKAnderson/DSR-Gadget) | Where their settings are and what their hotkeys are called, for importing (`crates/practice-tools`, no code copied) |
| [nucleo](https://github.com/helix-editor/nucleo) (MPL-2.0) | Fuzzy matching (`crates/fuzzy`) |
| [Lua](https://www.lua.org) and [mlua](https://github.com/mlua-rs/mlua) (MIT) | Settings and keys in Lua (`crates/lua`) |
| [Catppuccin](https://github.com/catppuccin/catppuccin), [Gruvbox](https://github.com/morhetz/gruvbox), [Nord](https://github.com/nordtheme/nord), [Tokyo Night](https://github.com/folke/tokyonight.nvim), [Rosé Pine](https://github.com/rose-pine/rose-pine-theme), [Dracula](https://github.com/dracula/dracula-theme) | Colors of the themes with their names (`crates/theme`) |
| [reflink-copy](https://github.com/cargo-bins/reflink-copy) (MIT/Apache-2.0) | Copies that share their data on Btrfs, XFS and ReFS (`crates/clone`) |
| [Smithbox](https://github.com/vawser/Smithbox) (GPL-3.0) | Character and map names (`crates/names`) |
| [ESDLang](https://github.com/thefifthmatt/ESDLang) | ESD bytecode opcode reference (`crates/esd`) |
| [ooz](https://github.com/powzix/ooz) (GPL-3.0), [oozextract](https://github.com/lvlvllvlvllvlvl/oozextract) (MIT) | How Oodle Kraken and LZB16 data is packed (`crates/kraken`) |
| [hudhook](https://github.com/veeenu/hudhook), [Dear ImGui](https://github.com/ocornut/imgui) / [imgui-rs](https://github.com/imgui-rs/imgui-rs) (MIT) | In-game DX11/DX12 overlay (`crates/overlay-dll`) |
| [texture2ddecoder](https://crates.io/crates/texture2ddecoder), [ruzstd](https://crates.io/crates/ruzstd), [zlib-rs](https://crates.io/crates/zlib-rs), [allocator-api2](https://crates.io/crates/allocator-api2), [hashbrown](https://crates.io/crates/hashbrown), [memchr](https://crates.io/crates/memchr), [rayon](https://crates.io/crates/rayon), [glam](https://crates.io/crates/glam) | Format decoding, compression, arena allocator, SIMD, and parallelism (MIT/Apache-2.0) |

## Licenses of bundled code and data

`veyveytool licenses` prints the licenses of all crates in a published binary. Bundled code and data retain theirs:
- [SilkySouls](https://github.com/borgCode/SilkySouls) (MIT): [`crates/games/ds1/src/resources/LICENSE.SilkySouls`](crates/games/ds1/src/resources/LICENSE.SilkySouls)
- [TarnishedTool](https://github.com/borgCode/TarnishedTool) (MIT): [`crates/games/er/src/resources/LICENSE.TarnishedTool`](crates/games/er/src/resources/LICENSE.TarnishedTool)
- [AutoHitCounter](https://github.com/borgCode/AutoHitCounter) (MIT): `LICENSE.AutoHitCounter` in `crates/games/{ds1,ds2,ds3,er}/src/resources`
- [BinderKeys](https://github.com/JKAnderson/BinderKeys) (Apache-2.0): [`crates/unpacker/data/binder-keys/LICENSE`](crates/unpacker/data/binder-keys/LICENSE)
- [rav1d](https://github.com/memorysafety/rav1d) / [dav1d](https://code.videolan.org/videolan/dav1d) (BSD-2-Clause): [`crates/av1/LICENSE.rav1d`](crates/av1/LICENSE.rav1d)
- [Material Symbols](https://fonts.google.com/icons) icons (Apache-2.0): [`assets/icons/LICENSE`](assets/icons/LICENSE)
- [HitCounterManager](https://github.com/topeterk/HitCounterManager) and [peepoRun](https://github.com/cometpuppy/peeporun) (MIT), like AutoHitCounter: `LICENSE.*` in [`crates/stream/web`](crates/stream/web)
- [Inter](https://github.com/rsms/inter) font, the letters the in-game overlay needs (OFL-1.1): [`crates/overlay-dll/fonts/LICENSE.Inter`](crates/overlay-dll/fonts/LICENSE.Inter)
- [Fontdiner Swanky](https://fonts.google.com/specimen/Fontdiner+Swanky) font (Apache-2.0): [`crates/stream/web/fonts/LICENSE.FontdinerSwanky`](crates/stream/web/fonts/LICENSE.FontdinerSwanky)
- [Smithbox](https://github.com/vawser/Smithbox) name aliases (GPL-3.0): [`crates/names/data/SOURCE`](crates/names/data/SOURCE)
- Enemy name tables in `crates/inspector/data/` (DS1–DS3, ER) and original map pin icons in `assets/map-icons/` are GPL-3.0.
- The 2D maps in [`data/maps/tables`](data/maps/README.md) are made by `mise run maps:build` from installed games and the travel catalogs.
