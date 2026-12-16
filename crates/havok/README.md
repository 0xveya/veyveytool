# veyveytool-havok

Havok skeletons and animations from FromSoftware `.hkx` files:

- **Tagfiles (`TAG0`):** Dark Souls Remastered (2015) and Elden Ring (2018, with reusable pre-parsed `Compendium` via `parse_compendium` / `parse_with_compendium`), zero-copy SIMD-indexed string tables, lookup-table varint decoding, and bulk transform readers.
- **Packfiles:** Dark Souls PTDE (32-bit) and Dark Souls III (64-bit) with compact arena fixup tables and bulk transform readers.
- **Spline & interleaved animations:** flat 4-buffer `SplineAnimation` storage, AVX2/SSE2 bulk quaternion decompression (`THREECOMP40`, `THREECOMP48`, `POLAR32`), SIMD `channel3` dequantization, unrolled cubic/linear B-spline evaluation, root motion (`hkaDefaultAnimatedReferenceFrame`), and zero-allocation `Animation::pose_into` / `Skeleton::world_into` for 60 FPS posing.

Example: `hkxdump <hkx> [compendium] [time]`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [SoulsAssetPipeline](https://github.com/Meowmaritus/SoulsAssetPipeline) (GPL-3.0, Meowmaritus) — Havok tagfile reader, HKX packfile classes, and `SplineCompressedAnimation` decompression.
