# veyveytool-morpheme

Dark Souls II animations are NaturalMotion morpheme clips (`.nsa`) driven by a
network (`.nmb`) instead of Havok. This crate reads the network's rig (bone
names, hierarchy and bind pose, converted from morpheme's Z-up to the FLVER's
Y-up) and anim-channel map, maps clip names to TAE ids
(`a65_10_1010_Attack…` → 65101010, the same ids the TAE uses) and decodes
clips into `veyveytool-havok` animations, so the 3D view plays them like any
other game.

Builds on the morpheme readers in SoulsAssetPipeline's SoulsFormats fork
(GPL-3.0). What they leave out was worked out against the game's clips:
unchanging translations are three u16, animated translations add an 8-bit
per-channel mean, animated rotations are the 8-bit mean rotation times the
quantized delta (both tangent-of-quarter-angle), and each frame of rotation
samples is padded to 4 bytes.

Examples: `ds2_render <model.bnd> <anibnd> <clip id|list> <out.png>` (contact
sheet), `ds2_bones` (FLVER bones the rig does not drive, per-mesh weights),
`ds2_metrics` (rotation agreement across clips), `ds2_compare`, `ds2_debug`.
