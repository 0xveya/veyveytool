# veyveytool-bc-encode

CPU block compression for one RGBA8 image at a time. `Format::encode` appends
blocks to a caller's buffer. [veyveytool-textures](../textures) handles DDS
headers, mip levels and decoding.

BC1 treats alpha below 128 as transparent. BC2 stores four bits of alpha
per pixel. BC3, BC4 and BC5 try both interpolated channel palettes. BC7
compares a shared RGBA gradient (mode 6) with separate colour and opacity
(mode 5). Endpoint fitting alternates between assigning pixels to their
nearest palette entry and solving a two-variable least squares problem.

The palette search uses AVX2 when available and the same integer scores
on other CPUs. Rayon divides large images into batches of 256 blocks.
Scratch space is fixed per worker.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
