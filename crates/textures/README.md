# veyveytool-textures

FromSoftware TPF texture packs (PC), DDS texture decoding to RGBA8 (picking the first mip under a size cap), and Elden Ring MATBIN albedo lookup.

## Performance

- **Zero-copy TPF parsing:** `tpf()` uses `dcx::decompress_cow` (zero copy when uncompressed) and validates entry counts up front; `tpf_first()` extracts only the first entry for single-texture effect packs.
- **Direct-to-RGBA8 SIMD BC1–BC5 decoders:** SSSE3 SIMD decoders (with scalar fallbacks) decode BC1 (DXT1), BC2 (DXT3), BC3 (DXT5), BC4 (ATI1), and BC5 (ATI2) bit-exactly straight into RGBA8 without an intermediate `u32` buffer or swizzle pass.
- **BC6H / BC7 & uncompressed formats:** BC6H/BC7 decode via `texture2ddecoder` into a streaming scratch `ArenaVec<u32>` followed by an AVX2/SSSE3 `_mm256_shuffle_epi8` BGRA→RGBA swizzle; `Rgba8`/`Bgra8` allocate zero temporary buffers.
- **Fast sampling & MATBIN lookup:** `Texture::sample` wraps UVs without integer division, and `matbin_albedo` scans raw UTF-16LE bytes for `"AlbedoMap"` without allocating strings for skipped samplers.

Examples: `tpf_list <binder>`, `matbin_dump <matbin>`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) (GPL-3.0) — TPF and MATBIN layouts.
- [`texture2ddecoder`](https://crates.io/crates/texture2ddecoder) (MIT/Apache-2.0) — BC6H and BC7 block decoding and reference verification for BC1–BC5.
