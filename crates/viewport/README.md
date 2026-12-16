# veyveytool-viewport

A CPU renderer for enemy models, used by the 3D model pane:

- `Rig`: a FLVER posed by a Havok or morpheme skeleton (bones matched by
  name; twist bones the skeleton leaves out follow their limb), skinning,
  dummy polys and their directions, textures (with MATBIN hints and
  fallbacks), mask groups, the body's position for a follow camera.
- `Renderer`: depth-buffered, flat-shaded, perspective-correct and
  alpha-tested textured triangles into a BGRA buffer (GPUI's image format;
  each row only walks the span the triangle can cover),
  plus a ground grid, distance rings, the enemy's front cone, a stand-in
  player mannequin, hitboxes (spheres/capsules on dummy polys), blasts
  (bullets in flight and explosions as translucent glowing spheres with a
  trail and their footprint on the ground), effect particles (textured
  quads with the games' blend modes and tone-mapped HDR colors, far to near),
  bones and ground zones (an act's distance and angle
  ranges, tinted with an outline), optional guides (ring distances, spokes
  every 45° and zone distances/edge angles, labeled in a built-in pixel font
  and thinned so they never overlap).
- `Camera`: orbit/pan/zoom, orthographic, Blender preset views, look-from,
  `following` (tracks the body, lifting for leaps).

`EffectDraws` turns an overlay's glows and particles into world-space quads in
draw order; `Renderer::draw_over_with` hands them to a GPU pass and draws them
on the CPU only when it fails.

Per-frame temporaries (Havok `pose_into`/`world_into` buffers, skin matrices,
projected vertices, bone fix-up tables) live in `veyveytool-arena`
`#[scratch(frame)]` arenas, keeping `Rig::bones_at` zero-allocation on steady
frames.

Examples: `render_png <chrbnd> <anibnd> <anim> <out prefix> [div anibnd]`
(`TEXBND`, `HIT`, `FRACS`, `MASKS` environment variables);
`render_bench <chrbnd> <anibnd> <anim> [frames] [width height]` times posing and
drawing in a release build and reports heap allocations per frame and RSS
(`BENCH=pose` or `BENCH=draw` for one half); `textures` inspects model texture
resolution.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Uses
[glam](https://github.com/bitshifter/glam-rs) for SIMD math and
`veyveytool-arena` for per-frame scratch allocation; hitbox, dummy poly, and
model overlay conventions follow
[DSAnimStudio](https://github.com/Meowmaritus/DSAnimStudio).
