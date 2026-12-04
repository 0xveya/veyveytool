# veyveytool-viewport

A CPU renderer for enemy models, used by the 3D model pane:

- `Rig`: a FLVER posed by a Havok or morpheme skeleton (bones matched by
  name; twist bones the skeleton leaves out follow their limb), skinning,
  dummy polys and their directions, textures (with MATBIN hints and
  fallbacks), mask groups, the body's position for a follow camera.
- `Renderer`: depth-buffered, flat-shaded, perspective-correct and
  alpha-tested textured triangles into a BGRA buffer (GPUI's image format),
  plus a ground grid, distance rings, the enemy's front cone, a stand-in
  player mannequin, hitboxes (spheres/capsules on dummy polys, projectiles
  with a launch line) and bones.
- `Camera`: orbit/pan/zoom, orthographic, Blender preset views, look-from,
  `following` (tracks the body, lifting for leaps).

Example: `render_png <chrbnd> <anibnd> <anim> <out prefix> [div anibnd]`
(`TEXBND`, `HIT`, `FRACS`, `MASKS` environment variables).
