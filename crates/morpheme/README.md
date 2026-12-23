# veyveytool-morpheme

Dark Souls II animations are NaturalMotion morpheme clips (`.nsa`) driven by a network (`.nmb`) instead of Havok. This crate reads the network's rig (bone names, hierarchy, and Z-up → Y-up bind pose), maps clip names to TAE ids (`a65_10_1010_Attack…` → `65101010`), and decodes clips into [`veyveytool-havok`](../havok/README.md) animations so the 3D view plays them uniformly.

## Performance

- Decodes inside a `veyveytool_arena::scratch_parser` arena with hoisted loop-invariant per-channel SoA tables (`bone`, `extent`, `eff_min`, precomputed `mean_q`).
- Eliminates per-frame `base.clone()`, redundant `sqrt` normalization in tangent-of-quarter-angle (`tqa`) decoding, and the separate Y-up conversion pass.
- Dynamic channels are decoded 4, 8 or 16 at a time (SSE2, AVX2, AVX-512).

Examples: `ds2_render`, `ds2_bones`, `ds2_metrics`, `ds2_compare`, `ds2_debug`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [SoulsAssetPipeline](https://github.com/Meowmaritus/SoulsAssetPipeline) (GPL-3.0, Meowmaritus) — morpheme NMB/NSA readers in its SoulsFormats fork, extended here against retail DS2 clips (unchanging `3×u16` translations, 8-bit per-channel translation/rotation means, and 4-byte padded rotation frames).
