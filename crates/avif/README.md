# veyveytool-avif

Small AVIF pictures and animations, decoded a frame at a time at the size
they're shown.

```rust,ignore
let avif = Avif::read(file)?;     // finds the pictures, decodes nothing
let mut frames = avif.frames(44)?; // no higher than 44 pixels
let frame = frames.next()?;        // BGRA, and how long it's shown
```

`Avif` is as small as the file. `Frames` holds only the compact reference
pictures and state needed for the next frame (~0.4–0.8 MB per animation, sharing
one per-thread scratch workspace across all streams), and starts over after the
last one. Half of that goes after the first round if the alpha never changes.
`Reel` tells which of the frames that are ready is shown when.

## What it reads

8 bits per color, with or without alpha, one picture or a track of them, with
the colors in full or limited range and at any subsampling. That's what 7TV
serves and what `avifenc` and `ffmpeg` write. Pictures that are turned, cropped,
premultiplied or put together from tiles are refused with an error.

Files come from the internet, so there are limits: 4 MB, 1024 pixels a side,
1000 frames, 64 million pixels in all frames together, and eight frames that
aren't shown before one that is. Every read is within the file, and a file the
decoder trips over gives an error, never a crash. The tests cut files off at
every byte and damage every byte.

## Why these parts

- **Decoder:** [`veyveytool-av1`](../av1), an in-repo dependency-free 8-bit AV1
  decoder adapted from [rav1d](https://github.com/memorysafety/rav1d)
  (BSD-2-Clause), with compact per-size reference frames, shared per-thread
  decode scratch, film grain synthesis, and runtime-dispatched x86-64 SIMD
  (SSE4.1/AVX2/BMI2) with portable scalar fallbacks. Needs no `nasm` or C
  toolchain.
- **Container:** its own, in `container.rs`. `avif-parse` doesn't read
  animations. `zenavif-parse` does, but with 6800 lines and ten more crates for
  the few boxes that are needed here.

## How fast it is

Both the AV1 decoder and the plane-to-BGRA scaler dispatch at runtime to
x86-64 SIMD (SSE4.1/AVX2/BMI2, plus NEON on ARM for scaling) with portable
scalar fallbacks verified bit-exact by unit tests. What parsing and scaling
need for a moment comes from [veyveytool-arena](../arena).

`cargo run --release -p veyveytool-avif --example measure -- 44 *.avif`
reports first-picture time and the cost per frame for two loops. Repeat a
path to play independent copies side by side. The first picture uses
`still`, then each animation starts a fresh stream. File I/O and parsing
are outside the timers. On Linux the example also reports peak process
RSS and the increase in RSS per file, including the files, decoders,
one output buffer per file and shared overhead. The app caches short
loops separately and limits how many streams play at once.

Set `AVIF_CORPUS_DIR` to a directory of 8-bit AVIF files when running
`cargo test -p veyveytool-avif playback_matches_fresh_decoders`
to compare each frame of two loops against fresh decoders.

Part of [veyveytool](../../README.md).
