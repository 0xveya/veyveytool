# veyveytool-textures

FromSoftware TPF texture packs (PC), DDS texture decoding to RGBA8 (picking the first mip under a size cap), and Elden Ring MATBIN albedo lookup.

- `tpf` lists a pack's textures; `tpf_first` reads only the first, for the
  single-texture packs effects use.
- `decode_dds` decodes BC1 to BC5 and BC7 (its own decoders), BC6H
  (`bcdec_rs`), RGBA8 and BGRA8, big pictures on several threads.
- `only_level` keeps just the mip `decode_dds` would use.
- `encode_like` replaces the pixels of a 2D DDS in its original format,
  including its smaller sizes. It writes BC1 through BC5 and BC7 with
  [veyveytool-bc-encode](../bc-encode), plus RGBA8 and BGRA8.
- `matbin_albedo` finds the albedo map among a material's samplers.

Examples: `tpf_list <binder>`, `matbin_dump <matbin>`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) (GPL-3.0) — TPF and MATBIN layouts.
- [`texture2ddecoder`](https://crates.io/crates/texture2ddecoder) (MIT/Apache-2.0) — BC1 to BC5 block decoding on CPUs without SSSE3, and the tables of the BC7 decoder.
