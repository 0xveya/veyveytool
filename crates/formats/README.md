# veyveytool-formats

Shared binary container readers for FromSoftware games:

- `reader`: `#[inline]` bounds-checked little/big-endian `Reader<'a>` with `#[cold]` error paths, `table` pre-validation, SIMD `memchr` Shift-JIS/ASCII NUL scanning (with zero-copy ASCII fast paths), and AVX2/SSE2 UTF-16LE NUL scanning + ASCII narrowing directly into `String` (zero temporary `Vec<u16>`).
- `dcx`: DCX/DCP decompression — `DFLT` (SIMD `zlib-rs` via `flate2` with reusable thread-local `Decompress`), `KRAK` (pure-Rust Oodle Kraken via reusable `oozextract::Extractor`, feature `oodle`), and `ZSTD` (current Elden Ring `regulation.bin` via `ruzstd`, feature `zstd`). Provides `decompress`, zero-copy `decompress_cow`, `decompress_into`, and arena-backed `decompress_in` (`MaybeArena<'a>`). Outputs are capped at 2 GiB with ratio-bounded reservations and Zstd window checks.
- `bnd`: BND3/BND4 and split BHF3/BHF4+BDT binders. Provides both eager `read`/`read_split` and zero-copy lazy `BinderView<'a>` / `with_entries` / `with_split_entries` (parses headers into a streaming scratch arena and filters raw names without copying or decompressing unwanted entries).

Examples: `bnd_list <binder> [name]`, `split_list <binder> <bdt>`, `split_names <bhd> <bdt> [filter]`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) (GPL-3.0) — BND3/BND4/BHF3/BHF4 and DCX container layouts.
- [`zlib-rs`](https://crates.io/crates/zlib-rs) / [`flate2`](https://crates.io/crates/flate2), [`oozextract`](https://crates.io/crates/oozextract), [`ruzstd`](https://crates.io/crates/ruzstd), [`memchr`](https://crates.io/crates/memchr), [`encoding_rs`](https://crates.io/crates/encoding_rs) (MIT/Apache-2.0).
