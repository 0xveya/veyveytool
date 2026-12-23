# veyveytool-luadec

Lua 5.0 bytecode decompiler for FromSoftware AI scripts (Demon's Souls, Dark Souls / Remastered, Dark Souls III, Elden Ring) with control-flow graphs and pseudo-Lua reconstruction.

## Features & performance

- **Header-only fast scanning (`chunk::main_string_constants`):** skips lines, locals, upvalues, child functions, and bytecode to extract only top-level string constants during script indexing, plus bulk `u32` bytecode loading and SIMD ASCII/Shift-JIS string decoding.
- **Instruction decoding (`op::Decoder`, `simd`):** masks and shifts are computed once per chunk; bytecode is decoded in batches with AVX2, and expression text is scanned with AVX-512 or AVX2. Both have plain fallbacks.
- **Arena-backed symbolic decompilation & CFG structuring (`decompile`):** runs inside `veyveytool_arena::scratch_parser` with flat reusable register slots (replacing per-block `BTreeMap`s), zero-allocation stack `SmallSucc` for CFG edges, Cooper-Harvey-Kennedy O(E) flat-array immediate post-dominators (`ipdom`), fast-rejected attack extraction, and single-pass pseudo-Lua source emission.

Examples: `luadec <script.lua>`, `luabnd <luabnd>`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [DSLuaDecompiler](https://github.com/ElaDiDu/DSLuaDecompiler) (MIT, ElaDiDu) — reference for FromSoftware Lua 5.0 bytecode conventions (no code copied).
