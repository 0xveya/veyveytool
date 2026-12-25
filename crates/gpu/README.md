# veyveytool-gpu

The 3D view's mesh pass on the GPU. `Gpu::meshes` rasterizes a posed model's
visible meshes offscreen with wgpu (Vulkan, Metal, DX12 or GL) and returns BGRA
color and NDC depth, with the act zones' ground fill drawn unlit in the same
pass; `veyveytool-viewport`'s `Renderer::draw_over` then draws the grid,
rings, zone outlines, stand-in player, bones, dummies and hitboxes on top with
the same depth test, so the picture matches the CPU renderer (flat lighting,
nearest wrapped texture sampling, alpha cutout, no culling). Skinning stays on
the CPU. Textures are uploaded once per live texture; color and depth are read
back after a single GPU wait.

`Gpu::effects` then composites the explosion glows and effect particles over
the finished frame (CPU overlay included): glows are ray-cast per pixel,
particles are quads sampling one texture array, each blend mode its own blend
state, all depth tested against the meshes and read back once more. On the
RTX 2060 a fullscreen 3D view (1668×864) with Radagon's ~400 particles went
from 35 ms (p90) and 67 ms (p99) per frame to 15 and 17 ms.

`Frames` is the per-worker choice the app uses for the 3D view, attack
thumbnails and GIF export: it opens the GPU device on the worker's first frame,
not at startup, and falls back to the CPU renderer when none opens (or with
`VEYVEYTOOL_RENDERER=cpu`) or a GPU frame fails; the 3D view's FPS counter
shows which one is drawing.

`map` (`pub mod map`) provides an instanced 3D map/environment renderer on
`wgpu`, which needs a GPU: unique meshes upload once into shared vertex/index
buffers, per-frame CPU frustum culling and layer bitmask filtering pack visible
instances into a dynamic instance buffer, and the map shader supports
`MapShading` (`MatCap`, `Textured`, `Depth`, `Wireframe`) plus ceiling and
floor Y section-cut clipping and 3D wireframe overlays (triggers, pins, grid).

`compare <chrbnd> <anibnd> <anim> <out prefix> [width height frames]` (`ZONES=1`
adds two act zones) renders one frame both ways, times them, saves both PNGs and reports differing pixels.
Measured with DSR's Asylum Demon (ms per frame, CPU → GPU + overlays):

| Resolution | i5-11500H / T1200 laptop | Ryzen 5 3600 / RTX 2060 |
|---|---|---|
| 1280×720 | 8.2 → 4.7 | 8.5 → 4.7 |
| 1920×1080 | 14.3 → 7.7 | 13.9 → 9.8 |
| 2560×1440 | 20.5 → 12.0 | 21.5 → 14.7 |
| 3840×2160 | 34.5 → 24.0 | 39.1 → 28.6 |

The remaining cost is mostly the read-back and the CPU overlay pass, which
grow with the pixel count. With two act zones covering most of the screen
(Capra Demon, RTX 2060, 1080p): CPU 19.5 ms, GPU + overlays 9.0 ms, the same
as without zones (before zones moved to the GPU and the CPU rasterizer
skipped empty row spans: 48.0 and 46.6 ms).

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Powered by
[wgpu](https://github.com/gfx-rs/wgpu).
