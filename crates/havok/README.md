# veyveytool-havok

Havok skeletons and animations from `.hkx` files:

- Tagfiles (`TAG0`, read reflectively by field name): Dark Souls Remastered
  (2015) and Elden Ring (2018, types in a separate `.compendium`).
- Packfiles (fixup-based): Dark Souls PTDE (32-bit) and Dark Souls III (64-bit).
- Spline-compressed and interleaved tracks sampled per frame, bone bindings,
  additive blending and root motion (`hkaDefaultAnimatedReferenceFrame`).
- `Skeleton::world` chains world transforms whatever order parents are listed
  in; self-parents, out-of-range parents and parent loops become roots.

Ports SoulsAssetPipeline's Havoc tagfile reader, HKX packfile classes and
SplineCompressedAnimation (GPL-3.0). Example: `hkxdump <hkx> [compendium]`.
