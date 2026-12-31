# veyveytool-mods

Built-in mod discovery, validation, and runtime loading for FromSoftware games
launched through `veyveytool`.

## Design decision: own small Rust mod host vs `me3`

We measured two approaches before implementing:

1. **`me3` (v0.14.0, Apache-2.0, Rust)**:
   - As a Cargo dependency: `me3-mod-host` relies on nightly-only unstable Rust
     features (`#![feature(fn_traits, tuple_trait, unboxed_closures)]`) and
     unpublished git dependencies, so it cannot be compiled on stable Rust
     (`1.101.0`) in `--locked` release builds.
   - As a bundled binary: the portable Windows archive is ~7.6 MB compressed
     (~17.9 MB unpacked) and would require either committing third-party
     binaries into git or downloading executables at runtime.
2. **Own small stable-Rust mod host DLL + suspended-launch bootstrapper**
   (`crates/mod-host-dll` + `crates/mod-bootstrap`, built for
   `x86_64-pc-windows-gnu` / `x86_64-pc-windows-msvc` and embedded via
   `include_bytes!`, matching `crates/overlay-host`):
   - Compiles from source on stable Rust with zero runtime downloads and zero
     third-party binaries in the repository, staying small (about 2 MB).
   - Survives game updates using the same version-independent Dantelion2
     `DLDeviceManager` + `DlDevice` vtable + `kernelbase` `CreateFileW`
     redirection techniques (credit to [ModEngine 2](https://github.com/soulsmods/ModEngine2)
     (MIT) and [me3](https://github.com/garyttierney/me3) (Apache-2.0)).
   - Modifies zero bytes of the game's `.text` or `.rdata` sections (swaps
     heap object vtables and hooks `kernelbase.dll` file APIs only), avoiding
     Arxan code-integrity crashes and working beside `veyveytool`'s own
     auto-attach, logo-skip, and overlay DLL.
   - Never copies anything into the game folder, and never starts managed mods with
     Easy Anti-Cheat.

## Per-game support

| Game | Files | DLLs | How |
| --- | --- | --- | --- |
| Elden Ring | yes | yes | device manager + file functions; tested live |
| Dark Souls III | yes | yes | device manager + file functions; tested live |
| Dark Souls Remastered | yes | yes | file functions, its files lie unpacked in its folder; tested live |
| Dark Souls II: Scholar | no | yes | tested live; its files are read in another way |
| Sekiro, Armored Core VI, Nightreign | yes | yes | like Elden Ring; not tested |
| Dark Souls II (32-bit), Prepare to Die Edition | no | no | the host is 64-bit |

- **Offline**: Elden Ring, Nightreign and Armored Core VI stay offline without Easy
  Anti-Cheat. The Dark Souls games have no such thing and could go online, so a start
  with mods warns unless Steam is in offline mode.
- **Sounds**: Elden Ring, Nightreign and Armored Core VI read their `sd` folder
  through Wwise's own file functions, which aren't redirected. A set with one says
  so.
- **Save file**: `*.sl2` in the game's save folder is redirected to `vt-<name>.sl2`
  next to it, which starts as a copy of the normal one. A mod's own files are never
  opened for writing.
- **Big `regulation.bin`**: Elden Ring copies it into the save file, where a bigger one
  than its own has no room, and then can't save. The host makes the game forget that
  copy once the params are read, like me3 does.
- **Names of the game's folder**: Proton gives the game its folder as `S:\...` and
  everyone else as `Z:\...`; the host knows both.
- **Standalone launchers** (Seamless Co-op's `ersc_launcher.exe` and the like) are
  recognized and started as the player would, without attaching.
- **If the host can't start** (an unknown system DLL, for example), the game is
  closed before it runs instead of starting without its mods. What the host says is
  in `mod-host-<game>.log` in the cache folder.
