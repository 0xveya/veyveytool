# veyveytool-params

FromSoftware PARAM tables and encrypted regulations: DSR's `GameParam.parambnd.dcx`, DS3's `Data0.bdt`, and Elden Ring's `regulation.bin`.

## Capabilities & performance

- **Regulations (`decrypt_regulation`):** AES-256-CBC, then DCX.
- **Zero-copy selective loading (`GameParams::from_binder`):** scans the binder lazily via `veyveytool_formats::bnd::with_entries`, extracting only the 5 tables needed (`AtkParam_Npc`, `BehaviorParam`, `NpcParam`, `Bullet`/`BulletParam`, `NpcThinkParam`) and decoding row names only for `NpcParam`.
- **Elden Ring's own map (`overworld`):** where dungeons lie in the overworld (`WorldMapLegacyConvParam`) and where its graces are (`BonfireWarpParam`).
- **Tables (`Param::parse`):** rows by id, with their names in UTF-16 or Shift-JIS.
- **Gameplay queries:** NpcParam behavior variations, body radius and display masks, BehaviorParam references, AtkParam_Npc hit spheres/capsules, and BulletParam projectile trees (`bullet_tree`: flight life, distance, speed, growth, fan/pitch, spawned child bullets, and damage element).

Examples: `hits <dsr|ds3|er> <param file> <chr> <judge…>`, `bullets <regulation.bin> <bullet…>`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) (GPL-3.0) — PARAM binary layout and regulation AES-256 keys.
- [DSAnimStudio](https://github.com/Meowmaritus/DSAnimStudio) (GPL-3.0) — attack hitbox, behavior, display mask, and bullet field offsets.
