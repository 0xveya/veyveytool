# Map marker icons

These SVGs are reused from the Lucide set bundled with `gpui-kit-assets 0.11.0`,
already used by this project. They are included locally so markers work offline.
`LICENSE-LUCIDE` contains the upstream ISC and applicable Feather MIT notices.

Semantic filenames map to these upstream icons:

| Marker | Lucide icon |
| --- | --- |
| Bonfire | flame-kindling |
| Lamp | lamp-wall-up |
| Grace | sparkles |
| Boss | skull |
| Enemy | swords |
| NPC / character | user-round |
| Item | gem |
| Door | door-open |
| Secret | eye-off |
| Covenant | shield |
| Landmark | map-pin |
| Geometry | layers |
| Connection | signpost |

`maps::MarkerIcon` is the shared identity for the data, preview and future desktop
renderer. The source paths are unchanged; files are renamed for their map role.
These are category icons, not extracted game artwork.
