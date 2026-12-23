# veyveytool-havok

Havok skeletons and animations from FromSoftware `.hkx` files:

- **Tagfiles (`TAG0`):** Dark Souls Remastered (2015) and Elden Ring (2018, with reusable pre-parsed `Compendium` via `parse_compendium` / `parse_with_compendium`), zero-copy SIMD-indexed string tables, lookup-table varint decoding, and bulk transform readers.
- **Packfiles:** Dark Souls PTDE (32-bit) and Dark Souls III (64-bit) with compact arena fixup tables and bulk transform readers.
- **Animations:** spline-compressed and interleaved clips, with root motion
  (`hkaDefaultAnimatedReferenceFrame`). `Animation::pose_into` and
  `Skeleton::world_into` write into buffers the caller reuses each frame.

Example: `hkxdump <hkx> [compendium] [time]`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [SoulsAssetPipeline](https://github.com/Meowmaritus/SoulsAssetPipeline) (GPL-3.0, Meowmaritus) — Havok tagfile reader, HKX packfile classes, and `SplineCompressedAnimation` decompression.
