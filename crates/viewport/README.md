# veyveytool-viewport

A CPU renderer for enemy models, used by the 3D model pane:

- `Rig`: a FLVER posed by a Havok skeleton (bones matched by name), skinning,
  dummy polys, textures (with MATBIN hints and fallbacks), mask groups.
- `Renderer`: depth-buffered, flat-shaded, perspective-correct and
  alpha-tested textured triangles into a BGRA buffer (GPUI's image format),
  plus a ground grid, distance rings, the enemy's front cone, a stand-in
  player mannequin, attack hitboxes (spheres/capsules on dummy polys) and
  bones.
- `Camera`: orbit/pan/zoom, orthographic, Blender preset views, look-from.

Example: `render_png <chrbnd> <anibnd> <anim> <out prefix> [div anibnd]`
(`TEXBND`, `HIT`, `FRACS`, `MASKS` environment variables).
