# veyveytool-morpheme (experimental)

Dark Souls II animations are NaturalMotion morpheme clips (`.nsa`) driven by a
network (`.nmb`) instead of Havok. This crate reads the network's rig (bone
names, hierarchy and bind pose, converted from morpheme's Z-up to the FLVER's
Y-up) and anim-channel map, maps clip names to TAE ids
(`a65_10_1010_Attack…` → 65101010) and decodes clips into
`veyveytool-havok` animations.

Status: the rig and bind pose match the FLVER, unchanging channels and
animated translations decode correctly, but animated rotations are still
wrong, so the app does not use it yet. Examples: `ds2_render`, `ds2_debug`,
`ds2_compare`. Builds on the morpheme readers in SoulsAssetPipeline's
SoulsFormats fork (GPL-3.0), with Dark Souls II corrections (u16 unchanging
translations, per-channel means).
