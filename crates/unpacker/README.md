# veyveytool-unpacker

A cross-platform Rust port of [Nuxe](https://github.com/JKAnderson/Nuxe) for reading FromSoftware BHD5/BDT archives (DS1 PTDE, DS2/SotFS, DS3, Sekiro, Elden Ring) directly without unpacking the game.

## Architecture & performance

- **RSA header decryption (`crypto`):** zero-allocation stack fixed-width CIOS Montgomery modular exponentiation (`u64 × u64 -> u128`, specialized 1024-bit and 2048-bit paths, symmetric Montgomery squaring, 5-bit sliding window, runtime-dispatched x86_64 `AVX-512 IFMA` 8-way radix-52 and `BMI2`/`ADX`, parallelized across blocks with `rayon`). Decrypted BHD5 headers are atomically cached under the user cache directory keyed by canonical path, size, mtime, and key fingerprint (`VEYVEYTOOL_NO_BHD_CACHE=1` disables caching).
- **AES-128 payload decryption:** 8-way pipelined AES-NI / ARMv8 `decrypt_blocks` with single key expansion per entry.
- **Lock-free archive reads:** `Archive` keeps an open BDT handle and reads via positional `pread` (`read_exact_at` / `seek_read`), avoiding per-file `open`/`fstat`/`close` syscalls across worker threads.
- **BHD5 & dictionaries:** zero-allocation `bhd5::hash`, single-pass `normalize`, inline `SmallVec<[(i64, i64); 2]>` AES ranges, `zlib-rs` dictionary decompression into scratch streaming arenas, `FxHashMap` hash index, and zero-allocation UTF-8 `glob_match`.
- **Safe selective extraction (`unpack`, feature `cli`):** parallel workers with reusable read/decompress buffers, symlink-escape rejection, atomic temp-file writes, and `Ctrl+C` cancellation (`veyveytool unpack inspect|list|extract|unpack`).

Build the standalone CLI with `mise run build:unpack` or
`cargo build -p veyveytool-unpacker --bin veyveytool-unpack`.
Run `veyveytool-unpack unpack <game-dir> -o <output-dir>`.

`veyveytool-unpack status <game-dir> -o <output-dir> --json` compares raw files by size and content. `diff` is an alias. `update` replaces different files (including modified originals) and restores missing ones. Both accept `--filter`, `--archive`, `--indexed` and `-j`. Extras are never removed. Unknown names use `_unknown/<archive>/<hash>.bin`. Stop with Ctrl+C and run `update` again to continue.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [Nuxe](https://github.com/JKAnderson/Nuxe) (GPL-3.0) — original C# archive reader and unpacker ported to Rust.
- [BinderKeys](https://github.com/JKAnderson/BinderKeys) (Apache-2.0, bundled under `data/binder-keys` with feature `bundled-keys`) — RSA keys and filename dictionaries, originally from UXM.
- [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) (GPL-3.0) — BHD5 format details and Elden Ring AES range quirks.
