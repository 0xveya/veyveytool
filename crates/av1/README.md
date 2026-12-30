# veyveytool-av1

Single-threaded 8-bit AV1 decoder for small pictures and animations.

Adapted from [rav1d](https://github.com/memorysafety/rav1d) (BSD-2-Clause; see
[LICENSE.rav1d](LICENSE.rav1d)), trimmed down for small 8-bit AVIF pictures and
animations with:

- zero external crate dependencies and no external assembler (`nasm`),
- shared per-frame scratch ([`DecoderScratch`]) reused across streams so each
  playing stream holds only its sequence header, reference frames and CDFs,
- compact picture buffers aligned to superblock boundaries instead of
  unconditional 128×128 padding and picture pools,
- safe Rust decoder logic (`#![deny(unsafe_code)]`) with checked x86-64 SIMD
  kernels behind runtime feature detection and scalar fallbacks.

## Supported features

- 8-bit AV1 (profiles 0, 1 and 2; I400 monochrome, I420, I422 and I444),
- key, inter, intra-only and switch frames, `show_existing_frame`,
- all 8-bit coding tools: CDEF, loop filter, loop restoration (Wiener and SGR),
  palette, IntraBC, global/warped motion, wedge/compound prediction, OBMC,
  superres, scaled reference frames and film grain synthesis.

10-bit and 12-bit bitstreams are rejected with `Error::UnsupportedBitDepth`.
