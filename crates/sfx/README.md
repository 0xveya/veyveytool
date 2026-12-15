# veyveytool-sfx

Stateless playback engine for Elden Ring effects ([`veyveytool-fxr`](../fxr/README.md)): given an age and a transform callback, returns all alive particles as textured `Sprite`s (center, size, rotation, HDR color, texture id, blend mode, sprite-sheet frame, and plane).

## Features & performance

- **Full effect playback:** one-time, periodic, and equal-distance emitters, delays/durations/stop times, shapes and spread, speed/acceleration/gravity, chained node translation/spin/speed, attach modes, node emitters, billboards, lines/tracers, and point-light glows.
- **Near-zero per-frame allocations:** `play` runs inside a `veyveytool_arena::scratch_frame` arena for node action lists, transform chains, and emission timestamps, uses zero-copy `&[&Action]` references (no `Action::clone`), and eliminates all per-particle `format!` lookups.
- **Pre-resolved node caches & O(1) physics:** resolves all property/field references once per node, hoists `space.at` out of the particle loop, uses an O(1) analytical closed-form fast path for constant movement properties, and evaluates particle color pipelines in `glam::Vec4` SIMD.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [`@cccode/fxr`](https://github.com/EvenTorset/fxr) (Unlicense, EvenTorset) — FXR action, emitter, movement, and appearance semantics.
