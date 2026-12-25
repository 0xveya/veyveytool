# veyveytool-avif

Small AVIF pictures and animations, decoded a frame at a time at the size
they're shown.

```rust,ignore
let avif = Avif::read(file)?;     // finds the pictures, decodes nothing
let mut frames = avif.frames(44)?; // no higher than 44 pixels
let frame = frames.next()?;        // BGRA, and how long it's shown
```

`Avif` is as small as the file. `Frames` holds what the decoder needs for the
next frame, about 1.5 MB, and starts over after the last one. `Reel` tells which
of the frames that are ready is shown when.

## What it reads

8 bits per color, with or without alpha, one picture or a track of them, with
the colors in full or limited range and at any subsampling. That's what 7TV
serves and what `avifenc` and `ffmpeg` write. Pictures that are turned, cropped,
premultiplied or put together from tiles are refused with an error.

Files come from the internet, so there are limits: 4 MB, 1024 pixels a side,
1000 frames, and 64 million pixels in all frames together. Every read is within
the file, and a file the decoder trips over gives an error, never a crash. The
tests cut files off at every byte and damage every byte.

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

`cargo run --release -p veyveytool-avif --example measure -- 44 *.avif` tells
how long frames take and how much memory playing them needs.

Part of [veyveytool](../../README.md).
