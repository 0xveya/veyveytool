# veyveytool-flver

FLVER2 3D models (DS1, DS2, DS3, Sekiro, Elden Ring): bone hierarchies and bind poses (any parent order), dummy polys, and meshes with positions, global bone indices and weights, first UV set, material names (`#NN#` mask groups), material definitions, and texture paths.

`Flver::parse` reads everything. `parse_geometry_only` keeps positions and
triangles, for maps drawn from collision or low-detail models.

Every table, vertex buffer and index span is checked against the file's size,
and one decode budget covers the whole file, so references to shared buffers
can't multiply the work a malformed file asks for.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) (GPL-3.0) — FLVER2 header, layout placement, and tangent fallback rules.
- [DSAnimStudio](https://github.com/Meowmaritus/DSAnimStudio) (GPL-3.0) — bone skinning, `#NN#` mask groups, and dummy poly conventions.
