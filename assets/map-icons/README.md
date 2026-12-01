# Map marker icons

Original filled glyphs drawn for veyveytool's map pins (24×24, `currentColor`,
even-odd holes). They are solid shapes rather than outlines so they stay
legible at the 8–16 px sizes pins use, on top of a coloured disc. They are
category symbols, not game artwork.

| Marker | Glyph |
| --- | --- |
| Bonfire | flame over a coiled sword in ash |
| Lamp | hanging lantern (Bloodborne) |
| Grace | radiant star (Elden Ring) |
| Boss | skull |
| Enemy | crossed swords |
| NPC | bust |
| Item | cut gem |
| Door | arched double door |
| Secret | eye (illusory walls and hidden paths) |
| Covenant | shield with a star |
| Landmark | map pin |
| Geometry | cube |
| Connection | two-way arrows |

`maps::MarkerIcon::svg` embeds these files; the desktop map, location panel and
note-link chips all render them.
