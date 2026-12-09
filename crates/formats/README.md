# veyveytool-formats

Container formats shared by the other crates:

- `reader`: a bounds-checked little/big-endian byte reader with UTF-16 and
  Shift-JIS strings; `table` checks that a file-supplied count of records fits
  before anything is allocated for it.
- `dcx`: DCX/DCP decompression — DFLT (zlib), KRAK (Oodle Kraken via the
  pure-Rust `oozextract`, feature `oodle`) and ZSTD (current Elden Ring
  regulation, via `ruzstd`, feature `zstd`). Output is capped at the declared
  size (at most 2 GiB); reservations are bounded by the payload, and zstd
  frames with oversized windows are refused before decoding.
- `bnd`: BND3 and BND4 binders, plus split BHF3/BDT and BHF4/BDT binders
  (DS1's `.chrtpfbhd`/`.chrtpfbdt`, DS3+ map `.tpfbhd`/`.tpfbdt`).

Examples: `bnd_list <binder> [name]` (DCX too), `split_list <binder> <bdt>`,
`split_names <bhd> <bdt> [filter]`.
Layouts follow SoulsFormats (GPL-3.0).
