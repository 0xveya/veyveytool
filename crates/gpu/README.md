# veyveytool-gpu

The 3D view's mesh pass on the GPU. `Gpu::meshes` rasterizes a posed model's
visible meshes offscreen with wgpu (Vulkan, Metal, DX12 or GL) and returns BGRA
color and NDC depth; `veyveytool-viewport`'s `Renderer::draw_over` then draws
the grid, rings, stand-in player, bones, dummies and hitboxes on top with the
same depth test, so the picture matches the CPU renderer (flat lighting,
nearest wrapped texture sampling, alpha cutout, no culling). Skinning stays on
the CPU. Textures are uploaded once per live texture; color and depth are read
back after a single GPU wait.

The app opens the GPU device the first time the 3D view draws, not at startup,
and falls back to the CPU renderer when none opens (or with
`VEYVEYTOOL_RENDERER=cpu`); the 3D view's FPS counter shows which one is
drawing.

`compare <chrbnd> <anibnd> <anim> <out prefix> [width height frames]` renders
one frame both ways, times them, saves both PNGs and reports differing pixels.
Measured with DSR's Asylum Demon (ms per frame, CPU → GPU + overlays):

| Resolution | i5-11500H / T1200 laptop | Ryzen 5 3600 / RTX 2060 |
|---|---|---|
| 1280×720 | 8.2 → 4.7 | 8.5 → 4.7 |
| 1920×1080 | 14.3 → 7.7 | 13.9 → 9.8 |
| 2560×1440 | 20.5 → 12.0 | 21.5 → 14.7 |
| 3840×2160 | 34.5 → 24.0 | 39.1 → 28.6 |

The remaining cost is mostly the read-back and the CPU overlay pass, which
grow with the pixel count.
