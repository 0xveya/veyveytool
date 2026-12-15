# veyveytool-flver

FLVER2 3D models (DS1, DS2, DS3, Sekiro, Elden Ring): bone hierarchies and bind poses (any parent order), dummy polys, and meshes with positions, global bone indices and weights, first UV set, material names (`#NN#` mask groups), material definitions, and texture paths.

## Performance & safety

- **Arena-backed parsing:** `Flver::parse` runs inside a `veyveytool_arena::scratch_parser` arena holding all temporary header tables, flattened vertex layouts, bone maps, and interned string spans (`ArenaHashMap`), with single-pass SIMD UTF-16LE / `memchr` Shift-JIS scanning.
- **SIMD vertex & index decoding:** L1-blocked, bounds-check-free vertex attribute loops with SSE4.1 weight (`i8`/`u8`/`i16`), bone-index (`u8 -> u16`), and UV (`i16`) unpacking, plus AVX2 16-bit index widening and triangle-strip restart (`0xFFFF`) streaming directly into pre-sized triangle lists.
- **Hardened against malformed input:** every table, vertex buffer, and index span is bounds-checked and capped by a single decode budget so shared references cannot amplify work.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) (GPL-3.0) — FLVER2 header, layout placement, and tangent fallback rules.
- [DSAnimStudio](https://github.com/Meowmaritus/DSAnimStudio) (GPL-3.0) — bone skinning, `#NN#` mask groups, and dummy poly conventions.
