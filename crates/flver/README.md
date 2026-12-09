# veyveytool-flver

FLVER2 models (DS1, DS2, DS3, Sekiro, Elden Ring): the bone hierarchy and bind
pose (any parent order), dummy polys, and meshes with positions, global bone
indices and weights, the first UV set, material names (`#NN#` model mask
groups), material definition paths and texture paths. Triangle strips are
expanded. Follows SoulsFormats' FLVER2 reader (GPL-3.0).

Malformed files are errors, never panics or huge allocations: the header and
every table, vertex buffer and index span are bounds-checked, vertex layouts
are placed within the buffer stride (dropping a listed-but-missing tangent like
SoulsFormats does), and one budget caps the vertices, indices, table entries
and string bytes a model may decode, so shared references can't multiply work.
