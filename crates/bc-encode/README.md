# veyveytool-bc-encode

CPU block compression for one RGBA8 image at a time. `Format::encode` appends
blocks to a caller's buffer. [veyveytool-textures](../textures) handles DDS
headers, mip levels and decoding.

BC1 treats alpha below 128 as transparent. BC2 stores four bits of alpha
per pixel. BC3, BC4 and BC5 try both interpolated channel palettes. BC7
tries one line through all channels (mode 6), one channel on its own
(modes 4 and 5, with every channel) and the four most promising of 64 ways
to split a block in two (modes 1, 3 and 7), and stops early once a block is
all but exact. Modes 0 and 2 aren't written. Endpoint fitting alternates
between assigning pixels to their nearest palette entry and solving a
two-variable least squares problem.

The palette search uses AVX2 when available and the same integer scores
on other CPUs. Rayon divides large images into batches of 256 blocks.
Scratch space is fixed per worker.

## Benchmarks

One 1024×1024 picture put together from four textures of the games: an
albedo, two normal maps and one with other data in its alpha. Medians of five
runs with the minimum and maximum in parentheses (three for our BC7), on one
thread of a Ryzen 5 3600. PSNR is over the channels the format stores, higher
is better. BC1 was given the picture without alpha.

| Format | Encoder | Milliseconds | Peak MiB | PSNR dB |
| --- | --- | ---: | ---: | ---: |
| BC1 | veyveytool | 16.68 (16.51–16.82) | 7.8 | 31.83 |
| BC1 | dds 0.2.0 | 108.80 (108.41–109.53) | 9.0 | 31.92 |
| BC1 | rgbcx | 157.68 (156.70–159.65) | 7.9 | 32.12 |
| BC2 | veyveytool | 17.22 (17.08–17.61) | 8.4 | 32.55 |
| BC2 | dds 0.2.0 | 110.59 (109.83–113.68) | 10.0 | 32.63 |
| BC2 | rgbcx | 113.00 (112.73–113.41) | 8.4 | 32.80 |
| BC3 | veyveytool | 23.42 (23.28–23.48) | 8.3 | 33.07 |
| BC3 | dds 0.2.0 | 119.07 (118.47–119.50) | 10.0 | 33.16 |
| BC3 | rgbcx | 114.24 (113.52–114.90) | 8.4 | 33.35 |
| BC4 | veyveytool | 25.01 (24.94–25.05) | 7.8 | 44.73 |
| BC4 | dds 0.2.0 | 17.84 (17.76–18.01) | 9.0 | 45.40 |
| BC4 | rgbcx | 2.78 (2.70–2.91) | 7.8 | 43.03 |
| BC5 | veyveytool | 58.86 (58.59–58.88) | 8.3 | 43.19 |
| BC5 | dds 0.2.0 | 38.61 (38.33–39.31) | 10.0 | 44.02 |
| BC5 | rgbcx | 5.98 (5.95–6.11) | 8.3 | 41.56 |
| BC7 | veyveytool | 686.31 (686.02–687.41) | 8.4 | 48.39 |
| BC7 | dds 0.2.0 | 1291.64 (1279.12–1293.13) | 10.1 | 47.98 |
| BC7 | bc7enc | 388.52 (385.94–390.52) | 8.3 | 37.35 |

With all twelve threads ours takes 2.5–7.5 ms for BC1 to BC5 and 84 ms for
BC7. The others ran with their default settings, bc7enc with equal weights for
all channels. [rgbcx and bc7enc](https://github.com/richgel999/bc7enc_rdo) were
built with `g++ -O3`. Both can trade time for quality.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
