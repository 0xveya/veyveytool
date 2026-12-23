# veyveytool-textures

FromSoftware TPF texture packs (PC), DDS texture decoding to RGBA8 (picking the first mip under a size cap), and Elden Ring MATBIN albedo lookup.

- `tpf` lists a pack's textures; `tpf_first` reads only the first, for the
  single-texture packs effects use.
- `decode_dds` decodes BC1 to BC5 (its own SSSE3 decoder), BC6H and BC7
  (`texture2ddecoder`), RGBA8 and BGRA8.
- `matbin_albedo` finds the albedo map among a material's samplers.

Examples: `tpf_list <binder>`, `matbin_dump <matbin>`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) (GPL-3.0) — TPF and MATBIN layouts.
- [`texture2ddecoder`](https://crates.io/crates/texture2ddecoder) (MIT/Apache-2.0) — BC6H and BC7 block decoding, and BC1 to BC5 on CPUs without SSSE3.
