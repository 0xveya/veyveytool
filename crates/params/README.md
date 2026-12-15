# veyveytool-params

FromSoftware PARAM tables and encrypted regulations: DSR's `GameParam.parambnd.dcx`, DS3's `Data0.bdt`, and Elden Ring's `regulation.bin`.

## Capabilities & performance

- **Regulation decryption (`decrypt_regulation`):** 8-way pipelined AES-256-CBC `decrypt_blocks` + AVX2/SSE2 SIMD XOR into a streaming scratch arena before DCX decompression.
- **Zero-copy selective loading (`GameParams::from_binder`):** scans the binder lazily via `veyveytool_formats::bnd::with_entries`, extracting only the 5 tables needed (`AtkParam_Npc`, `BehaviorParam`, `NpcParam`, `Bullet`/`BulletParam`, `NpcThinkParam`) and decoding row names only for `NpcParam`.
- **Fast table parsing (`Param::parse`):** single-pass row-table validation, bounds-check-free `as_chunks` iteration, `FxHashMap` row index, and SIMD UTF-16LE / Shift-JIS name decoding.
- **Gameplay queries:** NpcParam behavior variations and display masks, BehaviorParam references, AtkParam_Npc hit spheres/capsules, and BulletParam projectile trees (`bullet_tree`: flight life, distance, speed, growth, fan/pitch, spawned child bullets, and damage element).

Examples: `hits <dsr|ds3|er> <param file> <chr> <judge…>`, `bullets <regulation.bin> <bullet…>`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) (GPL-3.0) — PARAM binary layout and regulation AES-256 keys.
- [DSAnimStudio](https://github.com/Meowmaritus/DSAnimStudio) (GPL-3.0) — attack hitbox, behavior, display mask, and bullet field offsets.
