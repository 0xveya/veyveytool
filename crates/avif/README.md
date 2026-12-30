# veyveytool-avif

Small AVIF pictures and animations, decoded a frame at a time at the size
they're shown.

```rust,ignore
let avif = Avif::read(file)?;     // finds the pictures, decodes nothing
let mut frames = avif.frames(44)?; // no higher than 44 pixels
let frame = frames.next()?;        // BGRA, and how long it's shown
```

`Avif` is as small as the file. `Frames` holds what the decoder needs for the
next frame, about 1.5 MB, and starts over after the last one. Half of that goes
after the first round if the alpha never changes. `Reel` tells which of the
frames that are ready is shown when.

## What it reads

8 bits per color, with or without alpha, one picture or a track of them, with
the colors in full or limited range and at any subsampling. That's what 7TV
serves and what `avifenc` and `ffmpeg` write. Pictures that are turned, cropped,
premultiplied or put together from tiles are refused with an error.

Files come from the internet, so there are limits: 4 MB, 1024 pixels a side,
1000 frames, and 64 million pixels in all frames together. Every read is within
the file, and a file the decoder trips over gives an error, never a crash. The
tests cut files off at every byte and damage every byte.

Film grain isn't added: it's noise on purpose, and nobody sees it at this size.

## Why these parts

- **Decoder:** [rav1d](https://github.com/memorysafety/rav1d) (BSD-2-Clause),
  the Rust port of dav1d, at a commit after 1.1.0. Release 1.1.0 ends the whole
  program on a damaged frame
  ([#1497](https://github.com/memorysafety/rav1d/issues/1497)) and can only be
  called with `unsafe`. dav1d itself is C and needs meson and nasm to build.
  `rav1d-safe` and `zenavif` are AGPL. `re_rav1d` has a safe API, but on a
  version from 2024.
- **Container:** its own, in `container.rs`. `avif-parse` doesn't read
  animations. `zenavif-parse` does, but with 6800 lines and ten more crates for
  the few boxes that are needed here.

## How fast it is

The feature `asm` builds rav1d's own assembly, which needs `nasm` on x86-64.
From the decoder's planes to pixels it's one step, with AVX2 or SSE4.1 (NEON on
ARM) if the processor has it. That's all the `unsafe` code, in `color/simd.rs`,
and its tests compare every path with the plain one. What parsing and scaling
need for a moment comes from [veyveytool-arena](../arena).

A Ryzen 5 3600 with one thread, for a frame of a moving 7TV emote (94 × 64, with
alpha) and the most memory the process had:

| | First frame | Each other | Memory |
|---|---:|---:|---:|
| `asm` | 0.52 ms | 0.18 ms | 6.6 MB |
| without | 1.41 ms | 0.50 ms | 6.2 MB |
| libavif 1.4.2 with dav1d 1.5.5 | 0.66 ms | 0.15 ms | 8.7 MB |
| `image` 0.25.10, only the first frame | 3.39 ms | | 13.7 MB |

`cargo run --release -p veyveytool-avif --example measure -- 44 *.avif`
reports first-picture time and the cost per frame for two loops. Repeat a
path to play independent copies side by side. The first picture uses
`still`, then each animation starts a fresh stream. File I/O and parsing
are outside the timers. On Linux the example also reports peak process
RSS and the increase in RSS per file, including the files, decoders,
one output buffer per file and shared overhead. The app caches short
loops separately and limits how many streams play at once.

Set `AVIF_CORPUS_DIR` to a directory of 8-bit AVIF files when running
`cargo test -p veyveytool-avif playback_matches_fresh_rav1d_decoders`
to compare each frame of two loops against fresh decoders.

Part of [veyveytool](../../README.md).
