# veyveytool-inspector

The data side of **Bosses & AI**: pick a boss or enemy of an installed game
and read its AI, animations and model straight from the game files (loose for
DSR, single-file archive reads for the rest via `veyveytool-unpacker`).

- `Title`, `Installation`: supported games, every Steam copy (Linux, Windows,
  macOS; leftover folders of uninstalled copies are ignored) plus manually
  added folders (Lutris, standalone), each with its own identity, and the
  folder chosen per game.
- `Catalog`: opens a game installation via parallel `rayon` passes across
  `GameFiles`, MSB enemy placements, battle script indexes, and regulation
  params (`load_params`); `load` decompiles battle scripts (following sub-goal
  scripts; Dark Souls II's ezstate AI via `veyveytool-esd`) and reads the TAE.
  Uses lazy `BinderView` scans to skip decompressing unrelated archive entries.
- `model` (feature `viewer3d`): FLVER model, textures (TPFs, DS1 split
  binders, Elden Ring MATBINs in parallel), Havok skeleton (with pre-parsed
  shared `Compendium`s) or Dark Souls II morpheme rig, parallel animation
  indexing, attack params and NpcParam display masks;
  `Model::active_at` gives the attack and common-behavior hitboxes active
  at a moment, and simulates every bullet fired so far: from its dummy poly
  at the event, fanned and pitched, flying at its speed until its life,
  distance or the ground ends it, leaving bullets along its path and
  exploding where it lands, growing over its spread time, colored by the
  damage it deals.
- `effects` (feature `viewer3d`, Elden Ring): `Catalog::effects` loads the
  effects an enemy's animations and bullets spawn (the chr's own binder plus
  cached `CommonEffectsCache` common and DLC binders, following references)
  with their textures; `Model::active_at` plays them as particles on their
  dummy polys and bullets.
- `map3d` (feature `viewer3d`): 3D map/environment scene loader across DSR,
  DS2, DS3 and Elden Ring. Reads MSB placements and trigger regions, batches
  archive reads sorted by `(archive, offset)` via `Source::read_batch`, and
  parses deduplicated FLVERs in `MapDetail::Simplified` (lowest LOD, no
  textures) or `MapDetail::FullRes` (LOD0 + parallel mip-capped DDS textures)
  with `MapLayers` bitmask filtering.
- `sqlite-cache` (default feature): stores compressed, LRU-bounded BHD5
  headers, catalogs and map indices in `session.sqlite` through
  `veyveytool-storage`.
- Name tables: `data/ds2s.tsv` and `data/er.tsv` from the gubtool fork
  (GPL-3.0); `data/ds1r.tsv` and `data/ds3.tsv` are boss tables written for
  this project.
- Readable names for unnamed enemies and maps come from
  [veyveytool-names](../names/README.md) (Smithbox tables).

Examples: `inspect <game dir> [enemy]` (`DUMP=1` for pseudo-Lua), `model <game
dir> <chr>`, `sfx`, and `format_bench` (real-game format parser and AI-tab
benchmark suite). The CLI equivalent is `veyveytool inspect … [--check | --tree | --render ID | --gif ID,… | --extract PATH]`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Enemy name
tables (`ds2s.tsv`, `er.tsv`) come from
[gubtool-fork](https://github.com/0xveya/gubtool-fork) (GPL-3.0); archive,
model, animation, and effect integration builds on format research from
[SoulsFormats](https://github.com/JKAnderson/SoulsFormats),
[DSAnimStudio](https://github.com/Meowmaritus/DSAnimStudio), and
[Nuxe](https://github.com/thefifthmatt/Nuxe).
